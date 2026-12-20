"""Black-box CLI tests. All test data and HTTP endpoints are local and disposable."""

import base64
import contextlib
import hashlib
import http.server
import json
import os
import signal
import socket
import subprocess
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request
import xmlrpc.client
from collections import Counter
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

BIN = Path(
    os.environ.get(
        "YMPT_BIN", "target/debug/ympt" + (".exe" if os.name == "nt" else "")
    )
).resolve()
SECRET = "yema_fake_private_key"
PASSWORD = "fake_client_password"
PAYLOAD = b"local test data\n" * 64
SHA = hashlib.sha1(PAYLOAD).digest()
PH = hashlib.sha1(b"20:" + SHA).hexdigest()


def encode(v):
    if isinstance(v, int):
        return b"i%de" % v
    if isinstance(v, dict):
        return b"d" + b"".join(encode(k) + encode(v[k]) for k in sorted(v)) + b"e"
    if isinstance(v, list):
        return b"l" + b"".join(map(encode, v)) + b"e"
    if isinstance(v, str):
        v = v.encode()
    return b"%d:" % len(v) + v


def announce(uid, tid=123):
    signed = base64.b64encode(f"signature\t123456\t{uid}\t{tid}".encode()).decode()
    return "https://tracker.yemapt.org/announce?uid=" + signed


def torrent(source, uid=42, name="sample.dat", sha=SHA, tracker=None):
    info = {
        "length": len(PAYLOAD),
        "name": name,
        "pieces": sha,
        "private": 1,
        "source": source,
    }
    info["piece length"] = 16384
    url = announce(uid) if source == "ympt" else "http://127.0.0.1:1/announce"
    return hashlib.sha1(encode(info)).hexdigest(), encode(
        {"info": info, "announce": tracker or url}
    )


H, SOURCE = torrent("other")
TARGET, DATA = torrent("ympt")


def task(h=H, **kw):
    return dict(
        {
            "hash": h,
            "name": "sample.dat",
            "save_path": "/tmp/data",
            "progress": 1.0,
            "amount_left": 0,
            "state": "pausedUP",
            "size": len(PAYLOAD),
            "tags": "local",
            "category": "source",
            "seeding_time": 200,
        },
        **kw,
    )


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, data, status=200, headers=None):
        if not isinstance(data, bytes):
            data = json.dumps(data).encode()
        self.send_response(status)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("traceid", "test-trace")
        for k, v in (headers or {}).items():
            self.send_header(k, v)
        self.end_headers()
        with contextlib.suppress(BrokenPipeError, ConnectionResetError):
            self.wfile.write(data)

    def repair_rpc(self, op, body):
        s = self.server
        if op == "RPC2":
            args, method = xmlrpc.client.loads(body)
        else:
            request = json.loads(body)
            method = request["method"]
            args = request.get("arguments", request.get("params"))
        s.calls[method] += 1
        s.rpc_calls.append((method, args))
        if method in ("torrent-remove", "core.remove_torrent", "d.erase"):
            s.tasks.pop()
        def tracker(h):
            return s.trackers.get(h, "http://127.0.0.1/announce")

        if op == "rpc":
            result = {}
            if method == "session-get":
                result = {"rpc-version": 17}
            if method == "torrent-get":
                result["torrents"] = [
                    dict(name=t["name"], hashString=t["hash"], downloadDir=t["save_path"],
                         torrentFile=t["hash"]+".torrent", status=0, error=0, labels=[],
                         percentDone=t["progress"], leftUntilDone=t["amount_left"],
                         totalSize=t["size"], trackers=[dict(announce=tracker(t["hash"]))],
                         files=[dict(name=t["name"], length=t["size"],
                                     bytesCompleted=t["size"]-t["amount_left"])])
                    for t in s.tasks
                ]
            if method == "torrent-add":
                result["torrent-added"] = {"hashString": TARGET}
            return self.reply({"result": "success", "arguments": result})
        if op == "json":
            result = {"daemon.get_version": "2.1.1", "core.get_enabled_plugins": [],
                      "core.add_torrent_file": TARGET}.get(method, True)
            if method == "core.get_torrents_status":
                result = {
                    t["hash"]: dict(name=t["name"], save_path=t["save_path"], state="Paused",
                                    total_size=t["size"], progress=100*t["progress"],
                                    total_done=t["size"]-t["amount_left"],
                                    is_finished=t["progress"] == 1,
                                    files=[dict(path=t["name"], size=t["size"])],
                                    trackers=[dict(url=tracker(t["hash"]))])
                    for t in s.tasks
                }
            return self.reply({"result": result, "error": None, "id": 1})
        rows = {t["hash"].upper(): [t["hash"].upper(), t["name"], t["save_path"], 0,
                t["size"], int(t["progress"] == 1), t["amount_left"], 0, "",
                t["hash"]+".torrent", 1, "", ""] for t in s.tasks}
        result = 0
        if method == "d.multicall2":
            result = list(rows.values())
        if method == "system.multicall":
            h = args[0][0]["params"][0]
            if args[0][0]["methodName"] == "f.multicall":
                result = []
                for key in rows:
                    result.extend([[[["sample.dat", len(PAYLOAD)]]], [[[tracker(key.lower()), 1]]]])
            elif h in rows:
                result = [[v] for v in rows[h]]
            else:
                result = [{"faultCode": -503, "faultString": "info-hash not found"} for _ in args[0]]
        return self.reply(xmlrpc.client.dumps((result,), methodresponse=True).encode())

    def do_POST(self):
        s = self.server
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        url = urlsplit(self.path)
        op = url.path.split("/")[-1]
        q = parse_qs(url.query)
        h = q.get("hash", [""])[0]
        s.calls[op] += 1
        s.requests.append((op, body, q))
        if hasattr(s, "rpc_calls") and op in ("rpc", "json", "RPC2"):
            return self.repair_rpc(op, body)
        if op == "announce":
            return self.reply(encode({"interval": 1800, "peers": b""}))
        if url.path.startswith("/openApi/"):
            if self.headers.get("Authorization") != SECRET or s.bad_key:
                return self.reply(
                    {
                        "success": False,
                        "errorCode": 403,
                        "errorMessage": "need api auth",
                        "token": SECRET,
                    }
                )
            if op == "fetchBasicInfo.json":
                if getattr(s, "delay", 0):
                    time.sleep(s.delay)
                if getattr(s, "transient", False):
                    s.transient = False
                    return self.reply(b"try again", 503)
                return self.reply({"success": True, "data": {"id": 42, "name": "yema-demo"}})
            if op == "fetchTorrentIdWithPiecesHash.json":
                hashes = json.loads(body)["piecesHashList"]
                s.queries.append(hashes)
                return self.reply(
                    {
                        "success": True,
                        "data": {k: s.index[k] for k in hashes if k in s.index},
                    }
                )
            if op == "generateDownloadKey.json":
                if q["id"] == ["111"]:
                    return self.reply({"success": False, "errorMessage": "种子不存在"})
                return self.reply({"success": True, "data": "secret+token/="})
        if op == "notice":
            return self.reply({"ok": True, "code": 0})
        if op == "test-path-marker":
            return self.reply(b"failed", 500)
        if op == "download1":
            if q.get("token") != ["secret+token/="]:
                return self.reply(b"invalid token", 401)
            return self.reply(s.data)
        if op == "login":
            if s.bad_login:
                return self.reply(b"Fails.")
            return self.reply(
                b"" if s.version == b"2.15.1" else b"Ok.",
                headers={"Set-Cookie": "SID=fake_session; Path=/"},
            )
        if url.path.startswith(
            "/api/v2/"
        ) and "SID=fake_session" not in self.headers.get("Cookie", ""):
            return self.reply(b"Forbidden", 403)
        if op == "webapiVersion":
            return self.reply(s.version)
        if op == "recheck" and getattr(s, "repair", False):
            if getattr(s, "fail_recheck", False):
                return self.reply(b"Fails.", 500)
            for t in s.tasks:
                if t["hash"] == parse_qs(body.decode())["hashes"][0]:
                    t.update(state="checkingUP", progress=0)
        if op in ("resume", "start"):
            if getattr(s, "fail_start", False):
                return self.reply(b"Fails.", 500)
            s.tasks[-1]["state"] = "stalledUP"
            return self.reply(b"Ok.")
        if op == "info":
            if getattr(s, "completed_before_removal", False) and s.calls["info"] == 3:
                s.tasks[-1] = task(TARGET)
            if getattr(s, "checking", 0) and len(s.tasks) == 2:
                s.checking -= 1
                return self.reply(
                    [s.tasks[0], task(TARGET, state="checkingUP", progress=0)]
                )
            ids = q.get("hashes", [""])[0].split("|")
            return self.reply([t for t in s.tasks if not ids[0] or t["hash"] in ids])
        if op == "pieceHashes":
            return self.reply([s.hashes.get(h, SHA).hex()])
        if op == "trackers":
            return self.reply(
                [
                    {
                        "url": s.trackers.get(
                            h, "https://tracker.m-team.cc/announce?passkey=private"
                        )
                    }
                ]
            )
        if op == "files":
            return self.reply(
                [
                    {
                        "name": (
                            getattr(s, "target_filename", "sample.dat")
                            if h == TARGET
                            else s.filename
                        ),
                        "size": len(PAYLOAD),
                        "progress": 1,
                    }
                ]
            )
        if op == "delete":
            old = parse_qs(body.decode())["hashes"][0]
            s.tasks = [t for t in s.tasks if t["hash"] != old]
            return self.reply(b"Ok.")
        if op == "add":
            if getattr(s, "fail_add", False):
                return self.reply(b"Fails.", 500)
            s.tasks.append(task(TARGET))
            s.trackers[TARGET] = announce(42)
            if s.version == b"2.15.1":
                return self.reply(
                    {
                        "added_torrent_ids": [TARGET],
                        "failure_count": 0,
                        "pending_count": 0,
                        "success_count": 1,
                    }
                )
            return self.reply(b"Ok.")
        if op == "renameFile":
            s.target_filename = s.filename
        if op in ("categories", "preferences"):
            return self.reply({})
        if op.endswith(".torrent"):
            return self.reply(SOURCE)
        if op == "json":
            v = json.loads(body)
            method = v["method"]
            s.calls[method] += 1
            t = {
                "name": "sample.dat",
                "save_path": "/tmp/data",
                "progress": 100.0,
                "state": "Paused",
                "total_size": len(PAYLOAD),
                "total_done": len(PAYLOAD),
                "seeding_time": 100,
                "is_finished": True,
                "trackers": [{"url": "http://127.0.0.1/announce"}],
                "files": [{"path": "sample.dat", "size": len(PAYLOAD)}],
            }
            result = {
                "daemon.get_version": "2.1.1",
                "core.get_enabled_plugins": ["Label"],
                "label.get_labels": [],
                "core.get_torrents_status": {H: t},
                "core.add_torrent_file": TARGET,
            }.get(method, True)
            return self.reply({"result": result, "error": None, "id": 1})
        if op == "RPC2":
            args, method = xmlrpc.client.loads(body)
            s.calls[method] += 1
            row = [
                H.upper(),
                "sample.dat",
                "/tmp/data",
                0,
                len(PAYLOAD),
                1,
                0,
                0,
                "",
                "/other.torrent",
                1,
                "",
                "",
            ]
            result = 0
            if method == "d.multicall2":
                result = [row]
            if method == "system.multicall":
                if args[0][0]["methodName"] == "f.multicall":
                    result = [
                        [[["sample.dat", len(PAYLOAD)]]],
                        [[["http://127.0.0.1/announce"]]],
                    ]
                elif args[0][0]["params"][0] == H.upper():
                    result = [[n] for n in row]
                else:
                    result = [
                        {
                            "faultCode": -503,
                            "faultString": "invalid parameters: info-hash not found",
                        }
                        for _ in args[0]
                    ]
            return self.reply(
                xmlrpc.client.dumps((result,), methodresponse=True).encode()
            )
        return self.reply(b"Ok.")

    do_GET = do_POST


class TestCLI(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name)
        self.path = self.home / "config.yaml"
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("YMPT")}
        self.env.update(
            YMPT_HOME=str(self.home),
            YEMAPT_AUTH_KEY=SECRET,
            NO_PROXY="127.0.0.1,localhost",
        )
        bind = getattr(self, "api_bind", "127.0.0.1")
        s = self.s = http.server.ThreadingHTTPServer((bind, 0), Handler)
        self.addCleanup(s.server_close)
        self.addCleanup(s.shutdown)
        threading.Thread(target=s.serve_forever, args=(0.02,), daemon=True).start()
        s.bad_login = s.bad_key = False
        s.index, s.data, s.hashes = {PH: 123}, DATA, {}
        s.tasks, s.trackers, s.calls = [task()], {}, Counter()
        s.version, s.filename = b"2.11.0", "sample.dat"
        s.requests, s.queries = [], []
        self.url = f"http://{bind}:{s.server_port}"
        self.cfg = {
            "yemapt": {
                "host": self.url,
                "auth_key": SECRET,
                "expected_user_id": 42,
                "rate_limit_rps": 5000,
                "max_retries": 0,
            },
            "clients": [
                {
                    "id": "local",
                    "type": "qbittorrent",
                    "url": self.url,
                    "password": PASSWORD,
                }
            ],
            "seed": {
                "policy": {
                    "add_interval": 0,
                    "add_paused": True,
                    "enable_takeover": True,
                }
            },
        }
        self.write()

    def write(self):
        self.path.write_text(json.dumps(self.cfg, indent=2), encoding="utf8")

    def cli(self, *args, code=0, json_out=True):
        p = subprocess.run(
            [BIN, *args, *(["--json"] if json_out else [])],
            env=self.env,
            check=False,
            timeout=20,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            encoding="utf8",
        )
        self.assertEqual(p.returncode, code, (args, p.stdout, p.stderr))
        for secret in [
            PASSWORD,
            SECRET,
            "fake_session",
            "secret+token",
            "passkey=private",
        ]:
            self.assertNotIn(secret, p.stderr + p.stdout)
        self.stderr = p.stderr
        if code in (1, 2):
            self.assertEqual(p.stdout, "")
            return p.stderr
        return json.loads(p.stdout) if json_out else p.stdout

    def test_config(self):
        self.path.unlink()
        self.cli("config", "init", "--template", "--full")
        if os.name == "posix":
            self.assertEqual(self.path.stat().st_mode & 0o777, 0o600)
        self.cli("config", "check", "--offline")
        self.env["YMPT__SEED__POLICY__CATEGORY"] = "overridden"
        c = self.cli("config")["effective"]
        self.assertEqual(c["seed"]["policy"]["category"], "overridden")
        self.assertEqual(c["clients"][0]["seed"]["policy"]["upload_limit"], "10MiB/s")
        self.path.write_text("seed:\n  policy:\n    upload_limt: 5\n")
        self.assertIn("upload_limt", self.cli("config", "check", "--offline", code=2))
        self.path.write_text("seed:\n  policy:\n    upload_limit: 2xyz\n")
        self.assertIn("upload_limit", self.cli("config", code=2))

    def test_scalar_environment(self):
        self.cfg["yemapt"]["batch_size"] = "${YMPT_BATCH:-30}"
        self.cfg["clients"][0]["enabled"] = "${YMPT_ENABLE:-true}"
        self.cfg["clients"][0]["username"] = "${YMPT_NAME:-123}"
        self.env["YMPT__SEED__POLICY__ENABLE_TAKEOVER"] = "false"
        self.write()
        c = self.cli("config")["effective"]
        self.assertEqual(c["yemapt"]["batch_size"], 30)
        self.assertIs(c["clients"][0]["enabled"], True)
        self.assertEqual(c["clients"][0]["username"], "123")
        self.assertIs(c["clients"][0]["seed"]["policy"]["enable_takeover"], False)
        self.env["YMPT_BATCH"] = "1.5"
        self.cli("config", code=2)
        self.env["YMPT_BATCH"] = "20"
        self.cfg["seed"]["policy"]["ignore_foreign_users"] = ["042"]
        self.write()
        self.cli("config", code=2)

    def test_read_only_and_refresh(self):
        self.s.tasks += [
            task("a" * 40),
            task("b" * 40, progress=0.1),
            task("c" * 40, state="checkingUP"),
        ]
        self.cli("seed", code=2)
        report = self.cli("seed", "-n")
        self.assertEqual(
            report["summary"]["counts"], {"incomplete": 2, "cross-seed": 1}
        )
        self.assertEqual(self.s.queries, [[PH]])
        self.cli(
            "seed", "check", "--filter", "actionable", "-o", "json", json_out=False
        )
        self.assertEqual(len(self.s.queries), 1)
        self.assertEqual(self.s.calls["pieceHashes"], 2)
        self.cli("seed", "check", "--refresh")
        self.assertEqual(len(self.s.queries), 2)
        self.assertFalse(self.s.calls["download1"] or self.s.calls["add"])
        self.assertEqual(self.cli("cache")["hits"], 1)
        self.cli("cache", "clear", "--all")
        self.assertEqual(self.cli("cache")["hits"], 0)

    def test_seed_table_only_shows_actions_and_failures(self):
        self.s.tasks.extend(
            task(f"{i:040x}", name=f"pending-{i}", progress=0.1)
            for i in range(1, 301)
        )
        for args in [("seed", "-n"), ("seed", "check")]:
            self.assertNotIn("pending-300", self.cli(*args, json_out=False))
            preview = self.cli(*args)
            self.assertEqual(len(preview["items"]), 1)
            self.assertTrue(preview["items"][0]["actionable"])
            self.assertEqual(preview["summary"]["scanned"], 301)
            self.assertEqual(len(self.cli(*args, "--filter", "all")["items"]), 301)
        self.assertEqual(self.cli("seed", "-n", "--limit", "0")["items"], [])
        self.cli("seed", "-y", "--filter", "takeover", code=2)
        limited = self.cli("seed", "-y", "--limit", "0", json_out=False)
        self.assertEqual(len(limited.splitlines()), 1)
        self.assertIn("扫描 301  新增 0", limited)
        self.s.fail_add = True
        failed = self.cli("seed", "-y", code=3, json_out=False)
        self.assertIn("failed", failed)
        self.assertIn("sample.dat", failed)
        self.assertNotIn("pending-", failed)
        self.s.fail_add = False
        output = self.cli("seed", "-y", json_out=False)
        self.assertEqual(len(output.splitlines()), 3)
        self.assertIn("added", output)
        self.assertIn("扫描 301  新增 1", output)
        self.assertNotIn("pending-", output)
        unchanged = self.cli("seed", "-y", json_out=False)
        self.assertEqual(len(unchanged.splitlines()), 1)
        self.assertIn("扫描 302  新增 0", unchanged)
        self.assertEqual(self.cli("seed", "-y")["items"], [])
        self.assertEqual(len(self.cli("seed", "-y", "--filter", "all")["items"]), 301)

    def repair_setup(self):
        self.s.tasks = [task(), task(TARGET, state="stoppedDL", progress=.9, amount_left=100)]
        self.s.trackers[TARGET] = announce(42)
        self.s.repair = True
        self.write()

    def test_repair(self):
        self.repair_setup()
        args = ("seed", "repair", "--info-hash", TARGET)
        item = self.cli(*args, "-n")["items"][0]
        self.assertEqual(item["source_hash"], H)
        self.assertEqual(item["progress_percent"], 90)
        self.assertEqual(item["source_trackers"], ["tracker.m-team.cc"])
        self.assertTrue(item["actionable"])
        self.assertFalse(self.s.calls["recheck"] + self.s.calls["delete"])
        r = self.cli(*args, "-y")
        self.assertEqual(r["summary"]["added"], 0)
        self.assertEqual(r["items"][0]["result"], "recheck_requested")
        writes = [(op, body) for op, body, _ in self.s.requests
                  if op in ("delete", "recheck", "start", "resume", "stop", "pause", "add")]
        self.assertEqual([x[0] for x in writes], ["delete", "recheck"])
        self.assertEqual(parse_qs(writes[0][1].decode()), {"hashes": [TARGET], "deleteFiles": ["false"]})
        self.assertEqual(parse_qs(writes[1][1].decode())["hashes"], [H])
        self.assertEqual(self.s.requests[-1][0], "recheck")
        self.assertEqual(self.s.tasks[0]["state"], "checkingUP")
        self.assertFalse(self.s.queries or self.s.calls["download1"])
        self.assertEqual(self.cli(*args, "-y")["items"], [])
        # Only a separate seed invocation after client-side completion may add it.
        self.s.tasks = [task()]
        self.assertEqual(self.cli("seed", "--mode", "cross-seed", "-y")["summary"]["added"], 1)

    def test_repair_table_only_shows_actions_and_failures(self):
        self.repair_setup()
        other = "a" * 40
        self.s.tasks.append(task(other, name="unmatched", save_path="/other",
                                 state="pausedDL", progress=0.5, amount_left=512))
        self.s.trackers[other] = announce(42, 456)
        args = ("seed", "repair")
        preview = self.cli(*args, "-n", json_out=False)
        self.assertEqual(preview.splitlines()[0].split("\t"),
                         ["客户端", "状态", "Torrent ID", "进度", "原种站点", "名称"])
        self.assertIn("90.00%\ttracker.m-team.cc", preview)
        self.assertIn("扫描 3  可修复 1  已请求校验 0  失败 0", preview)
        self.assertNotIn("本轮汇总", self.stderr)
        self.assertNotIn("no_source", preview)
        self.assertNotIn("unmatched", preview)
        self.assertEqual([t["info_hash"] for t in self.cli(*args, "-n")["items"]], [TARGET])
        self.assertIn("unmatched", self.cli(*args, "-n", "--filter", "all", json_out=False))
        output = self.cli(*args, "-y", json_out=False)
        self.assertIn("recheck_requested", output)
        self.assertIn("已请求校验 1", output)
        self.assertIn("90.00%\ttracker.m-team.cc", output)
        self.assertNotIn("unmatched", output)
        self.assertIn("扫描 3", output)
        self.assertEqual(len(self.cli(*args, "-y", json_out=False).splitlines()), 1)
        self.assertEqual(self.cli(*args, "-y")["items"], [])
        self.assertEqual(self.cli(*args, "-y", "--filter", "all")["items"][0]["result"], "no_source")
        self.repair_setup()
        self.s.fail_recheck = True
        failed = self.cli(*args, "-y", code=3, json_out=False)
        self.assertIn("failed", failed)
        self.assertIn("sample.dat", failed)

    def test_repair_progress_and_tracker_privacy(self):
        self.repair_setup()
        self.s.tasks[-1].update(progress=0.999999, amount_left=1)
        self.s.trackers[H] = "https://user:fake_client_password@tracker.example.org:8443/private-path/announce?passkey=private"
        args = ("seed", "repair", "-n")
        output = self.cli(*args, json_out=False)
        self.assertIn(">99.99%", output)
        self.assertNotIn("private-path", output)
        report = self.cli(*args)
        self.assertEqual(report["items"][0]["source_trackers"], ["tracker.example.org"])
        self.assertAlmostEqual(report["items"][0]["progress_percent"], 99.9999)
        self.assertEqual(report["summary"]["actionable"], 1)
        self.assertEqual(report["summary"]["recheck_requested"], 0)

    def test_repair_batch_does_not_wait_for_checks(self):
        self.repair_setup()
        other, target = "a"*40, "b"*40
        self.s.tasks.extend([task(other, save_path="/tmp/other"),
                             task(target, save_path="/tmp/other", state="pausedDL",
                                  progress=.8, amount_left=200)])
        self.s.trackers[target] = announce(42, 456)
        r = self.cli("seed", "repair", "-y")
        self.assertEqual([x["result"] for x in r["items"]], ["recheck_requested"] * 2)
        self.assertEqual([t["state"] for t in self.s.tasks], ["checkingUP"] * 2)
        self.assertEqual(self.s.calls["recheck"], 2)
        self.assertFalse(self.s.calls["download1"] + self.s.calls["add"])

    def test_repair_rpc_clients(self):
        for h, data in [(H, SOURCE), (TARGET, DATA)]:
            (self.home / (h + ".torrent")).write_bytes(data)
        for kind, path, remove, check, start, add in [
            ("transmission", "", "torrent-remove", "torrent-verify", "torrent-start", "torrent-add"),
            ("deluge", "", "core.remove_torrent", "core.force_recheck", "core.resume_torrent", "core.add_torrent_file"),
            ("rtorrent", "/RPC2", "d.erase", "d.check_hash", "d.start", "load.raw"),
        ]:
            with self.subTest(kind=kind):
                self.s.rpc_calls = []
                self.cfg["clients"][0].update(type=kind, url=self.url+path,
                    torrent_source={"mode": "local", "root": str(self.home)})
                self.repair_setup()
                r = self.cli("seed", "repair", "-y")
                self.assertEqual(r["items"][0]["result"], "recheck_requested")
                expected = (1 - 100 / len(PAYLOAD)) * 100 if kind == "rtorrent" else 90
                self.assertAlmostEqual(r["items"][0]["progress_percent"], expected)
                self.assertEqual(r["items"][0]["source_trackers"], ["127.0.0.1"])
                self.assertEqual(r["summary"]["recheck_requested"], 1)
                self.assertEqual(r["summary"]["added"], 0)
                writes = [(k,v) for k,v in self.s.rpc_calls if k in (remove,check,start,add)]
                self.assertEqual([k for k,_ in writes], [remove, check])
                self.assertEqual(self.s.rpc_calls[-1][0], check)
                self.assertIn(TARGET, str(writes[0][1]).lower())
                if kind == "transmission":
                    self.assertFalse(writes[0][1]["delete-local-data"])
                if kind == "deluge":
                    self.assertEqual(writes[0][1], [TARGET, False])
                self.assertIn(H, str(writes[1][1]).lower())
                self.assertFalse(self.s.queries or self.s.calls["download1"])

    def test_repair_protection(self):
        self.repair_setup()
        args = ("seed", "repair", "-y", "--filter", "all")
        source = self.s.tasks.pop(0)
        self.assertEqual(self.cli(*args)["items"][0]["result"], "no_source")
        self.s.tasks.extend([source, task("b"*40)])
        self.assertEqual(self.cli(*args)["items"][0]["result"], "multiple_sources")
        self.s.tasks.pop()
        self.s.target_filename = "other.dat"
        self.assertEqual(self.cli(*args)["items"][0]["result"], "no_source")
        self.s.target_filename = "sample.dat"
        self.s.hashes[H] = b"x"*20
        self.assertEqual(self.cli(*args)["items"][0]["result"], "no_source")
        self.s.hashes.clear()
        self.s.trackers[TARGET] = announce(777)
        self.assertEqual(self.cli(*args)["items"], [])
        self.s.trackers[TARGET] = announce(42)
        self.s.tasks[0]["state"] = "checkingDL"
        self.assertEqual(self.cli(*args)["items"], [])
        self.assertFalse(self.s.calls["delete"] + self.s.calls["add"])

    def test_repair_rechecks_live_progress(self):
        self.repair_setup()
        self.s.completed_before_removal = True
        self.cli("seed", "repair", "-y", code=3)
        self.assertFalse(self.s.calls["delete"] + self.s.calls["recheck"])

    def test_repair_recheck_failure(self):
        self.repair_setup()
        self.s.fail_recheck = True
        r = self.cli("seed", "repair", "-y", code=3)
        self.assertEqual(r["items"][0]["result"], "failed")
        self.assertEqual([t["hash"] for t in self.s.tasks], [H])
        self.assertFalse(self.s.calls["add"] + self.s.calls["start"])

    def test_qb(self):
        self.s.version = b"2.15.1"
        self.cli("config", "check")
        r = self.cli(
            "seed", "-y", "--client", "local", "--tracker", "mteam", "--info-hash", H
        )
        self.assertEqual(r["summary"]["added"], 1)
        body = next(b for op, b, q in self.s.requests if op == "add")
        for k, v in [
            ("autoTMM", "false"),
            ("skip_checking", "true"),
            ("stopped", "true"),
            ("dlLimit", "204800"),
        ]:
            self.assertIn(f'name="{k}"\r\n\r\n{v}'.encode(), body)
        self.assertFalse(self.s.calls["delete"])
        self.assertEqual(self.cli("seed", "-y")["summary"]["counts"], {"seeding": 1})
        self.assertEqual(self.s.calls["add"], 1)

    def test_repeated_hook_checks_only_live_siblings(self):
        hook = ("--info-hash", H)
        self.cli("seed", "-y", *hook)
        self.assertEqual(
            self.cli("seed", "check", *hook)["summary"]["counts"], {"seeding": 1}
        )
        self.assertEqual(self.cli("seed", "-y", *hook)["summary"]["added"], 0)
        self.s.tasks[-1]["state"] = "checkingUP"
        self.assertEqual(
            self.cli("seed", "-y", "--filter", "all", *hook)["items"][0]["result"], "target_incomplete"
        )
        self.assertEqual(self.cli("seed", "-y")["summary"]["counts"], {"incomplete": 1})
        self.assertEqual(self.s.calls["generateDownloadKey.json"], 1)
        self.s.tasks[-1]["state"] = "stoppedUP"
        self.s.trackers[TARGET] = announce(77)
        self.assertEqual(self.cli("seed", "-y", *hook)["summary"]["taken_over"], 0)
        self.assertEqual(self.s.calls["generateDownloadKey.json"], 1)
        self.assertFalse(self.s.calls["delete"])
        self.s.tasks = [task()]
        self.assertEqual(self.cli("seed", "-y", *hook)["summary"]["added"], 1)
        self.assertEqual(self.s.calls["add"], 2)
        # Only the explicit full scan during recheck may omit hashes.
        self.assertEqual(
            sum(not q.get("hashes") for op, _, q in self.s.requests if op == "info"), 1
        )

    def test_protection_and_update(self):
        self.s.tasks.append(task(TARGET))
        self.s.trackers[TARGET] = announce(1088)
        p = self.cfg["seed"]["policy"]
        p.update(ignore_foreign_users=["1088"], takeover_mode="update_tracker")
        self.write()
        self.assertEqual(self.cli("seed", "-y")["summary"]["counts"], {"protected": 1})
        p.update(ignore_foreign_users=[])
        self.write()
        r = self.cli("seed", "--mode", "takeover", "-y")
        self.assertEqual(r["summary"]["taken_over"], 1)
        self.assertEqual(self.s.calls["editTracker"], 1)
        self.assertEqual(self.s.calls["delete"], 0)

    def replace_foreign(self):
        self.cfg["seed"]["policy"].update(
            takeover_mode="replace", add_paused=False, replace_verify_timeout="10s"
        )
        self.cfg["yemapt"]["tracker_domains"] = ["localhost"]
        self.write()
        local = self.url.replace("127.0.0.1", "localhost")
        tracker = announce(42).replace("https://tracker.yemapt.org", local)
        new, self.s.data = torrent("replacement", tracker=tracker)
        r = self.cli("seed", "-y", "--no-cache", "--mode", "takeover")
        self.assertEqual(r["summary"]["taken_over"], 1, r)
        return new

    def test_replace_and_validation(self):
        self.s.version = b"2.10.4"
        self.s.tasks = [task(TARGET)]
        self.s.trackers[TARGET] = announce(9999)
        for self.s.data in [
            b"not a torrent",
            torrent("ympt", uid=7)[1],
            DATA.replace(
                b"4:info", encode("announce-list") + encode([[announce(7)]]) + b"4:info"
            ),
            DATA.replace(
                b"12:piece length",
                encode("name.utf-8") + encode("other.dat") + b"12:piece length",
            ),
            torrent("ympt", sha=b"x" * 20)[1],
        ]:
            self.cli("seed", "-y", code=3)
            self.assertFalse(self.s.calls["delete"])
        self.s.data = DATA
        self.cli("seed", "-y")
        self.assertEqual(self.s.calls["delete"], 0)
        self.assertEqual(self.s.calls["editTracker"], 1)
        self.assertEqual(self.s.calls["add"], 0)

    def test_takeover_failure_preserves_original(self):
        self.s.trackers[H] = announce(77)
        policy = self.cfg["seed"]["policy"]
        policy.pop("enable_takeover")
        self.write()
        self.cli("seed", "-y")
        self.assertEqual(self.s.calls["generateDownloadKey.json"], 0)
        policy.update(enable_takeover=True, takeover_mode="update_tracker")
        self.write()
        self.cli("seed", "-y")
        self.assertEqual(self.s.calls["add"], 0)
        policy.update(takeover_mode="replace")
        self.write()
        self.s.fail_add = True
        self.cli("seed", "-y", code=3)
        self.assertEqual(self.s.calls["delete"], 0)
        self.assertEqual(self.s.tasks[0]["hash"], H)
        self.s.fail_add = False
        self.assertEqual(self.cli("seed", "-y")["summary"]["taken_over"], 1)
        self.assertEqual(self.s.calls["delete"], 1)
        self.assertIn(
            b"deleteFiles=false",
            next(b for op, b, _ in self.s.requests if op == "delete"),
        )

    def test_replacement_waits_and_confirms_start(self):
        self.s.trackers[H] = announce(77)
        self.cfg["seed"]["policy"].update(
            takeover_mode="replace", add_paused=False, replace_verify_timeout="4s"
        )
        self.write()
        self.s.checking = 2
        self.cli("seed", "-y")
        ops = [
            op for op, _, _ in self.s.requests if op in ("recheck", "start", "delete")
        ]
        self.assertEqual(ops, ["recheck", "start", "delete"])
        self.assertEqual(self.s.tasks[0]["state"], "stalledUP")

    def test_replacement_timeout_and_start_failure(self):
        self.s.trackers[H] = announce(77)
        for delay in (10, 0):
            self.s.tasks = [task()]
            self.s.checking = delay
            self.s.fail_start = True
            self.cfg["seed"]["policy"].update(
                takeover_mode="replace", add_paused=False, replace_verify_timeout="1s"
            )
            self.write()
            self.cli("seed", "-y", "--no-cache", code=3)
            self.assertEqual(self.s.calls["delete"], 0)
            self.assertEqual(self.s.calls["start"], int(not delay))

    def test_v2_mixed_list(self):
        self.s.tasks.append(task("a" * 64))
        self.cli("config", "check")
        result = self.cli("seed", "check")
        self.assertEqual(
            result["summary"]["counts"], {"unsupported_v2": 1, "cross-seed": 1}
        )

    def test_stale_negative(self):
        self.s.index = {}
        self.cli("seed", "-y")
        self.assertEqual(self.cli("cache")["misses"], 1)
        self.cli("cache", "clear", "--pt-miss")
        self.s.index = {PH: 111}
        self.cli("seed", "-n")
        self.s.index = {PH: 123}
        self.assertEqual(self.cli("seed", "-y")["items"][0]["torrent_id"], 123)
        self.assertEqual(self.s.calls["generateDownloadKey.json"], 2)

    def test_timeout_and_retry(self):
        self.cfg["yemapt"].update(max_retries=1, retry_backoff="1ms")
        self.write()
        self.s.transient = True
        self.cli("seed", "-n")
        self.assertEqual(self.s.calls["fetchBasicInfo.json"], 2)
        self.s.delay = 0.25
        self.cfg["yemapt"].update(timeout="40ms", max_retries=0)
        self.write()
        self.assertIn("timeout", self.cli("seed", "-y", code=1))
        self.assertEqual(self.s.calls["add"], 0)

    def test_filtered_ownership_and_limits(self):
        self.s.tasks += [task(TARGET, category="no-cross")]
        self.s.trackers[TARGET] = announce(42)
        self.cfg["seed"]["filter"] = {"exclude_categories": ["no-cross"]}
        self.write()
        self.assertEqual(
            self.cli("seed", "--tracker", "mteam", "-y")["summary"]["counts"],
            {"seeding": 1},
        )
        self.s.tasks = [task()]
        self.assertEqual(self.cli("seed", "--limit", "0", "-y")["summary"]["added"], 0)
        self.assertEqual(self.s.calls["download1"], 0)

    def test_multi_client_and_secret_file(self):
        self.cfg["clients"].append(dict(self.cfg["clients"][0], id="second"))
        key = self.home / "key"
        key.write_text(SECRET + "\n")
        self.cfg["yemapt"].pop("auth_key")
        self.cfg["yemapt"]["auth_key_file"] = str(key)
        self.write()
        report = self.cli("seed", "check", "--client", "local,second")
        self.assertEqual(report["summary"]["scanned"], 2)
        self.assertEqual(self.s.queries, [[PH]])
        self.assertEqual(self.s.calls["pieceHashes"], 1)
        self.cli("seed", "--client", "unknown", "-y", code=2)
        self.assertFalse(self.s.calls["add"])

    def test_incomplete_never_injected(self):
        self.s.tasks = [task(progress=0.7, amount_left=10)]
        self.cfg["seed"]["filter"] = {"only_completed": False}
        self.cfg["seed"]["policy"]["skip_checking"] = "always"
        self.write()
        report = self.cli("seed", "-y", "--filter", "all")
        self.assertEqual(report["items"][0]["torrent_id"], 123)
        self.assertEqual(report["items"][0]["status"], "incomplete")
        self.assertFalse(self.s.calls["download1"])

    def test_batching(self):
        self.s.tasks = [task(f"{i:040x}") for i in range(101)]
        self.s.hashes = {t["hash"]: bytes.fromhex(t["hash"]) for t in self.s.tasks}
        self.cli("seed", "check")
        self.assertEqual(sorted(map(len, self.s.queries)), [1, 100])

    def test_custom_domain(self):
        self.cfg["yemapt"]["tracker_domains"] = ["tracker.example.org"]
        self.write()
        self.s.trackers[H] = announce(42).replace(
            "tracker.yemapt.org", "tracker.example.org"
        )
        self.assertEqual(self.cli("seed", "check", "--filter", "all")["items"][0]["status"], "seeding")
        calls = self.s.calls["trackers"]
        self.cfg["yemapt"]["tracker_domains"].append("TRACKER.EXAMPLE.ORG")
        self.write()
        self.assertEqual(self.cli("seed", "check", "--filter", "all")["items"][0]["status"], "seeding")
        self.assertEqual(self.s.calls["trackers"], calls)
        self.cfg["yemapt"]["tracker_domains"] = []
        self.write()
        self.assertEqual(self.cli("seed", "check")["items"][0]["status"], "cross-seed")
        self.assertGreater(self.s.calls["trackers"], calls)
        self.cfg["yemapt"]["tracker_domains"] = ["tracker.example.org"]
        self.write()
        self.s.trackers[H] = self.s.trackers[H].replace(
            "example.org", "example.org.invalid"
        )
        self.assertEqual(self.cli("seed", "check")["items"][0]["status"], "cross-seed")

    @unittest.skipUnless(Path("/dev/shm").is_dir(), "requires a second mount")
    def test_link_preflight_rejects_cross_device(self):
        root = self.home.resolve()
        if root.stat().st_dev == Path("/dev/shm").stat().st_dev:
            self.skipTest("same filesystem")
        source = root / self.s.filename
        source.write_bytes(PAYLOAD)
        with tempfile.TemporaryDirectory(dir="/dev/shm") as dest:
            self.cfg["clients"][0]["data_path_mappings"] = [
                {"from": "/tmp/data", "to": str(root)},
                {"from": "/links", "to": dest},
            ]
            self.cfg["seed"]["policy"]["link_dir"] = "/links"
            self.write()
            self.cli("config", "check", "--offline")
            self.cli("config", "check", code=1)
            self.assertIn("link_dir", self.stderr)
            self.assertFalse(list(Path(dest).iterdir()))
            self.assertEqual(source.read_bytes(), PAYLOAD)

    @unittest.skipUnless(os.name == "posix", "POSIX links")
    def test_verified_hardlinks(self):
        root = self.home.resolve()
        links = root / "links"
        links.mkdir()
        source = root / "renamed.dat"
        self.s.filename = source.name
        self.cfg["clients"][0]["data_path_mappings"] = [
            {"from": "/tmp/data", "to": str(root)}
        ]
        self.cfg["seed"]["policy"].update(link_dir="/tmp/data/links", add_paused=False)
        self.write()
        self.cli("seed", "check")
        self.assertFalse(list(links.iterdir()))
        source.write_bytes(b"x" * len(PAYLOAD))
        self.cli("seed", "-y", code=3)
        self.assertFalse(list(links.iterdir()))
        source.unlink()
        source.symlink_to(self.path)
        self.cli("config", "check", code=1)
        self.assertFalse(list(links.iterdir()))
        self.cli("seed", "-y", code=3)
        self.assertFalse(self.s.calls["add"])
        source.unlink()
        source.write_bytes(PAYLOAD)
        self.cli("config", "check")
        self.assertFalse(list(links.iterdir()))
        result = self.cli("seed", "-y")
        self.assertEqual(result["summary"]["added"], 1)
        self.assertTrue(source.samefile(links / TARGET / "sample.dat"))
        (links / "ignore").mkdir()
        (links / ("f" * 40)).symlink_to(root)
        self.assertEqual(self.cli("cache", "links"), {"scanned": 1, "candidates": []})
        body = next(b for op, b, _ in self.s.requests if op == "add")
        self.assertIn(f"/tmp/data/links/{TARGET}".encode(), body)
        self.assertIn(b'name="stopped"\r\n\r\ntrue', body)
        self.assertFalse(self.s.calls["renameFile"])
        self.assertEqual(self.s.calls["recheck"], 1)
        self.s.tasks = [task()]
        self.assertEqual(
            self.cli("cache", "links")["candidates"], [str(links / TARGET)]
        )
        self.cfg["clients"].append(
            {"type": "qbittorrent", "id": "offline", "url": "http://127.0.0.1:1"}
        )
        self.write()
        self.cli("cache", "links", code=1)
        self.cfg["clients"].pop()
        self.write()
        self.assertTrue(source.samefile(links / TARGET / "sample.dat"))
        self.cli("seed", "-y", code=3)
        self.assertEqual(source.read_bytes(), PAYLOAD)

    def test_history_and_notify_proxy(self):
        self.cfg["daemon"] = {"notify_proxy": "http://demo:private-value@127.0.0.1:3128"}
        self.write()
        self.assertEqual(self.cli("config")["effective"]["daemon"]["notify_proxy"], "***")
        self.assertEqual(self.cli("cache", "history")["history"], [])
        self.cli("seed", "-y")
        rows = self.cli("cache", "history", "--limit", "1")["history"]
        self.assertEqual(len(rows), 1)
        self.assertGreater(rows[0]["scanned"], 0)
        self.assertEqual(self.cli("cache", "history", "--failed")["history"], [])
        self.assertIn("触发方式", self.cli("cache", "history", json_out=False))
        self.cfg["daemon"]["notify_proxy"] = "http://[invalid"
        self.write()
        self.cli("config", code=2)

    def test_network_proxy_mode_and_direct_override(self):
        # Default network.proxy_mode is system and respects HTTP_PROXY.
        self.assertEqual(
            self.cli("config")["effective"]["network"]["proxy_mode"], "system"
        )
        # Route an unresolvable host through HTTP_PROXY=self.url to prove system proxy works.
        self.cfg["yemapt"]["host"] = "http://yemapt-proxy-check.invalid"
        self.write()
        proxy_env = {
            **self.env,
            "HTTP_PROXY": self.url,
            "http_proxy": self.url,
            "NO_PROXY": "",
            "no_proxy": "",
        }
        r = subprocess.run(
            [str(BIN), "--json", "-c", str(self.path), "config", "check"],
            env=proxy_env,
            text=True,
            capture_output=True,
            timeout=15,
        )
        self.assertEqual(r.returncode, 0, r.stderr)

        # With a broken HTTP_PROXY, network.proxy_mode=direct connects directly and succeeds.
        self.cfg["yemapt"]["host"] = self.url
        self.cfg["network"] = {"proxy_mode": "direct"}
        self.write()
        dead_proxy_env = {
            **self.env,
            "HTTP_PROXY": "http://127.0.0.1:1",
            "http_proxy": "http://127.0.0.1:1",
            "NO_PROXY": "",
            "no_proxy": "",
        }
        r = subprocess.run(
            [str(BIN), "--json", "-c", str(self.path), "config", "check"],
            env=dead_proxy_env,
            text=True,
            capture_output=True,
            timeout=15,
        )
        self.assertEqual(r.returncode, 0, r.stderr)

        # Per-component direct overrides work even when global proxy_mode is system.
        self.cfg["network"] = {"proxy_mode": "system"}
        self.cfg["yemapt"]["proxy"] = "direct"
        self.cfg["clients"][0]["proxy"] = "direct"
        self.write()
        eff = self.cli("config")["effective"]
        self.assertEqual(eff["yemapt"]["proxy"], "direct")
        self.assertEqual(eff["clients"][0]["proxy"], "direct")
        r = subprocess.run(
            [str(BIN), "--json", "-c", str(self.path), "config", "check"],
            env=dead_proxy_env,
            text=True,
            capture_output=True,
            timeout=15,
        )
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_bad_config_field_and_help(self):
        self.cfg["daemon"] = {"notify_on": "unknown"}
        self.write()
        self.assertEqual(
            json.loads(self.cli("config", code=2))["config_path"], "daemon.notify_on"
        )
        for shell in ("bash", "zsh", "fish", "powershell"):
            self.assertIn(
                "ympt", self.cli("completions", shell, json_out=False).lower()
            )
        self.assertIn("ympt", self.cli("man", json_out=False).lower())

    @unittest.skipUnless(os.name == "posix", "POSIX signals")
    def test_authenticated_trigger(self):
        with socket.socket() as port:
            port.bind(("127.0.0.1", 0))
            address = f"127.0.0.1:{port.getsockname()[1]}"
        token = "temporary-local-test-token"
        self.cfg["daemon"] = {
            "listen": address,
            "token": token,
            "tasks": {"seed": {"enabled": False}},
            "webhook": self.url + "/api/webhooks/test-path-marker",
            "notify_format": "discord",
        }
        self.write()
        self.assertNotIn(token, str(self.cli("config")))
        index = self.s.index
        self.s.index = {}
        self.cli("seed", "check")
        self.assertEqual(self.cli("cache")["misses"], 1)
        self.s.index = index

        def post(key, hashval):
            req = urllib.request.Request(
                f"http://{address}/api/webhook",
                data=json.dumps({"info_hash": hashval}).encode(),
                headers={"Authorization": "Bearer " + key},
            )
            try:
                with urllib.request.urlopen(req, timeout=3) as res:
                    return res.status
            except urllib.error.HTTPError as err:
                err.close()
                return err.code

        with subprocess.Popen(
            [BIN, "daemon", "--no-web", "--json", "-vv"],
            env=self.env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        ) as proc:
            try:
                self.until((self.home / "healthy").exists)
                with socket.create_connection(
                    ("127.0.0.1", int(address.split(":")[1])), timeout=2
                ):
                    start = time.monotonic()
                    self.assertEqual(post("incorrect", H), 401)
                    self.assertLess(time.monotonic() - start, 1.5)
                # Send headers and body separately, as urllib can do on macOS.
                with socket.create_connection(
                    ("127.0.0.1", int(address.split(":")[1])), timeout=2
                ) as split:
                    split.sendall(
                        b"POST /api/webhook HTTP/1.1\r\nHost: localhost\r\n"
                        b"Authorization: Bearer incorrect\r\nContent-Length: 2\r\n\r\n"
                    )
                    split.settimeout(0.2)
                    with self.assertRaises(socket.timeout):
                        split.recv(1)
                    split.settimeout(2)
                    split.sendall(b"{}")
                    with split.makefile("rb") as reply:
                        self.assertTrue(reply.readline().startswith(b"HTTP/1.1 401 "))
                for _ in range(18):
                    self.assertEqual(post("incorrect", H), 401)
                self.assertEqual(post(token, "bad"), 400)
                self.assertFalse(self.s.calls["add"])
                self.assertEqual(post(token, H), 202)
                self.until(lambda: self.s.calls["test-path-marker"] > 0)
            finally:
                proc.terminate()
                out, err = proc.communicate(timeout=8)
        self.assertEqual(json.loads(out)["summary"]["added"], 1)
        logs = b"".join(p.read_bytes() for p in (self.home / "logs").glob("*.log"))
        for secret in (b"test-path-marker", token.encode()):
            self.assertNotIn(secret, logs + out + err)
        self.assertIn("通知发送失败".encode(), err)
        self.assertIn(
            "content",
            json.loads(
                next(b for op, b, _ in self.s.requests if op == "test-path-marker")
            ),
        )

    def test_layout(self):
        self.s.filename = "renamed.dat"
        self.cfg["seed"]["policy"]["layout_mismatch_policy"] = "skip"
        self.write()
        for command in ("check", "--dry-run"):
            item = self.cli("seed", command)["items"][0]
            self.assertEqual(item["layout"], "pending")
        self.assertFalse(self.s.calls["generateDownloadKey.json"])
        self.assertFalse(self.s.calls["download1"])
        self.assertEqual(self.cli("seed", "-y", "--filter", "all")["items"][0]["result"], "mismatch")
        self.assertEqual(self.cli("seed", "check")["items"], [])
        r = self.cli("seed", "check", "--filter", "mismatch")
        self.assertEqual(r["items"][0]["layout"], "mismatch")
        self.assertEqual(self.s.calls["generateDownloadKey.json"], 1)
        self.assertEqual(len(r["items"]), 1)
        self.assertFalse(self.s.calls["add"])
        self.cfg["seed"]["policy"]["layout_mismatch_policy"] = "auto_rename"
        self.write()
        self.cli("seed", "-y")
        self.assertEqual(self.s.calls["renameFile"], 1)
        self.assertEqual(self.s.calls["recheck"], 1)

    def test_diagnostic_location(self):
        self.cfg["clients"].append(dict(self.cfg["clients"][0], id="second"))
        self.write()
        line = max(
            i
            for i, s in enumerate(self.path.read_text().splitlines(), 1)
            if '"password"' in s
        )
        self.s.bad_login = True
        self.assertIn(
            f"第 {line} 行", self.cli("config", "check", "--client", "second", code=1)
        )

    def test_diagnostics(self):
        self.s.bad_login = True
        err = self.cli("seed", "-y", code=1)
        for part in ["[1/2]", "[2/2]", "Fails.", "test-trace"]:
            self.assertIn(part, err)
        self.s.bad_login, self.s.bad_key = False, True
        self.assertIn("need api auth", self.cli("seed", "-n", code=1))
        self.s.bad_key = False
        self.cfg["yemapt"]["expected_user_id"] = 2
        self.write()
        self.cli("seed", "-y", code=2)
        self.assertFalse(self.s.calls["delete"] or self.s.calls["add"])

    def test_deluge_rtorrent(self):
        for kind, endpoint, method in [
            ("deluge", "", "core.add_torrent_file"),
            ("rtorrent", "/RPC2", "load.raw"),
        ]:
            self.cfg["clients"][0].update(
                type=kind,
                url=self.url + endpoint,
                torrent_source={"mode": "webdav", "url": self.url},
            )
            self.write()
            self.cli("seed", "-y", "--no-cache")
            self.assertEqual(self.s.calls[method], 1)

    def test_migration(self):
        self.path.unlink()
        (self.home / "setting.json").write_text(
            json.dumps(
                {
                    "yemapt": {"auth": SECRET},
                    "qb": {"host": self.url, "password": PASSWORD},
                }
            )
        )
        (self.home / "qb_torrent.cache").write_text(
            H + ":" + json.dumps({"piecesHash": PH}) + "\n"
        )
        self.assertEqual(
            self.cli("config", "init", "--from-legacy", str(self.home))["imported"], 1
        )
        self.assertEqual(self.cli("cache")["local_pieces_cache"]["entries"], 1)

    def until(self, check, timeout=12):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if check():
                return
            time.sleep(0.1)
        self.fail("condition timed out")

    @unittest.skipUnless(os.name == "posix", "POSIX signals")
    def test_daemon(self):
        self.path.unlink()
        self.env.pop("YEMAPT_AUTH_KEY")
        cmd = [BIN, "daemon", "--no-web"]
        with subprocess.Popen(
            cmd, env=self.env, stderr=subprocess.PIPE, stdout=subprocess.PIPE
        ) as proc:
            try:
                self.until(self.path.exists)
                self.cli("daemon", "--health", code=1)
                self.cli("daemon", "--no-web", code=1)
                self.cfg["logging"] = {"file_dir": str(self.home / "new-logs")}
                self.cfg["daemon"] = {
                    "webhook": "http://notification.invalid/webhook",
                    "notify_proxy": self.url,
                    "tasks": {
                        "seed": {"interval": "1h", "jitter": 0, "run_on_start": True}
                    },
                }
                self.write()
                self.until(lambda: self.s.calls["add"] == 1)
                self.until(lambda: self.s.calls["webhook"] == 1)
                payload = next(
                    body for op, body, _ in self.s.requests if op == "webhook"
                )
                self.assertEqual(json.loads(payload)["added"], 1)
                self.assertNotIn(SECRET.encode(), payload)
                self.cli("daemon", "--health")
                checks = self.s.calls["fetchBasicInfo.json"]
                proc.send_signal(signal.SIGHUP)
                self.until(lambda: self.s.calls["fetchBasicInfo.json"] > checks)
                self.path.write_text("bad: [")
                self.until(lambda: not (self.home / "healthy").exists())
                self.write()
                self.until((self.home / "healthy").exists)
                self.assertIsNone(proc.poll())
            finally:
                proc.terminate()
                out, err = proc.communicate(timeout=10)
            self.assertEqual(proc.returncode, 0, err)
            self.assertFalse(out)
            self.assertNotIn(SECRET.encode(), err)
            self.assertFalse((self.home / "healthy").exists())

    @unittest.skipUnless(os.name == "posix", "POSIX signals")
    def test_cancel_backoff(self):
        self.cfg["yemapt"].update(max_retries=3, retry_backoff="1h")
        self.s.transient = True
        self.write()
        with subprocess.Popen(
            [BIN, "daemon", "--no-web"],
            env=self.env,
            stderr=subprocess.PIPE,
            stdout=subprocess.PIPE,
        ) as proc:
            try:
                self.until(lambda: self.s.calls["fetchBasicInfo.json"] > 0)
                proc.terminate()
                out, err = proc.communicate(timeout=4)
                self.assertEqual(proc.returncode, 0, err)
                self.assertFalse(out)
                self.assertEqual(self.s.calls["add"], 0)
            finally:
                if proc.poll() is None:
                    proc.kill()

    def test_partial(self):
        self.s.tasks += [task("b" * 40)]
        self.s.hashes["b" * 40] = b"b" * 20
        self.s.index[hashlib.sha1(b"20:" + b"b" * 20).hexdigest()] = 999
        report = self.cli("seed", "-y", code=3)
        self.assertEqual(report["summary"]["added"], 1)
        self.assertEqual(report["summary"]["failed"], 1)
        self.assertEqual(self.s.calls["add"], 1)

    def transmission_rpc(self, url):
        session = ""

        def rpc(method, **args):
            nonlocal session
            for _ in range(2):
                req = urllib.request.Request(
                    url + "/transmission/rpc",
                    json.dumps({"method": method, "arguments": args}).encode(),
                    {
                        "X-Transmission-Session-Id": session,
                        "Content-Type": "application/json",
                    },
                )
                try:
                    with urllib.request.urlopen(req, timeout=3) as f:
                        result = json.load(f)
                        self.assertEqual(result["result"], "success", result)
                        return result["arguments"]
                except urllib.error.HTTPError as e:
                    if e.code != 409:
                        raise
                    session = e.headers["X-Transmission-Session-Id"]
                    e.close()

        def ready():
            try:
                return rpc("session-get")
            except (urllib.error.URLError, ConnectionError):
                return False

        def torrents():
            return rpc(
                "torrent-get",
                fields=[
                    "name",
                    "hashString",
                    "trackers",
                    "percentDone",
                    "status",
                    "labels",
                    "downloadLimited",
                    "downloadLimit",
                    "error",
                    "files",
                ],
            )["torrents"]

        return ready, rpc, torrents

    @contextlib.contextmanager
    def transmission(self):
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        root = self.home / "tr"
        root.mkdir()
        url = f"http://127.0.0.1:{port}"
        ready, rpc, torrents = self.transmission_rpc(url)
        cmd = [
            os.environ["YMPT_TRANSMISSION"],
            "-f",
            "-g",
            str(root),
            "-p",
            str(port),
            "-w",
            str(root),
            "-T",
            "-O",
            "-M",
            "-i",
            "127.0.0.1",
            "-I",
            "::1",
            "-r",
            "127.0.0.1",
            "--paused",
        ]
        with subprocess.Popen(
            cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE
        ) as proc:
            try:
                self.until(ready)
                yield root, url, rpc, torrents
            finally:
                proc.terminate()
                proc.communicate(timeout=12)

    @unittest.skipUnless(
        os.environ.get("YMPT_TRANSMISSION"),
        "set YMPT_TRANSMISSION to transmission-daemon executable",
    )
    def test_transmission_real(self):
        with self.transmission() as (root, url, rpc, torrents):
            (root / "sample.dat").write_bytes(PAYLOAD)
            rpc(
                "torrent-add",
                metainfo=base64.b64encode(SOURCE).decode(),
                paused=True,
            )
            rpc("torrent-verify", ids=[H])
            self.until(
                lambda: (
                    torrents()[0]["percentDone"] == 1 and torrents()[0]["status"] == 0
                )
            )
            self.cfg["clients"] = [{"type": "transmission", "id": "tr", "url": url}]
            self.write()
            self.assertEqual(self.cli("config", "check")["clients"][0]["sampled"], 1)
            self.assertEqual(self.cli("seed", "-y")["summary"]["added"], 1)
            rows = {t["hashString"]: t for t in torrents()}
            self.assertEqual(set(rows), {TARGET, H})
            self.assertIn("yemapt", rows[TARGET]["labels"])
            self.assertTrue(rows[TARGET]["downloadLimited"])
            self.until(lambda: all(t["status"] == 0 for t in torrents()))
            self.assertEqual((root / "sample.dat").read_bytes(), PAYLOAD)

            def tr_target():
                return next(t for t in torrents() if t["hashString"] == TARGET)

            for mode in ["update_tracker", "replace"]:
                self.until(
                    lambda: (
                        tr_target()["status"] == 0 and tr_target()["percentDone"] == 1
                    )
                )
                self.cfg["seed"]["policy"]["takeover_mode"] = mode
                self.write()
                rpc(
                    "torrent-set",
                    ids=[TARGET],
                    trackerReplace=[tr_target()["trackers"][0]["id"], announce(77)],
                )
                self.until(
                    lambda: tr_target()["trackers"][0]["announce"] == announce(77)
                )
                self.assertEqual(self.cli("seed", "-y")["summary"]["taken_over"], 1)
                self.until(
                    lambda: tr_target()["trackers"][0]["announce"] == announce(42)
                )
                self.assertEqual((root / "sample.dat").read_bytes(), PAYLOAD)

            rpc(
                "torrent-set",
                ids=[TARGET],
                trackerReplace=[tr_target()["trackers"][0]["id"], announce(77)],
            )
            new = self.replace_foreign()
            rows = {t["hashString"]: t for t in torrents()}
            self.assertEqual(set(rows), {new, H})
            self.assertIn(rows[new]["status"], (5, 6))
            self.assertEqual(rows[new]["percentDone"], 1)
            self.assertEqual((root / "sample.dat").read_bytes(), PAYLOAD)

    @contextlib.contextmanager
    def rtorrent(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
            sock = tmp + "/rt.sock"

            def rpc(method, *args):
                data = xmlrpc.client.dumps(args, method).encode()
                head = (
                    b"CONTENT_LENGTH\0%d\0SCGI\x001\0REQUEST_METHOD\0POST\0REQUEST_URI\0/RPC2\0"
                    % len(data)
                )
                with socket.socket(socket.AF_UNIX) as s:
                    s.settimeout(4)
                    s.connect(sock)
                    s.sendall(b"%d:" % len(head) + head + b"," + data)
                    with s.makefile("rb") as f:
                        res = f.read()
                    return xmlrpc.client.loads(res.split(b"\r\n\r\n")[1])[0][0]

            cmd = [
                os.environ["YMPT_RTORRENT"],
                "-n",
                "-b",
                "127.0.0.1",
                "-d",
                tmp,
                "-s",
                tmp,
                "-o",
                "system.daemon.set=true",
                "-o",
                "network.scgi.open_local=" + sock,
            ]
            with subprocess.Popen(
                cmd, cwd=tmp, stderr=subprocess.PIPE, stdout=subprocess.DEVNULL
            ) as proc:
                try:
                    self.until(lambda: os.path.exists(sock))
                    yield tmp, sock, rpc
                finally:
                    proc.terminate()
                    proc.communicate(timeout=12)

    @unittest.skipUnless(
        os.environ.get("YMPT_RTORRENT"), "set YMPT_RTORRENT to rtorrent executable"
    )
    def test_rtorrent_real(self):
        with self.rtorrent() as (tmp, sock, rpc):
            Path(tmp, "sample.dat").write_bytes(PAYLOAD)
            Path(tmp, "test.torrent").write_bytes(SOURCE)
            rpc("load.normal", "", tmp + "/test.torrent")
            self.until(lambda: bool(rpc("d.multicall2", "", "main", "d.hash=")))
            rpc("d.check_hash", H.upper())
            self.until(lambda: rpc("d.complete", H.upper()) == 1)
            self.cfg["clients"] = [
                {
                    "id": "rt",
                    "type": "rtorrent",
                    "url": "unix://" + sock,
                    "torrent_source": {"mode": "local", "root": tmp},
                }
            ]
            self.write()
            self.assertEqual(self.cli("config", "check")["clients"][0]["sampled"], 1)
            self.assertEqual(self.cli("seed", "-y")["summary"]["added"], 1)
            self.until(lambda: len(rpc("d.multicall2", "", "main", "d.hash=")) == 2)
            self.until(lambda: rpc("d.complete", TARGET.upper()) == 1)
            self.assertEqual(
                self.cli("seed", "check")["summary"]["counts"], {"seeding": 1}
            )
            self.assertEqual(rpc("d.custom1", TARGET.upper()), "yemapt")
            self.assertEqual(
                rpc("d.custom", TARGET.upper(), "tags"), "yemapt,cross-seed"
            )
            self.assertEqual(Path(tmp, "sample.dat").read_bytes(), PAYLOAD)
            rpc("d.erase", TARGET.upper())
            self.until(lambda: len(rpc("d.multicall2", "", "main", "d.hash=")) == 1)
            _, foreign = torrent("ympt", uid=77)
            Path(tmp, "foreign.torrent").write_bytes(foreign)
            rpc("load.normal", "", tmp + "/foreign.torrent")
            self.until(lambda: len(rpc("d.multicall2", "", "main", "d.hash=")) == 2)
            rpc("d.check_hash", TARGET.upper())
            self.until(lambda: rpc("d.complete", TARGET.upper()) == 1)
            self.cfg["seed"]["policy"]["takeover_mode"] = "update_tracker"
            self.write()
            self.assertEqual(self.cli("seed", "-y")["summary"]["taken_over"], 1)
            trackers = rpc("t.multicall", TARGET.upper(), "", "t.url=", "t.is_enabled=")
            self.assertIn([announce(42), 1], trackers)
            self.assertIn([announce(77), 0], trackers)
            self.assertEqual(Path(tmp, "sample.dat").read_bytes(), PAYLOAD)

            rpc("d.erase", TARGET.upper())
            self.until(lambda: len(rpc("d.multicall2", "", "main", "d.hash=")) == 1)
            old, legacy = torrent("legacy", tracker=announce(77))
            Path(tmp, "legacy.torrent").write_bytes(legacy)
            rpc("load.normal", "", tmp + "/legacy.torrent")
            self.until(lambda: len(rpc("d.multicall2", "", "main", "d.hash=")) == 2)
            rpc("d.check_hash", old.upper())
            self.until(lambda: rpc("d.complete", old.upper()) == 1)
            new = self.replace_foreign()
            self.assertEqual(rpc("d.state", new.upper()), 1)
            self.assertEqual(rpc("d.complete", new.upper()), 1)
            self.assertNotIn([old.upper()], rpc("d.multicall2", "", "main", "d.hash="))
            self.assertEqual(Path(tmp, "sample.dat").read_bytes(), PAYLOAD)

    def deluge_rpc(self, url):
        from http.cookiejar import CookieJar

        client = urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(CookieJar())
        )

        def rpc(method, *args):
            req = urllib.request.Request(
                url + "/json",
                json.dumps({"method": method, "params": list(args), "id": 1}).encode(),
                {"Content-Type": "application/json"},
            )
            with client.open(req, timeout=5) as f:
                reply = json.load(f)
            self.assertIsNone(reply["error"], reply)
            return reply["result"]

        def ready():
            try:
                return rpc("auth.login", "deluge")
            except (urllib.error.URLError, ConnectionError):
                return False

        return ready, rpc

    @contextlib.contextmanager
    def deluge(self):
        folder = Path(os.environ["YMPT_DELUGE"])

        def port():
            with socket.socket() as s:
                s.bind(("127.0.0.1", 0))
                return str(s.getsockname()[1])

        core, web = port(), port()
        root = self.home / "deluge"
        root.mkdir()
        (root / "core.conf").write_text(
            json.dumps({"file": 1, "format": 1})
            + "\n"
            + json.dumps(
                {
                    "dht": False,
                    "upnp": False,
                    "natpmp": False,
                    "lsd": False,
                    "enabled_plugins": ["Label"],
                    "new_release_check": False,
                }
            )
        )
        url = f"http://127.0.0.1:{web}"
        ready, rpc = self.deluge_rpc(url)
        common = ["-d", "-c", str(root), "-i", "127.0.0.1", "-p"]
        with contextlib.ExitStack() as stack:

            def start(args):
                p = subprocess.Popen(
                    args, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
                )
                stack.callback(p.wait, 10)
                stack.callback(p.terminate)

            start([folder / "deluged", "-u", "127.0.0.1", *common, core])
            self.until((root / "auth").exists)
            start([folder / "deluge-web", *common, web])
            self.until(ready)
            ok, host = rpc("web.add_host", "127.0.0.1", int(core))
            self.assertTrue(ok, host)
            rpc("web.connect", host)
            self.until(lambda: rpc("web.connected"))
            rpc("core.enable_plugin", "Label")
            self.until(lambda: "Label" in rpc("core.get_enabled_plugins"))
            yield root, url, rpc

    @unittest.skipUnless(
        os.environ.get("YMPT_DELUGE"),
        "set YMPT_DELUGE to directory with deluged and deluge-web",
    )
    def test_deluge_real(self):
        with self.deluge() as (root, url, rpc):
            (root / "sample.dat").write_bytes(PAYLOAD)
            h = rpc(
                "core.add_torrent_file",
                "source.torrent",
                base64.b64encode(SOURCE).decode(),
                {"download_location": str(root), "add_paused": False},
            )
            self.assertEqual(h, H)
            self.until(
                lambda: (
                    rpc("core.get_torrent_status", H, ["progress"])["progress"] == 100
                )
            )
            rpc("core.pause_torrent", [H])
            self.cfg["clients"] = [
                {
                    "id": "deluge",
                    "type": "deluge",
                    "url": url,
                    "password": "deluge",
                    "torrent_source": {"mode": "local", "root": str(root / "state")},
                }
            ]
            self.write()
            self.assertEqual(self.cli("config", "check")["clients"][0]["sampled"], 1)
            self.assertEqual(self.cli("seed", "-y")["summary"]["added"], 1)
            status = rpc("core.get_torrents_status", {}, ["state", "label"])
            self.assertEqual(set(status), {H, TARGET})
            self.assertEqual(status[TARGET]["state"], "Paused")
            self.assertEqual(status[TARGET]["label"], "yemapt")

            def dl_target():
                return rpc(
                    "core.get_torrent_status",
                    TARGET,
                    [
                        "progress",
                        "trackers",
                        "state",
                        "total_done",
                        "total_size",
                        "is_finished",
                    ],
                )

            for mode in ["update_tracker", "replace"]:
                self.until(
                    lambda: (
                        dl_target()["progress"] == 100
                        and dl_target()["state"] == "Paused"
                        and dl_target()["is_finished"]
                        and dl_target()["total_done"] == len(PAYLOAD)
                    )
                )
                self.cfg["seed"]["policy"]["takeover_mode"] = mode
                self.write()
                rpc(
                    "core.set_torrent_trackers",
                    TARGET,
                    [{"url": announce(77), "tier": 0}],
                )
                self.until(lambda: dl_target()["trackers"][0]["url"] == announce(77))
                report = self.cli("seed", "-y")
                self.assertEqual(
                    report["summary"]["taken_over"], 1, (mode, report, dl_target())
                )
                self.until(lambda: dl_target()["trackers"][0]["url"] == announce(42))
            rpc("core.set_torrent_trackers", TARGET, [{"url": announce(77), "tier": 0}])
            new = self.replace_foreign()
            tasks = rpc("core.get_torrents_status", {}, ["progress", "state"])
            self.assertEqual(set(tasks), {H, new})
            self.assertIn(tasks[new]["state"], ("Seeding", "Queued"))
            self.assertEqual(tasks[new]["progress"], 100)
            self.assertEqual((root / "sample.dat").read_bytes(), PAYLOAD)

    @unittest.skipUnless(
        os.environ.get("YMPT_QB"), "set YMPT_QB to a qBittorrent executable"
    )
    def test_qb_real(self):
        import qb_fixture

        with qb_fixture.start(self.home) as (url, pw, rpc):
            self.cfg["clients"][0].update(username="localtest", password=pw, url=url)
            self.write()
            (self.home / "sample.dat").write_bytes(PAYLOAD)
            body = (
                b'--data\r\nContent-Disposition: form-data; name="savepath"\r\n\r\n'
                + str(self.home).encode()
                + b"\r\n"
                b'--data\r\nContent-Disposition: form-data; name="stopped"\r\n\r\ntrue\r\n'
                b'--data\r\nContent-Disposition: form-data; name="torrents"; filename="a.torrent"\r\nContent-Type: application/x-bittorrent\r\n\r\n'
                + SOURCE
                + b"\r\n--data--\r\n"
            )
            if rpc("app/version").startswith(b"v4."):
                body = body.replace(b'name="stopped"', b'name="paused"')
            rpc("torrents/add", body, "multipart/form-data; boundary=data")

            def torrents():
                return {v["hash"]: v for v in json.loads(rpc("torrents/info"))}

            self.until(lambda: H in torrents())
            rpc("torrents/recheck", {"hashes": H})
            self.until(lambda: torrents()[H]["progress"] == 1)
            self.assertEqual(self.cli("config", "check")["clients"][0]["sampled"], 1)
            self.assertEqual(self.cli("seed", "-y")["summary"]["added"], 1)
            self.until(lambda: TARGET in torrents())
            data = torrents()
            self.assertEqual(set(data), {H, TARGET})
            self.assertEqual(data[TARGET]["category"], "yemapt")
            self.assertIn("cross-seed", data[TARGET]["tags"])
            self.assertFalse(data[TARGET]["auto_tmm"])
            self.assertEqual(data[TARGET]["dl_limit"], 204800)
            self.assertEqual((self.home / "sample.dat").read_bytes(), PAYLOAD)
            self.until(lambda: torrents()[TARGET]["state"] in ["stoppedUP", "pausedUP"])
            self.assertEqual(
                self.cli("seed", "-y")["summary"]["counts"], {"seeding": 1}
            )

            # Mutate only our synthetic, stopped fixture in the disposable profile.
            def tracker():
                urls = json.loads(rpc("torrents/trackers?hash=" + TARGET))
                return next(t["url"] for t in urls if "tracker.yemapt.org" in t["url"])

            for mode in ["update_tracker", "replace"]:
                self.cfg["seed"]["policy"].update(
                    takeover_mode=mode, ignore_foreign_users=["1088"]
                )
                self.write()
                try:
                    rpc(
                        "torrents/editTracker",
                        {
                            "hash": TARGET,
                            "url": tracker(),
                            "origUrl": tracker(),
                            "newUrl": announce(1088),
                        },
                    )
                except urllib.error.HTTPError as e:
                    with e:
                        self.fail(e.read())
                self.until(lambda: tracker() == announce(1088))
                self.assertEqual(
                    self.cli("seed", "-y", "--no-cache")["summary"]["counts"],
                    {"protected": 1},
                )
                self.cfg["seed"]["policy"]["ignore_foreign_users"] = []
                self.write()
                self.assertEqual(
                    self.cli("seed", "-y", "--no-cache", "--mode", "takeover")[
                        "summary"
                    ]["taken_over"],
                    1,
                )
                self.until(lambda: tracker() == announce(42))
                self.until(
                    lambda: torrents()[TARGET]["state"] in ["stoppedUP", "pausedUP"]
                )
                self.assertEqual(set(torrents()), {H, TARGET})
                self.assertEqual((self.home / "sample.dat").read_bytes(), PAYLOAD)

            rpc(
                "torrents/editTracker",
                {
                    "hash": TARGET,
                    "url": tracker(),
                    "origUrl": tracker(),
                    "newUrl": announce(77),
                },
            )
            self.until(lambda: tracker() == announce(77))
            new = self.replace_foreign()
            self.until(lambda: TARGET not in torrents())
            self.assertEqual(torrents()[new]["progress"], 1)
            self.assertIn(
                torrents()[new]["state"],
                ["uploading", "stalledUP", "queuedUP", "forcedUP"],
            )
            rpc("torrents/delete", {"hashes": new, "deleteFiles": "false"})
            self.until(lambda: new not in torrents())
            self.cfg["seed"]["policy"]["add_paused"] = True
            self.write()
            renamed, self.s.data = torrent("ympt", name="other.dat")
            self.assertEqual(self.cli("seed", "-y", "--refresh")["summary"]["added"], 1)
            self.until(lambda: torrents()[renamed]["progress"] == 1)
            self.assertEqual(
                json.loads(rpc("torrents/files?hash=" + renamed))[0]["name"],
                "sample.dat",
            )
            self.assertEqual((self.home / "sample.dat").read_bytes(), PAYLOAD)

            rpc("torrents/delete", {"hashes": renamed, "deleteFiles": "false"})
            self.until(lambda: renamed not in torrents())

            def bundle(folder, filename, url):
                info = {
                    "name": folder,
                    "files": [
                        {"length": 512, "path": [filename]},
                        {"length": 512, "path": ["b.dat"]},
                    ],
                    "pieces": SHA,
                    "piece length": 16384,
                    "private": 1,
                }
                return hashlib.sha1(encode(info)).hexdigest(), encode(
                    {"info": info, "announce": url}
                )

            folder = self.home / "source"
            folder.mkdir()
            (folder / "a.dat").write_bytes(PAYLOAD[:512])
            (folder / "b.dat").write_bytes(PAYLOAD[512:])
            source_id, source_bytes = bundle(
                "source", "a.dat", "http://127.0.0.1:1/announce"
            )
            target_id, self.s.data = bundle("updated", "changed.dat", announce(42))
            rpc(
                "torrents/add",
                body.replace(SOURCE, source_bytes),
                "multipart/form-data; boundary=data",
            )
            self.until(lambda: source_id in torrents())
            rpc("torrents/recheck", {"hashes": source_id})
            self.until(lambda: torrents()[source_id]["progress"] == 1)
            self.assertEqual(
                self.cli("seed", "-y", "--info-hash", source_id, "--refresh")[
                    "summary"
                ]["added"],
                1,
            )
            self.until(lambda: torrents()[target_id]["progress"] == 1)
            self.assertEqual(
                [
                    f["name"]
                    for f in json.loads(rpc("torrents/files?hash=" + target_id))
                ],
                ["source/a.dat", "source/b.dat"],
            )
            self.assertEqual(
                (folder / "a.dat").read_bytes() + (folder / "b.dat").read_bytes(),
                PAYLOAD,
            )


if __name__ == "__main__":
    unittest.main()

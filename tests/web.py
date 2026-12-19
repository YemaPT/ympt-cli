"""Management API tests using the disposable local CLI fixtures."""

import json
import secrets
import subprocess
import time
import unittest
import urllib.error
import urllib.request

import integration as it


class Web(unittest.TestCase):
    setUp = it.TestCLI.setUp
    write = it.TestCLI.write
    repair_setup = it.TestCLI.repair_setup

    def launch(self, daemon=False):
        self.token = secrets.token_hex(32)
        args = ["daemon", "--web"] if daemon else ["web"]
        self.proc = p = subprocess.Popen(
            [it.BIN, *args, "--listen", "127.0.0.1:0"],
            stderr=subprocess.PIPE,
            stdout=subprocess.DEVNULL,
            encoding="utf-8",
            env=dict(self.env, YMPT_WEB_TOKEN=self.token),
        )

        def stop():
            p.terminate()
            try:
                p.wait(6)
            finally:
                if p.poll() is None:
                    p.kill()
                    p.wait()
                p.stderr.close()

        self.addCleanup(stop)
        line = p.stderr.readline()
        self.assertIn("YMPT Web http://127.0.0.1:", line)
        self.base = line.split()[-1]

    def request(self, endpoint, data=None, method=None, status=200, **headers):
        h = {
            "Authorization": "Bearer " + self.token,
            "Content-Type": "application/json",
        }
        h.update(headers)
        req = urllib.request.Request(
            self.base + "/api/v1/" + endpoint,
            json.dumps(data).encode() if data is not None else None,
            h,
            method=method,
        )
        try:
            response = urllib.request.urlopen(req, timeout=10)
        except urllib.error.HTTPError as e:
            response = e
        with response:
            text = response.read().decode()
            for secret in (
                self.token,
                it.PASSWORD,
                it.SECRET,
                "secret+token",
                "passkey=private",
            ):
                self.assertNotIn(secret, text)
            self.assertEqual(response.status, status, text)
            return json.loads(text)

    def submit(self, kind, **kw):
        job = self.request("jobs", dict(kind=kind, **kw))
        for _ in range(150):
            current = self.request("jobs")["job"]
            self.assertEqual(current["id"], job["id"])
            if current["state"] != "running":
                return current
            time.sleep(0.05)
        self.fail("job timeout")

    def test_auth_config(self):
        self.launch()
        with urllib.request.urlopen(self.base, timeout=4) as r:
            self.assertIn(b"YMPT", r.read())
        self.request("config", status=401, Authorization="invalid")
        self.request("config", status=403, Origin="http://invalid.local")
        self.request("config", status=403, Host="invalid.local")
        cfg = self.request("config")
        self.assertTrue(cfg["raw"]["clients"][0]["password"]["$keep"])
        self.assertEqual(self.request("account", cfg)["user_id"], 42)
        self.assertEqual(self.request("config/check", cfg)["clients"][0]["tasks"], 1)
        cfg["raw"]["seed"]["policy"]["category"] = "web"
        cfg["confirm"] = True
        self.request("config/validate", cfg)
        before = self.path.read_bytes()
        updated = self.request("config", cfg, "PATCH")
        self.assertIn(it.PASSWORD, self.path.read_text())
        self.request("config", cfg, "PATCH", status=409)
        self.request("config/restore", dict(revision=updated["revision"], confirm=True))
        self.assertEqual(self.path.read_bytes(), before)

    def test_preview(self):
        self.launch()
        self.assertEqual(self.submit("check")["state"], "done")
        job = self.submit("preview")
        self.assertTrue(job["result"]["items"][0]["actionable"])
        self.assertFalse(self.s.calls["add"])
        args = dict(
            preview=job["id"], indices=[0], operation="cross-seed", confirm=True
        )
        self.request(
            "jobs", dict(args, kind="execute", operation="takeover"), status=400
        )
        result = self.submit("execute", **args)
        self.assertEqual(
            result.get("result", {}).get("summary", {}).get("added"), 1, result
        )
        self.request("jobs", dict(args, kind="execute"), status=400)
        self.assertEqual(self.request("history")["history"][0]["trigger"], "web")
        self.request("cache/clear", {"scope": "expired", "confirm": True})
        self.request("logs")

    def test_repair(self):
        self.repair_setup()
        self.launch()
        job = self.submit("repair")
        args = dict(preview=job["id"], indices=[0], operation="repair", confirm=True)
        result = self.submit("execute", **args)
        self.assertEqual(result["result"]["items"][0]["result"], "recheck_requested")
        self.assertEqual(self.s.calls["delete"], 1)

    def test_stale(self):
        self.launch()
        job = self.submit("preview")
        args = dict(
            preview=job["id"], indices=[0], operation="cross-seed", confirm=True
        )
        self.s.index = {}
        self.assertEqual(self.submit("execute", **args)["state"], "failed")
        self.assertFalse(self.s.calls["add"])

    def test_takeover(self):
        self.s.tasks = [it.task(it.TARGET)]
        self.s.trackers[it.TARGET] = it.announce(9999)
        self.launch()
        job = self.submit("preview")
        self.assertEqual(job["result"]["items"][0]["status"], "takeover")
        result = self.submit(
            "execute",
            preview=job["id"],
            indices=[0],
            operation="takeover",
            confirm=True,
        )
        self.assertEqual(result["result"]["summary"]["taken_over"], 1, result)
        self.assertEqual(self.s.calls["editTracker"], 1)

    def test_credential_and_revision_boundaries(self):
        self.launch()
        cfg = self.request("config")
        cfg["raw"]["clients"][0]["url"] = self.url + "/other"
        self.request("config/check", cfg, status=400)
        self.assertFalse(self.s.requests)
        cfg = self.request("config")
        cfg["raw"]["yemapt"]["host"] = self.url + "/other"
        self.request("account", cfg, status=400)
        self.assertFalse(self.s.requests)
        cfg = self.request("config")
        cfg["raw"]["yemapt"]["auth_key_file"] = "/tmp/not-a-real-key"
        self.request("config/validate", cfg, status=400)
        cfg = self.request("config")
        cfg["raw"]["clients"][0]["name"] = "${PATH}"
        self.request("config/validate", cfg, status=400)
        job = self.submit("preview")
        self.path.write_text(self.path.read_text() + "\n")
        self.request(
            "jobs",
            dict(
                kind="execute",
                confirm=True,
                indices=[0],
                operation="cross-seed",
                preview=job["id"],
            ),
            status=400,
        )
        self.assertFalse(self.s.calls["add"])

    def test_broken_restore(self):
        self.launch()
        cfg = self.request("config")
        cfg["raw"]["seed"]["policy"]["category"] = "changed"
        self.request("config", dict(cfg, confirm=True), "PATCH")
        self.path.write_text("clients: [")
        broken = self.request("config")
        self.assertTrue(broken["broken"])
        self.request("config/restore", dict(revision=broken["revision"], confirm=True))
        self.assertEqual(json.loads(self.path.read_text()), self.cfg)

    def test_notification_and_logs(self):
        self.launch()
        cfg = self.request("config")
        for fmt in [
            "json",
            "telegram",
            "bark",
            "wechat",
            "feishu",
            "dingtalk",
            "discord",
        ]:
            cfg["raw"]["daemon"] = dict(
                webhook=self.url + "/notice", notify_format=fmt, chat_id="demo"
            )
            self.request("notify", cfg)
        self.assertEqual(self.s.calls["notice"], 7)
        cfg["raw"]["daemon"]["webhook"] = self.url + "/test-path-marker"
        self.request("notify", cfg, status=400)
        folder = self.home / "logs"
        folder.mkdir(exist_ok=True)
        (folder / "ympt.2026-01-01.log").write_text(
            "[warn] " + it.SECRET + "\n[info] local " + it.H + " added\n"
        )
        lines = self.request("logs")["lines"]
        self.assertTrue(any(line["client"] == "local" for line in lines))

    def test_daemon_now(self):
        self.cfg["daemon"] = {
            "tasks": {"seed": {"enabled": True, "run_on_start": False}}
        }
        self.write()
        self.launch(daemon=True)
        for _ in range(80):
            status = self.request("status")
            if status["next"]:
                break
            time.sleep(0.05)
        self.assertGreater(status["next"], 0)
        self.assertFalse(self.s.calls["add"])
        self.request("daemon/run", dict(revision=status["revision"], confirm=True))
        for _ in range(80):
            if self.s.calls["add"]:
                break
            time.sleep(0.05)
        self.assertEqual(self.s.calls["add"], 1)

    def test_generated_token(self):
        p = subprocess.run(
            [it.BIN, "web", "--listen", "0.0.0.0:0"],
            env=self.env,
            timeout=5,
            capture_output=True,
        )
        self.assertNotEqual(p.returncode, 0)
        self.assertIn(b"YMPT_WEB_TOKEN", p.stderr)
        with subprocess.Popen(
            [it.BIN, "web", "--listen", "127.0.0.1:0"],
            env=self.env,
            stderr=subprocess.PIPE,
            encoding="utf-8",
        ) as process:
            try:
                line = process.stderr.readline()
                self.token = (self.home / "web.token").read_text()
                self.assertNotIn(self.token, line)
                self.base = process.stderr.readline().split()[-1]
                self.request("status")
            finally:
                process.terminate()
                process.wait(6)

    def test_setup(self):
        self.path.unlink()
        self.launch(daemon=True)
        cfg = self.request("config")
        self.assertFalse(cfg["raw"]["daemon"]["tasks"]["seed"]["enabled"])
        cfg["raw"].update(self.cfg)
        cfg["confirm"] = True
        self.request("config", cfg, "PATCH")
        for _ in range(70):
            if self.request("status")["daemon"] == "active":
                break
            time.sleep(0.1)
        else:
            self.fail("reload timed out")
        self.assertFalse(self.s.calls["add"])


if __name__ == "__main__":
    unittest.main()

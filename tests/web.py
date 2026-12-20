"""Management API tests using the disposable local CLI fixtures."""

import json
import os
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

    def launch(self, daemon=False, username="admin", password="adminadmin"):
        self.token = ""
        args = ["daemon"] if daemon else ["web"]
        self.proc = p = subprocess.Popen(
            [it.BIN, *args, "--listen", "127.0.0.1:0"],
            stderr=subprocess.PIPE,
            stdout=subprocess.DEVNULL,
            encoding="utf-8",
            env=self.env,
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
        if "默认管理密码" in line:
            line = p.stderr.readline()
        self.assertIn("YMPT Web http://127.0.0.1:", line)
        self.base = line.split()[-1]
        session = self.request("login", dict(username=username, password=password))
        self.assertEqual(session["defaultPassword"], password == "adminadmin")
        self.token = session["token"]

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
                if secret:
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
        self.request("config", Host="any-domain.local")
        self.request("system", {"serverDomains": []}, "PATCH")
        self.request("config", status=403, Host="invalid.local")
        cfg = self.request("config")
        self.assertTrue(cfg["raw"]["clients"][0]["password"]["$keep"])
        acct = self.request("account", cfg)
        self.assertEqual(acct["user_id"], 42)
        self.assertEqual(acct["username"], "yema-demo")
        site_calls = self.s.calls["fetchBasicInfo.json"]
        only_cfg = json.loads(json.dumps(cfg))
        only_cfg["raw"]["yemapt"]["auth_key"] = ""
        only_cfg["clientsOnly"] = True
        self.assertEqual(self.request("config/check", only_cfg)["clients"][0]["tasks"], 1)
        self.assertEqual(self.s.calls["fetchBasicInfo.json"], site_calls)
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
        self.assertEqual(status["origin"], self.base)
        self.assertTrue(any(o["url"] == self.base for o in status["origins"]), status)
        self.assertEqual(status["nextSeed"], status["next"])
        self.assertEqual(status["nextRepair"], 0)
        self.request(
            "daemon/run",
            dict(task="repair", revision=status["revision"], confirm=True),
            status=400,
        )
        self.assertFalse(self.s.calls["add"])
        self.request("daemon/run", dict(revision=status["revision"], confirm=True))
        for _ in range(80):
            if self.s.calls["add"]:
                break
            time.sleep(0.05)
        self.assertEqual(self.s.calls["add"], 1)

    def test_daemon_repair_task(self):
        self.repair_setup()
        self.cfg["daemon"] = {
            "tasks": {
                "seed": {"enabled": False, "run_on_start": False},
                "repair": {"enabled": True, "interval": "6h", "run_on_start": False},
            }
        }
        self.write()
        self.launch(daemon=True)
        for _ in range(80):
            status = self.request("status")
            if status["nextRepair"]:
                break
            time.sleep(0.05)
        self.assertEqual(status["nextSeed"], 0)
        self.assertGreater(status["nextRepair"], 0)
        self.assertEqual(status["next"], status["nextRepair"])
        self.request(
            "daemon/run",
            dict(task="seed", revision=status["revision"], confirm=True),
            status=400,
        )
        self.assertFalse(self.s.calls["recheck"])
        self.request(
            "daemon/run",
            dict(task="repair", revision=status["revision"], confirm=True),
        )
        for _ in range(80):
            if self.s.calls["recheck"]:
                break
            time.sleep(0.05)
        self.assertEqual(self.s.calls["recheck"], 1)
        history = self.request("history")["history"]
        self.assertTrue(any(row["trigger"] == "daemon-repair" for row in history), history)

    def test_web_webhook_callback(self):
        self.cfg["daemon"] = {
            "callback_enabled": False,
            "tasks": {"seed": {"enabled": False, "run_on_start": False}},
        }
        self.write()
        self.launch(daemon=True)
        for _ in range(80):
            if self.request("status")["daemon"] == "active":
                break
            time.sleep(0.05)

        def call_hook(path, data=None, headers=None, method="POST"):
            req = urllib.request.Request(
                f"{self.base}{path}",
                data=data,
                headers=headers or {},
                method=method,
            )
            try:
                with urllib.request.urlopen(req, timeout=4) as res:
                    return res.status, json.loads(res.read())
            except urllib.error.HTTPError as err:
                body = json.loads(err.read())
                err.close()
                return err.code, body

        # Disabled by default -> 404.
        code, _ = call_hook(f"/api/webhook?info_hash={it.H}")
        self.assertEqual(code, 404)

        # Enable callback via config PATCH -> hot-reloads immediately, no token needed.
        cfg = self.request("config")
        cfg["raw"]["daemon"]["callback_enabled"] = True
        cfg["confirm"] = True
        self.request("config", cfg, "PATCH")
        for _ in range(80):
            if self.request("status")["daemon"] == "active":
                code, _ = call_hook("/api/webhook?info_hash=bad")
                if code == 400:
                    break
            time.sleep(0.05)
        self.assertEqual(code, 400)

        code, body = call_hook(f"/api/webhook?info_hash={it.H}")
        self.assertEqual(code, 202, body)
        self.assertEqual(body["info_hash"], it.H)
        for _ in range(80):
            if self.s.calls["add"]:
                break
            time.sleep(0.05)
        self.assertEqual(self.s.calls["add"], 1)

        # JSON body works too.
        before_runs = len(self.request("history")["history"])
        code, _ = call_hook(
            "/api/webhook",
            data=json.dumps({"info_hash": it.H}).encode(),
            headers={"Content-Type": "application/json"},
        )
        self.assertEqual(code, 202)
        for _ in range(80):
            if len(self.request("history")["history"]) > before_runs:
                break
            time.sleep(0.05)

        # Optional token restricts access when configured.
        tok = secrets.token_hex(16)
        cfg = self.request("config")
        cfg["raw"]["daemon"]["token"] = tok
        cfg["confirm"] = True
        self.request("config", cfg, "PATCH")
        for _ in range(80):
            if self.request("status")["daemon"] == "active":
                code, _ = call_hook(f"/api/webhook?info_hash={it.H}")
                if code == 401:
                    break
            time.sleep(0.05)
        self.assertEqual(code, 401)
        code, _ = call_hook(f"/api/webhook?info_hash={it.H}&token={tok}")
        self.assertEqual(code, 202)
        code, _ = call_hook(
            f"/api/webhook?info_hash={it.H}",
            headers={"Authorization": "Bearer " + tok},
        )
        self.assertEqual(code, 202)

    def test_credentials(self):
        self.launch()
        lan = "192.168.1.10:28732"
        self.request("status", Host=lan, Origin="http://" + lan)
        self.request("status", Host=lan, Origin="http://localhost", status=403)
        initial = dict(username="admin", password="adminadmin")
        self.request("login", dict(initial, password="wrong"), status=401)
        second = self.request("login", initial)["token"]
        new = secrets.token_hex(16)
        change = dict(username="manager", password="adminadmin", newPassword=new)
        self.request("credentials", dict(change, password="wrong"), status=400)
        self.request("credentials", dict(change, newPassword="short"), status=400)
        self.request("credentials", change)
        for key in [second, self.token]:
            self.request("config", Authorization="Bearer " + key, status=401)
        self.request("login", initial, status=401)
        record = self.home / "system.yaml"
        self.assertNotIn(new, record.read_text())
        if os.name == "posix":
            self.assertEqual(record.stat().st_mode & 0o077, 0)
        self.proc.terminate()
        self.proc.wait(6)
        self.launch(username="manager", password=new)
        self.request("credentials", dict(username="renamed", password=new))
        self.token = self.request("login", dict(username="renamed", password=new))["token"]
        self.request("logout", {})
        self.request("status", status=401)

    def test_legacy_login(self):
        token = secrets.token_hex(32)
        self.env["YMPT_WEB_TOKEN"] = token
        self.launch(password=token)
        self.request("login", dict(username="admin", password="adminadmin"), status=401)
        self.request("status", Authorization="Bearer " + token, status=401)

    def test_login_limits(self):
        self.launch()
        for _ in range(8):
            self.request("login", dict(username="admin", password="wrong"), status=401)
        self.request("login", dict(username="admin", password="wrong"), status=429)
        self.request("status")

    def test_invalid_credentials_file(self):
        (self.home / "system.yaml").write_text("web: [")
        p = subprocess.run([it.BIN, "web", "--listen", "127.0.0.1:0"],
                           env=self.env, timeout=5, capture_output=True)
        self.assertNotEqual(p.returncode, 0)
        self.assertIn("系统配置文件 system.yaml 损坏", p.stderr.decode())

    def test_cookie_session_and_system_config(self):
        self.launch()
        sys_file = self.home / "system.yaml"
        text = sys_file.read_text()
        self.assertIn("session_secret:", text)
        self.assertIn("session_ttl_days: 7", text)
        if os.name == "posix":
            self.assertEqual(sys_file.stat().st_mode & 0o077, 0)

        # Unauthenticated session check returns 200 {authenticated: false}.
        req = urllib.request.Request(self.base + "/api/v1/session")
        with urllib.request.urlopen(req, timeout=5) as r:
            self.assertEqual(r.status, 200)
            self.assertFalse(json.loads(r.read().decode())["authenticated"])

        # Login issues an HttpOnly SameSite=Strict cookie valid for 7 days.
        req = urllib.request.Request(
            self.base + "/api/v1/login",
            json.dumps({"username": "admin", "password": "adminadmin"}).encode(),
            {"Content-Type": "application/json"},
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=5) as r:
            set_cookie = r.headers.get("Set-Cookie", "")
            self.assertIn("ympt_session=", set_cookie)
            self.assertIn("HttpOnly", set_cookie)
            self.assertIn("SameSite=Strict", set_cookie)
            self.assertIn("Max-Age=604800", set_cookie)
            self.assertNotIn("Secure", set_cookie)
            cookie = set_cookie.split(";", 1)[0]

        # Cookie alone authenticates session and API requests without Bearer token.
        for ep in ("session", "status"):
            req = urllib.request.Request(
                self.base + "/api/v1/" + ep, headers={"Cookie": cookie}
            )
            with urllib.request.urlopen(req, timeout=5) as r:
                body = json.loads(r.read().decode())
                if ep == "session":
                    self.assertTrue(body["authenticated"])
                    self.assertEqual(body["username"], "admin")

        # Restarting the server preserves the cookie because session_secret persists in system.yaml.
        # Also verify web.listen in system.yaml works when --listen is omitted.
        self.proc.terminate()
        self.proc.wait(6)
        sys_file.write_text(text.replace("web:\n", "web:\n  listen: 127.0.0.1:0\n", 1))
        p = subprocess.Popen(
            [it.BIN, "web"],
            stderr=subprocess.PIPE,
            stdout=subprocess.DEVNULL,
            encoding="utf-8",
            env=self.env,
        )
        try:
            line = p.stderr.readline()
            if "默认管理密码" in line:
                line = p.stderr.readline()
            self.assertIn("YMPT Web http://127.0.0.1:", line)
            base2 = line.split()[-1]
            req = urllib.request.Request(
                base2 + "/api/v1/session", headers={"Cookie": cookie}
            )
            with urllib.request.urlopen(req, timeout=5) as r:
                self.assertTrue(json.loads(r.read().decode())["authenticated"])

            # Changing credentials invalidates old cookies immediately and clears browser cookie.
            new_pw = secrets.token_hex(16)
            req = urllib.request.Request(
                base2 + "/api/v1/credentials",
                json.dumps(
                    {
                        "username": "admin2",
                        "password": "adminadmin",
                        "newPassword": new_pw,
                    }
                ).encode(),
                {"Content-Type": "application/json", "Cookie": cookie},
                method="POST",
            )
            with urllib.request.urlopen(req, timeout=5) as r:
                self.assertIn("Max-Age=0", r.headers.get("Set-Cookie", ""))

            req = urllib.request.Request(
                base2 + "/api/v1/status", headers={"Cookie": cookie}
            )
            with self.assertRaises(urllib.error.HTTPError) as err:
                urllib.request.urlopen(req, timeout=5)
            self.assertEqual(err.exception.code, 401)
            err.exception.close()

            # Login with new password, then logout clears cookie.
            req = urllib.request.Request(
                base2 + "/api/v1/login",
                json.dumps({"username": "admin2", "password": new_pw}).encode(),
                {"Content-Type": "application/json"},
                method="POST",
            )
            with urllib.request.urlopen(req, timeout=5) as r:
                cookie2 = r.headers.get("Set-Cookie", "").split(";", 1)[0]
            req = urllib.request.Request(
                base2 + "/api/v1/logout",
                b"{}",
                {"Content-Type": "application/json", "Cookie": cookie2},
                method="POST",
            )
            with urllib.request.urlopen(req, timeout=5) as r:
                self.assertIn("Max-Age=0", r.headers.get("Set-Cookie", ""))
        finally:
            p.terminate()
            p.wait(6)
            p.stderr.close()

    def test_network_urls(self):
        env = dict(self.env, YMPT_WEB_TOKEN=secrets.token_hex(32))
        p = subprocess.Popen(
            [it.BIN, "web", "--listen", "0.0.0.0:0"],
            stderr=subprocess.PIPE,
            stdout=subprocess.DEVNULL,
            encoding="utf-8",
            env=env,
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
        first = p.stderr.readline()
        self.assertIn("YMPT Web http://127.0.0.1:", first)
        port = first.split()[-1].rsplit(":", 1)[1]
        second = p.stderr.readline()
        if "其他访问地址：" in second:
            extra = p.stderr.readline().strip()
            self.assertTrue(extra.startswith("http://"), extra)
            url = extra.split()[0]
            self.assertTrue(url.endswith(":" + port), extra)
            self.assertNotIn("127.0.0.1", url)
            self.assertNotIn("198.18.", url)
            with urllib.request.urlopen(url, timeout=4) as r:
                self.assertIn(b"YMPT", r.read())
        else:
            self.assertIn("未检测到其他可用网络地址", second)

    def test_listen_options(self):
        env = dict(self.env, YMPT_WEB_LISTEN="127.0.0.1:0")
        p = subprocess.Popen(
            [it.BIN, "web"],
            stderr=subprocess.PIPE,
            stdout=subprocess.DEVNULL,
            encoding="utf-8",
            env=env,
        )
        try:
            line = p.stderr.readline()
            if "默认管理密码" in line:
                line = p.stderr.readline()
            self.assertIn("YMPT Web http://127.0.0.1:", line)
            with urllib.request.urlopen(line.split()[-1], timeout=4) as r:
                self.assertIn(b"YMPT", r.read())
        finally:
            p.terminate()
            p.wait(6)
            p.stderr.close()

        # -p overrides port from --listen / YMPT_WEB_LISTEN, and --health works even when YMPT_WEB_LISTEN is set.
        p = subprocess.Popen(
            [it.BIN, "web", "--listen", "127.0.0.1:28732", "-p", "0"],
            stderr=subprocess.PIPE,
            stdout=subprocess.DEVNULL,
            encoding="utf-8",
            env=self.env,
        )
        try:
            line = p.stderr.readline()
            if "默认管理密码" in line:
                line = p.stderr.readline()
            self.assertIn("YMPT Web http://127.0.0.1:", line)
            self.assertNotIn(":28732", line)
        finally:
            p.terminate()
            p.wait(6)
            p.stderr.close()

        health = subprocess.run(
            [it.BIN, "daemon", "--health"],
            env=env,
            timeout=5,
            capture_output=True,
            encoding="utf-8",
        )
        self.assertNotEqual(health.returncode, 0)
        self.assertNotIn("cannot be used with", health.stderr)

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

    def test_instant_reload_and_failure_status(self):
        self.cfg["daemon"] = {
            "tasks": {"seed": {"enabled": True, "interval": "1h", "run_on_start": False}}
        }
        self.write()
        self.launch(daemon=True)
        for _ in range(60):
            if self.request("status")["daemon"] == "active":
                break
            time.sleep(0.05)
        else:
            self.fail("initial load timed out")

        # Same-length edit within the same second must wake daemon immediately (no 60s stall).
        cfg = self.request("config")
        cfg["raw"]["daemon"]["tasks"]["seed"]["interval"] = "2h"
        cfg["confirm"] = True
        start = time.monotonic()
        self.request("config", cfg, "PATCH")
        for _ in range(60):
            if self.request("status")["daemon"] == "active":
                break
            time.sleep(0.05)
        else:
            self.fail("same-length reload timed out")
        self.assertLess(time.monotonic() - start, 3.0)

        # Online validation failure surfaces as "pending", then recovering returns to "active".
        cfg = self.request("config")
        cfg["raw"]["yemapt"]["expected_user_id"] = 999999
        cfg["confirm"] = True
        self.request("config", cfg, "PATCH")
        for _ in range(60):
            if self.request("status")["daemon"] == "pending":
                break
            time.sleep(0.05)
        else:
            self.fail("expected pending status on failed online validation")

        cfg = self.request("config")
        cfg["raw"]["yemapt"]["expected_user_id"] = 42
        cfg["confirm"] = True
        self.request("config", cfg, "PATCH")
        for _ in range(60):
            if self.request("status")["daemon"] == "active":
                break
            time.sleep(0.05)
        else:
            self.fail("recovery reload timed out")

    def test_web_ui_security_settings_and_auth_key_mask(self):
        self.cfg["yemapt"]["auth_key"] = it.SECRET
        self.write()
        self.launch()

        # API Auth Key exposes only first 4 chars + asterisks, never full key, and preserves on save.
        cfg = self.request("config")
        masked = cfg["raw"]["yemapt"]["auth_key"]
        self.assertTrue(masked["$keep"])
        self.assertTrue(masked["$mask"].startswith(it.SECRET[:4] + "****"), masked)
        self.assertNotIn(it.SECRET, masked["$mask"])
        cfg["raw"]["seed"]["policy"]["category"] = "masked-check"
        cfg["confirm"] = True
        self.request("config", cfg, "PATCH")
        self.assertIn(it.SECRET, self.path.read_text())

        # Default Web UI system settings.
        sys_cfg = self.request("system")
        self.assertEqual(sys_cfg["language"], "zh-CN")
        self.assertEqual(sys_cfg["maxAuthFailures"], 8)
        self.assertEqual(sys_cfg["banDurationSecs"], 3600)
        self.assertTrue(sys_cfg["clickjackingProtection"])
        self.assertTrue(sys_cfg["csrfProtection"])
        self.assertTrue(sys_cfg["hostHeaderValidation"])
        self.assertEqual(sys_cfg["serverDomains"], ["*"])

        # Clickjacking toggle immediately affects X-Frame-Options & CSP.
        with urllib.request.urlopen(self.base, timeout=4) as r:
            self.assertEqual(r.headers.get("X-Frame-Options"), "DENY")
            self.assertIn("frame-ancestors 'none'", r.headers.get("Content-Security-Policy", ""))
        self.request(
            "system",
            {
                "language": "zh-TW",
                "clickjackingProtection": False,
                "serverDomains": ["ympt.example.org", "*.nas.local"],
                "maxAuthFailures": 2,
                "banDurationSecs": 30,
            },
            "PATCH",
        )
        with urllib.request.urlopen(self.base, timeout=4) as r:
            self.assertIsNone(r.headers.get("X-Frame-Options"))
            self.assertNotIn("frame-ancestors", r.headers.get("Content-Security-Policy", ""))

        # Session reports persisted language.
        self.assertEqual(self.request("session")["language"], "zh-TW")

        # Server domains allow exact & wildcard Host headers over both HTTP & HTTPS Origin.
        self.request("status", Host="ympt.example.org", Origin="https://ympt.example.org")
        self.request("status", Host="box.nas.local:28732", Origin="http://box.nas.local:28732")
        self.request("status", Host="unlisted.invalid", status=403)

        # Disabling Host validation and CSRF validation takes effect immediately.
        self.request(
            "system",
            {"hostHeaderValidation": False, "csrfProtection": False, "language": "en"},
            "PATCH",
        )
        self.request("status", Host="unlisted.invalid", Origin="http://other.example")

        # Per-IP ban triggers after configured maxAuthFailures (2).
        for _ in range(2):
            self.request("login", {"username": "admin", "password": "wrong"}, status=401)
        self.request("login", {"username": "admin", "password": "wrong"}, status=429)

    def test_network_proxy_mode_config_api(self):
        self.cfg["yemapt"]["auth_key"] = it.SECRET
        self.write()
        self.launch()
        cfg = self.request("config")
        self.assertEqual(cfg["defaults"]["network"]["proxy_mode"], "system")
        cfg["raw"]["network"] = {"proxy_mode": "direct"}
        cfg["raw"]["yemapt"]["proxy"] = "direct"
        cfg["confirm"] = True
        saved = self.request("config", cfg, "PATCH")
        self.assertEqual(saved["raw"]["network"]["proxy_mode"], "direct")
        self.assertEqual(saved["raw"]["yemapt"]["proxy"], {"$keep": True, "$mask": "direct"})


if __name__ == "__main__":
    unittest.main()

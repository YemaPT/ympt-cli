"""POSIX terminal test. Run separately with pexpect installed."""

import unittest
from io import StringIO

import integration as it
import pexpect


class Interactive(unittest.TestCase):
    def test_wizard_and_prompts(self):
        fixture = it.TestCLI()
        self.addCleanup(fixture.doCleanups)
        fixture.setUp()
        fixture.path.unlink()
        fixture.env["YMPT__YEMAPT__HOST"] = fixture.url

        def session(*args):
            child = pexpect.spawn(
                str(it.BIN),
                args=list(args),
                env=fixture.env,
                timeout=8,
                encoding="utf-8",
            )
            self.addCleanup(child.close)
            child.logfile_read = StringIO()
            return child

        def finish(child):
            child.expect(pexpect.EOF)
            child.close()
            self.assertEqual(child.exitstatus, 0)
            for secret in (it.SECRET, it.PASSWORD):
                self.assertNotIn(secret, child.logfile_read.getvalue())

        draft = session("config", "init")
        draft.expect_exact("API Auth Key")
        draft.sendline(it.SECRET)
        draft.expect_exact("qbittorrent")
        draft.send("\r")
        draft.expect_exact("下载器 URL")
        draft.sendline("http://127.0.0.1:1")
        draft.expect_exact("用户名")
        draft.sendline("admin")
        draft.expect_exact("密码")
        draft.sendline(it.PASSWORD)
        draft.expect_exact("重新配置下载器")
        draft.send("jj\r")
        draft.expect(pexpect.EOF)
        draft.close()
        self.assertFalse(fixture.path.exists())
        saved = fixture.path.with_name(fixture.path.name + ".draft")
        self.assertTrue(saved.exists())
        self.assertEqual(saved.stat().st_mode & 0o777, 0o600)
        self.assertNotIn(it.SECRET, draft.logfile_read.getvalue())
        self.assertNotIn(it.PASSWORD, draft.logfile_read.getvalue())

        c = session("config", "init")
        c.expect_exact("API Auth Key")
        c.sendline(it.SECRET)
        c.expect_exact("qbittorrent")
        c.send("\r")
        c.expect_exact("下载器 URL")
        c.sendline("http://127.0.0.1:1")
        c.expect_exact("用户名")
        c.sendline("admin")
        c.expect_exact("密码")
        c.sendline(it.PASSWORD)
        c.expect_exact("重新配置下载器")
        c.send("\r")
        c.expect_exact("qbittorrent")
        c.send("\r")
        c.expect_exact("下载器 URL")
        c.sendline(fixture.url)
        c.expect_exact("用户名")
        c.sendline("admin")
        c.expect_exact("密码")
        c.sendline(it.PASSWORD)
        finish(c)
        config = fixture.cli("config")["effective"]
        self.assertEqual(config["yemapt"]["expected_user_id"], 42)
        self.assertFalse(config["seed"]["policy"]["enable_takeover"])
        # Test prompts with only the local mock client. Never contact a tracker.
        for choice in ("q", "s", "a"):
            c = session("seed")
            c.expect_exact("逐个确认")
            c.sendline(choice)
            if choice == "s":
                c.expect_exact("sample.dat")
                c.send("n")
            finish(c)
            self.assertEqual(fixture.s.calls["add"], int(choice == "a"))


if __name__ == "__main__":
    unittest.main()

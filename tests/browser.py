"""Run Node Playwright against an isolated, dynamically bound ympt web."""

import os
import subprocess
import unittest

import integration as it
import web


class Browser(unittest.TestCase):
    def test_volume(self):
        fixture = web.Web()
        self.addCleanup(fixture.doCleanups)
        fixture.setUp()
        fixture.s.tasks.extend(
            it.task(f"{i:040x}", name=f"测试任务-{i}", progress=0.1)
            for i in range(1, 2001)
        )
        fixture.launch()
        env = dict(
            os.environ, TEST_URL=fixture.base, TEST_TOKEN=fixture.token, TEST_LIST="1"
        )
        subprocess.run(["node", "tests/browser.cjs"], env=env, check=True, timeout=100)
        self.assertFalse(fixture.s.calls["add"])

    def test_management(self):
        fixture = web.Web()
        self.addCleanup(fixture.doCleanups)
        fixture.setUp()
        fixture.path.unlink()
        fixture.env["YMPT__YEMAPT__HOST"] = fixture.url
        fixture.launch()
        env = dict(
            os.environ,
            TEST_URL=fixture.base,
            TEST_TOKEN=fixture.token,
            MOCK_URL=fixture.url,
            MOCK_KEY=it.SECRET,
            MOCK_PASSWORD=it.PASSWORD,
        )
        subprocess.run(["node", "tests/browser.cjs"], env=env, check=True, timeout=120)
        self.assertEqual(fixture.s.calls["add"], 1)


if __name__ == "__main__":
    unittest.main()

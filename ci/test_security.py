"""Exercise remote policy decisions and release gates without credentials or API calls."""

import os
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path
from unittest.mock import patch

import github_security as protection


class Policy(unittest.TestCase):
    def setUp(self):
        self.state = {
            "": {
                "full_name": "YemaPT/ympt-cli",
                "private": False,
                "default_branch": "main",
                "permissions": {"admin": True},
            },
            "branches/main": {},
            "codeowners/errors": {"errors": []},
            "rulesets?per_page=100": [],
            "environments?per_page=100": {"total_count": 0, "environments": []},
            **{key: {} for key in protection.ACTIONS},
        }
        self.writes = []
        mock = patch.object(protection, "api", self.api)
        mock.start()
        self.addCleanup(mock.stop)

    def api(self, path, method="GET", data=None):
        if method == "GET":
            return self.state[path]
        self.writes.append(path)
        if path == "rulesets":
            self.state["rulesets?per_page=100"] = [{"id": 42, "name": data["name"]}]
            self.state["rulesets/42"] = data
        elif path.startswith("environments/") and path.count("/") == 1:
            state = self.state["environments?per_page=100"]
            state["total_count"] += 1
            state["environments"].append({"name": path.split("/")[1]})
            self.state[path] = data
        elif path.endswith("/deployment-branch-policies"):
            self.state[path] = {"total_count": 1, "branch_policies": [data]}
        else:
            self.state[path] = data

    def test_bootstrap(self):
        self.assertTrue(protection.check())
        self.assertFalse(self.writes)
        protection.check(True)
        self.assertFalse(protection.check())
        self.writes.clear()
        protection.check(True)
        self.assertFalse(self.writes)
        self.state["environments/release-signing/deployment-branch-policies"][
            "total_count"
        ] = 2
        self.assertTrue(protection.check(True))
        self.assertFalse(self.writes)

    def test_wrong_repo(self):
        self.state[""]["full_name"] = "someone/ympt-cli"
        with self.assertRaises(SystemExit):
            protection.check(True)
        self.assertFalse(self.writes)


class Workflow(unittest.TestCase):
    def test_gates(self):
        ci = Path(".github/workflows/ci.yml").read_text()
        self.assertNotIn("secrets.", ci)
        self.assertNotIn("pull_request_target", ci)
        self.assertNotIn("live-test", ci)
        gate = ci.split("name: Require every test and security check")[1].split(
            "run: |"
        )[1]
        env = dict(os.environ, SECURITY="success", TESTS="success", DOCKER="success")
        subprocess.run(["bash", "-ec", gate], env=env, check=True)
        for job in ("SECURITY", "TESTS", "DOCKER"):
            for state in ("failure", "skipped", "cancelled"):
                self.assertNotEqual(
                    subprocess.run(
                        ["bash", "-ec", gate], env={**env, job: state}, check=False
                    ).returncode,
                    0,
                )

    def test_signing(self):
        release = Path(".github/workflows/release.yml").read_text()
        before, publish = release.split("  publish:\n")
        self.assertNotIn("secrets.YMPT_MINISIGN_PRIVATE_KEY", before)
        self.assertIn(
            "github.ref == 'refs/heads/main' && 'release-signing' || 'preview'", publish
        )
        self.assertIn(
            "github.ref == 'refs/heads/main' && github.ref_protected && secrets.YMPT_MINISIGN_PRIVATE_KEY",
            publish,
        )

    def test_live(self):
        release = Path(".github/workflows/release.yml").read_text()
        live = release.split("  live:\n", 1)[1].split("  build:\n", 1)[0]
        self.assertIn("github.ref == 'refs/heads/main'", live)
        self.assertIn("environment: live-test", live)
        self.assertNotIn("secrets.YEMAPT_", release.replace(live, ""))
        guard = textwrap.dedent(live.split("run: |", 1)[1].split("      - if:", 1)[0])
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / "output"
            for configured, protected, code in [
                ("false", "false", 0),
                ("true", "false", 1),
                ("true", "true", 0),
            ]:
                output.write_text("")
                result = subprocess.run(
                    ["bash", "-ec", guard],
                    check=False,
                    capture_output=True,
                    env=dict(
                        os.environ,
                        CONFIGURED=configured,
                        GITHUB_REF_PROTECTED=protected,
                        GITHUB_OUTPUT=str(output),
                        GITHUB_STEP_SUMMARY=str(Path(tmp) / "summary"),
                    ),
                )
                self.assertEqual(result.returncode, code)
                self.assertEqual(
                    "enabled=true" in output.read_text(),
                    configured == protected == "true",
                )


if __name__ == "__main__":
    unittest.main()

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

    def test_solo_policy(self):
        rules = {r["type"]: r for r in protection.RULESET["rules"]}
        self.assertFalse(protection.RULESET["bypass_actors"])
        self.assertFalse(any(rules["pull_request"]["parameters"].values()))
        self.assertTrue(
            rules["required_status_checks"]["parameters"][
                "strict_required_status_checks_policy"
            ]
        )
        self.state["branches/main"] = {"protected": True}
        policy = self.state["branches/main/protection"] = {
            "enforce_admins": {"enabled": True},
            "required_pull_request_reviews": {
                "required_approving_review_count": 0,
                "require_code_owner_review": False,
                "require_last_push_approval": False,
            },
            "required_status_checks": {
                "strict": True,
                "checks": [{"context": "ympt-ci-required", "app_id": 15368}],
            },
            "allow_force_pushes": {"enabled": False},
            "allow_deletions": {"enabled": False},
        }
        self.assertFalse(protection.check(True))
        self.assertNotIn("rulesets", self.writes)
        policy["enforce_admins"]["enabled"] = False
        self.assertTrue(protection.check())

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
        env = dict(
            os.environ,
            DOCS="success",
            SECURITY="success",
            TESTS="success",
            DOCKER="success",
        )
        subprocess.run(["bash", "-ec", gate], env=env, check=True)
        for job in ("DOCS", "SECURITY", "TESTS", "DOCKER"):
            for state in ("failure", "skipped", "cancelled"):
                self.assertNotEqual(
                    subprocess.run(
                        ["bash", "-ec", gate], env={**env, job: state}, check=False
                    ).returncode,
                    0,
                )

    def test_ubuntu_packages(self):
        # Exercise the real wrapper without privileges, downloads or a Linux host.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name, script in {
                "lsb_release": "echo noble",
                "dpkg": 'echo "$ARCH"',
                "sudo": """
                    test "$1" = apt-get
                    for arg in "$@"; do
                        case "$arg" in
                            Dir::Etc::sourcelist=*) cat "${arg#*=}" >"$TMPDIR/list" ;;
                            update|install) echo "$arg" >>"$TMPDIR/calls"
                                if [ "$arg" = "$FAIL" ]; then exit 100; fi ;;
                        esac
                    done
                    echo "$*" >>"$TMPDIR/options"
                """,
            }.items():
                stub = root / name
                stub.write_text("#!/bin/sh\nset -eu\n" + textwrap.dedent(script))
                stub.chmod(0o755)
            for arch, fail in [
                ("amd64", ""),
                ("arm64", ""),
                ("amd64", "update"),
                ("arm64", "install"),
            ]:
                with self.subTest(arch=arch, fail=fail):
                    calls = root / "calls"
                    calls.write_text("")
                    env = dict(
                        os.environ,
                        PATH=f"{tmp}:{os.environ['PATH']}",
                        TMPDIR=tmp,
                        ARCH=arch,
                        FAIL=fail,
                    )
                    result = subprocess.run(
                        ["sh", "ci/apt-install.sh", "musl-tools"], env=env, check=False
                    )
                    self.assertEqual(result.returncode, 100 if fail else 0)
                    self.assertEqual(
                        calls.read_text().splitlines(),
                        ["update"] if fail == "update" else ["update", "install"],
                    )
                    sources = (root / "list").read_text().splitlines()
                    hosts = {line.split()[2].split("/")[2] for line in sources}
                    expected = (
                        {"ports.ubuntu.com"}
                        if arch == "arm64"
                        else {"archive.ubuntu.com", "security.ubuntu.com"}
                    )
                    self.assertEqual(hosts, expected)
                    self.assertTrue(all("signed-by=" in s for s in sources))
            for line in (root / "options").read_text().splitlines():
                for flag in (
                    "Dir::Etc::sourceparts=-",
                    "Acquire::Retries=3",
                    "Acquire::https::Timeout=30",
                    "APT::Update::Error-Mode=any",
                ):
                    self.assertIn(flag, line)

    def test_rehearsal(self):
        workflow = Path(".github/workflows/signing-check.yml").read_text()
        self.assertIn("permissions: {}", workflow)
        self.assertIn("github.ref == 'refs/heads/main' && github.ref_protected", workflow)
        self.assertIn("environment: release-signing", workflow)
        self.assertIn("minisign -Vm", workflow)
        for forbidden in ("checkout@", "upload-artifact", "gh release", "publish.sh"):
            self.assertNotIn(forbidden, workflow)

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

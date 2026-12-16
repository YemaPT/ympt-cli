import os
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest.mock import patch

import version
from version import channel, docs_only, next_version, plan, stamp


class VersionTests(unittest.TestCase):
    def test_docs(self):
        self.assertTrue(
            docs_only(
                [
                    "README.md",
                    "docs/a.md",
                    "docs/.vitepress/config.mts",
                    "docs/.vitepress/theme/site.css",
                    "docs/package.json",
                    "docs/package-lock.json",
                    "docs/public/social.png",
                    ".github/workflows/pages.yml",
                    "TESTING.md",
                    "README.zh.md",
                    ".github/ISSUE_TEMPLATE/bug.yml",
                    ".github/pull_request_template.md",
                ]
            )
        )
        for f in [
            "src/main.rs",
            "install.sh",
            "examples/config.yaml",
            "docs/build.sh",
            ".github/workflows/release.yml",
            "ci/package.py",
            "Cargo.lock",
        ]:
            self.assertFalse(docs_only(["README.md", f]))

    def test_stable(self):
        self.assertEqual(next_version([], "0.1.0"), "0.1.0")
        tags = ["v1.4.9", "v1.4.10", "v1.4.11-dev.123.g1234567", "invalid"]
        for bump, out in [
            ("patch", "1.4.11"),
            ("minor", "1.5.0"),
            ("major", "2.0.0"),
            ("custom", "3.4.5"),
        ]:
            self.assertEqual(next_version(tags, "0.1.0", bump, "v3.4.5"), out)
        for bad in ["1.4.10", "1.0.0", "2.0.0-rc", "3.0.00", "2.0.0\nother=value"]:
            with self.assertRaises(ValueError):
                next_version(tags, "0.1.0", "custom", bad)

    def test_plan(self):
        env = {
            "GITHUB_REF_NAME": "main",
            "GITHUB_REF_TYPE": "branch",
            "GITHUB_SHA": "a8f32bc1234",
            "GITHUB_RUN_NUMBER": "128",
        }
        self.assertEqual(
            plan(dict(env, BEFORE="0" * 40)), {"version": "", "live": "false"}
        )
        with patch.object(
            version,
            "git",
            return_value="ci/version.py\0.github/workflows/signing-check.yml\0",
        ):
            self.assertEqual(
                plan(dict(env, BEFORE="abc")), {"version": "", "live": "false"}
            )
        with patch.object(version, "git", side_effect=["v0.1.3", ""]):
            self.assertEqual(
                plan(env), {"version": "0.1.4", "channel": "stable", "live": "true"}
            )
        with patch.object(version, "git", side_effect=["v0.1.3", "v0.1.3"]):
            self.assertFalse(plan(env)["version"])
        with patch.object(version, "git", return_value="v0.1.3"):
            self.assertEqual(plan(dict(env, BUMP="minor"))["version"], "0.2.0")
        with patch.object(version, "git", return_value="README.md\0"):
            self.assertEqual(
                plan(dict(env, BEFORE="abcdef")), {"version": "", "live": "false"}
            )
        with patch.object(version, "git", return_value="v0.1.3"):
            env["GITHUB_REF_NAME"] = "feature/rss"
            self.assertEqual(
                plan(env),
                {
                    "version": "0.1.4-feature-rss.128.ga8f32bc",
                    "channel": "feature-rss",
                    "live": "false",
                },
            )
        for name in ("latest", "stable", "123", "测试", "a" * 60):
            self.assertNotEqual(name, channel(name))
            self.assertLessEqual(len(channel(name)), 48)

    def test_stamp(self):
        old = Path.cwd()
        with tempfile.TemporaryDirectory() as tmp:
            for name in ["Cargo.lock", "Cargo.toml"]:
                Path(tmp, name).write_bytes(Path(name).read_bytes())
            try:
                os.chdir(tmp)
                v = "0.1.4-dev.128.ga8f32bc"
                stamp(v)
                self.assertEqual(
                    tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))[
                        "package"
                    ]["version"],
                    v,
                )
                packages = tomllib.loads(
                    Path("Cargo.lock").read_text(encoding="utf-8")
                )["package"]
                self.assertEqual(
                    [p["version"] for p in packages if p["name"] == "ympt"], [v]
                )
            finally:
                os.chdir(old)


if __name__ == "__main__":
    unittest.main()

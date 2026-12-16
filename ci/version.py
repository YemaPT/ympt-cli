"""Select release versions from Git tags. Stamp only disposable build checkouts."""

import hashlib
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

NUM = r"(?:0|[1-9][0-9]*)"
STABLE = re.compile(rf"{NUM}\.{NUM}\.{NUM}")
VERSION = re.compile(STABLE.pattern + r"(?:-[a-z0-9-]{1,48}\.[0-9]+\.g[0-9a-f]{7,40})?")


def git(*args):
    return subprocess.check_output(["git", *args]).decode().strip("\n")


def docs_only(paths):
    return all(
        ("/" not in p and p.lower().endswith((".md", ".rst")))
        or p.startswith((".github/ISSUE_TEMPLATE/", ".github/pull_request_template."))
        or p
        in {
            ".github/workflows/pages.yml",
            "docs/package.json",
            "docs/package-lock.json",
            "docs/.markdownlint-cli2.jsonc",
            "ci/check_docs.py",
            "ci/test_doc_examples.py",
            "ci/terminal_demo.py",
        }
        or (
            p.startswith("docs/")
            and p.lower().endswith(
                (
                    ".md",
                    ".rst",
                    ".txt",
                    ".png",
                    ".svg",
                    ".jpg",
                    ".css",
                    ".ts",
                    ".mts",
                    ".js",
                    ".mjs",
                    ".vue",
                )
            )
        )
        for p in paths
    )


def channel(branch):
    name = re.sub("[^a-z0-9]+", "-", branch.lower()).strip("-")
    if (
        not name
        or len(name) > 48
        or name.isdigit()
        or name in {"latest", "stable", "main"}
    ):
        name = (
            (name[:36].rstrip("-") or "branch")
            + "-"
            + hashlib.sha256(branch.encode()).hexdigest()[:8]
        )
    return name


def next_version(tags, initial, bump="patch", custom=""):
    versions = [
        tuple(map(int, t[1:].split(".")))
        for t in tags
        if t.startswith("v") and STABLE.fullmatch(t[1:])
    ]
    current = max(versions, default=None)
    if bump == "custom":
        value = custom.removeprefix("v")
        if not STABLE.fullmatch(value) or (
            current and tuple(map(int, value.split("."))) <= current
        ):
            raise ValueError("Custom version must be a higher stable SemVer")
        return value
    if not current and bump == "patch":
        return initial
    parts = list(current or map(int, initial.split(".")))
    index = ["major", "minor", "patch"].index(bump)
    parts[index] += 1
    return ".".join(map(str, parts[: index + 1] + [0] * (2 - index)))


def stamp(version):
    if not VERSION.fullmatch(version):
        raise ValueError("Invalid release version")
    for file in ("Cargo.toml", "Cargo.lock"):
        path = Path(file)
        data = path.read_text(encoding="utf-8")
        data, n = re.subn(
            r'(?m)^(name = "ympt"\nversion = ")[^"]+"', rf'\g<1>{version}"', data
        )
        if n != 1:
            raise ValueError(file)
        path.write_text(data, encoding="utf-8")


def plan(env):
    if env["GITHUB_REF_TYPE"] != "branch":
        raise ValueError("Select a branch")
    branch = env["GITHUB_REF_NAME"]
    sha = env["GITHUB_SHA"]
    before = env.get("BEFORE", "")
    bump = env.get("BUMP") or "patch"
    # Creating main initializes the default branch without publishing a stable tag.
    if branch == "main" and before == "0" * 40:
        return {"version": "", "live": "false"}
    if bump == "test":
        return {"version": "", "live": str(branch == "main").lower()}
    if before and before.strip("0"):
        diff = git("diff", "--no-renames", "--name-only", "-z", before, sha)
        changes = set(diff.rstrip("\0").split("\0"))
        # A signing rehearsal changes no shipped files and must never mint a tag.
        if ".github/workflows/signing-check.yml" in changes:
            changes -= {
                ".github/workflows/signing-check.yml",
                ".github/main-ruleset.json",
                ".github/workflows/ci.yml",
                "ci/github_security.py",
                "tests/docker_clients.py",
                "ci/version.py",
            }
        if docs_only(changes):
            return {"version": "", "live": "false"}
    tags = git("tag", "--list", "v*").splitlines()
    initial = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["package"][
        "version"
    ]
    preview = branch != "main"
    if (
        not preview
        and bump == "patch"
        and any(
            STABLE.fullmatch(t[1:])
            for t in git("tag", "--points-at", sha, "--list", "v*").splitlines()
        )
    ):
        return {"version": "", "live": "false"}
    v = next_version(tags, initial, "patch" if preview else bump, env.get("CUSTOM", ""))
    name = channel(branch) if preview else "stable"
    if preview:
        v += f"-{name}.{env['GITHUB_RUN_NUMBER']}.g{sha[:7]}"
    if not VERSION.fullmatch(v):
        raise ValueError("Invalid version")
    return {"version": v, "channel": name, "live": str(not preview).lower()}


if __name__ == "__main__":
    if len(sys.argv) > 1:
        stamp(sys.argv[1])
    else:
        with open(os.environ["GITHUB_OUTPUT"], "a") as out:
            for key, value in plan(os.environ).items():
                print(f"{key}={value}", file=out)
                print(key, value)

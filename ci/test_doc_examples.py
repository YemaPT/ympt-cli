"""Validate snippets with the actual binary. Never run a documented write command."""

import json
import os
import re
import shlex
import shutil
import subprocess
import tempfile
import textwrap
from pathlib import Path

binary = Path(os.environ.get("YMPT_BIN", "target/debug/ympt")).resolve()
pages = [Path("README.md"), Path("README.en.md"), *Path("docs").glob("*.md")]
for section in [
    "guide",
    "clients",
    "deployment",
    "reference",
    "features",
    "concepts",
    "en",
    "development",
]:
    pages.extend(Path("docs", section).glob("*.md"))


def check_yaml(source, body):
    if body.startswith("services:"):
        compose = (
            ["docker-compose"]
            if shutil.which("docker-compose")
            else ["docker", "compose"]
        )
        subprocess.run(
            [*compose, "-f", "-", "config", "-q"],
            input=body,
            text=True,
            check=True,
            timeout=20,
            env=dict(env, YMPT_USER="1000:1000"),
        )
        return
    if body.startswith("torrent_source:"):
        body = (
            "clients:\n  - id: demo\n    type: transmission\n    url: http://localhost:9091\n"
            + textwrap.indent(body, "    ")
        )
    if not re.search(r"^clients:", body, re.MULTILINE):
        body += "\nclients:\n  - {id: demo, type: qbittorrent, url: http://localhost:8080}\n"
    if "auth_key_file: /run/secrets/yemapt" in body:
        key = Path(home, "demo")
        key.write_text("demo")
        key.chmod(0o600)
        body = body.replace("/run/secrets/yemapt", str(key))
    cfg = Path(home, "config.yaml")
    cfg.write_text(body, encoding="utf-8")
    result = subprocess.run(
        [binary, "config", "check", "--offline"],
        env=env,
        capture_output=True,
        check=False,
        timeout=10,
    )
    if result.returncode:
        raise SystemExit(f"{source}: {result.stderr.decode()}")


commands = set()
with tempfile.TemporaryDirectory() as home:
    env = {
        "PATH": os.environ["PATH"],
        "HOME": home,
        "YMPT_HOME": home,
        "YEMAPT_AUTH_KEY": "demo",
        "QB_NAS_PASSWORD": "demo",
        "YMPT_HOOK_TOKEN": "example-only-" * 3,
        "YMPT_NOTIFY_URL": "https://example.org/hook",
    }
    for source in Path("examples").glob("*.yaml"):
        check_yaml(source, source.read_text(encoding="utf-8"))
    for source in pages:
        text = source.read_text(encoding="utf-8")
        for kind, body in re.findall(
            r"^```(\w+)\n(.*?)^```", text, re.MULTILINE | re.DOTALL
        ):
            if kind == "yaml":
                check_yaml(source, body)
            elif kind == "json":
                json.loads(body)
            elif kind == "sh":
                commands.update(re.findall(r"^ympt (.+)$", body, re.MULTILINE))
        commands.update(
            re.findall(
                r"`ympt ((?:seed|config|cache|daemon|web|upgrade|man|completions|--help|--version)\b[^`\n]*)`",
                text,
            )
        )
    for cmd in sorted(commands):
        subprocess.run(
            [binary, *shlex.split(cmd), "--help"],
            env=env,
            cwd=home,
            timeout=10,
            check=True,
            stdout=subprocess.DEVNULL,
        )
print(f"Checked examples and {len(commands)} CLI invocations")

"""Build release notes from reachable tags, changelog sections and direct commits."""

import os
import re
from pathlib import Path

from version import STABLE, VERSION, git


def previous_tag(channel, sha, tag):
    stable = ""
    for candidate in git(
        "tag", "--merged", sha, "--sort=-v:refname", "v*"
    ).splitlines():
        if candidate == tag or not VERSION.fullmatch(candidate[1:]):
            continue
        if STABLE.fullmatch(candidate[1:]):
            stable = stable or candidate
        elif candidate.partition("-")[2].split(".")[0] == channel:
            return candidate
    return stable


def highlights(text, version):
    sections = re.split(r"^##[ \t]+(.+)$", text, flags=re.MULTILINE)
    pending = ""
    for heading, body in zip(sections[1::2], sections[2::2]):
        if heading.strip() in ("尚未发布", "[Unreleased]", "Unreleased"):
            pending = body.strip()
        if (
            heading.strip()
            and heading.split()[0].strip("[]").removeprefix("v") == version
        ):
            return body.strip()
    return pending


def notes(repo, version, channel, sha, previous, bridge):
    tag = "v" + version
    source = f"https://raw.githubusercontent.com/{repo}/{tag}"
    url = f"https://github.com/{repo}"
    preview = channel != "stable"
    title = f"ympt {tag}" + (f" (Preview: {channel})" if preview else "")
    body = """ympt 是 YemaPT 辅种工具，可扫描 qBittorrent、Transmission、Deluge 和 rTorrent 的完种任务，按分片内容查重并定时巡检。
"""
    if preview:
        body += "\n> 预览版供联调和尝鲜。通过 GitHub HTTPS 获取 `SHA256SUMS` 校验，不提供正式版签名。\n"
    if bridge:
        body += "\n本次额外保留裸程序，供旧版自动升级。手动下载请选择压缩包，仍在使用 dev.3 的用户请先升级到此版本。\n"
    body += f"""
## 安装与升级

**Linux / macOS** · `.tar.gz`

```sh
curl -fsSL --max-time 60 {source}/install.sh -o install.sh && YMPT_VERSION={tag} sh install.sh
```

**Windows x64** · 默认 MSVC ZIP，使用 GNU 版可追加 `-Toolchain gnu`

```powershell
Invoke-WebRequest -UseBasicParsing -TimeoutSec 60 {source}/install.ps1 -OutFile install.ps1 -ErrorAction Stop
.\\install.ps1 -Version {tag}
```

**已安装 ympt** · 更新到此版本

```sh
ympt upgrade --version {tag} -y
```

**Docker**

```sh
docker pull ghcr.io/{repo.lower()}:{version}
```
"""
    changes = highlights(Path("CHANGELOG.md").read_text(encoding="utf-8"), version)
    if changes:
        body += "\n## 版本亮点\n\n" + changes[:12000] + "\n"
    span = f"{previous}..{sha}" if previous else sha
    link = f"compare/{previous}...{tag}" if previous else f"commits/{tag}"
    commits = git("log", "--no-merges", "-30", "--format=%H %s", span)
    body += "\n## 提交记录\n\n"
    for line in commits.splitlines():
        commit, _, subject = line.partition(" ")
        subject = subject[:180].replace("`", "ˋ")
        body += f"- [`{commit[:7]}`]({url}/commit/{commit}) `{subject}`\n"
    if not commits:
        body += "没有新增的非合并提交。\n"
    return title, body + f"\n[完整变更记录]({url}/{link})\n"


if __name__ == "__main__":
    version, channel, sha = (
        os.environ[k] for k in ("VERSION", "CHANNEL", "GITHUB_SHA")
    )
    if not VERSION.fullmatch(version):
        raise ValueError("Invalid version")
    previous = previous_tag(channel, sha, "v" + version)
    # Only the immediate successor of the original raw-only dev release needs both formats.
    bridge = channel == "dev" and previous == "v0.1.0-dev.3.g9eba2a2"
    title, body = notes(
        os.environ["GITHUB_REPOSITORY"], version, channel, sha, previous, bridge
    )
    Path("dist/title").write_text(title, encoding="utf-8")
    Path("dist/notes.md").write_text(body, encoding="utf-8")
    if bridge:
        for name in Path("dist/assets").read_text().splitlines():
            print(name.removesuffix(".tar.gz").replace(".zip", ".exe"))

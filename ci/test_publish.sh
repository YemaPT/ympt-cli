#!/usr/bin/env bash
# Simulate publishing locally. No registry credentials or GitHub API access.
set -euo pipefail
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
cp Dockerfile ci/publish.sh README*.md LICENSE CONTRIBUTING.md SECURITY.md TESTING.md "$root/"
mkdir -p "$root/docs/public"
cp docs/public/logo-128.png docs/public/terminal.svg "$root/docs/public/"
mkdir "$root/ci"
cp ci/{package,release_notes,version}.py "$root/ci/"
cd "$root"
# Keep simulated versions independent of the project's real release history.
cat >CHANGELOG.md <<'NOTES'
## 尚未发布
Preview changes

## [0.1.4]
Stable changes
NOTES
mkdir bin dist
export LOG="$root/log" PATH="$root/bin:$PATH"
cat >bin/gh <<'STUB'
#!/usr/bin/env bash
echo "gh $*" >>"$LOG"
if [[ "$2" == view ]]; then exit 1; fi
STUB
cat >bin/docker <<'STUB'
#!/usr/bin/env bash
echo "docker $*" >>"$LOG"
if [[ "$1" == login ]]; then cat >/dev/null; fi
if [[ "$2" == build && "${FAIL_IMAGE:-}" == yes ]]; then exit 1; fi
STUB
chmod +x bin/*
git init -q
git add README.md
git -c user.name=test -c user.email=test@example.invalid commit -qm "first change"
mkdir -p dist/extras/{completions,man/man1}
for shell in bash zsh fish powershell; do echo "$shell" >"dist/extras/completions/ympt.$shell"; done
echo manual >dist/extras/man/man1/ympt.1
export GH_TOKEN=placeholder GITHUB_REPOSITORY=YemaPT/ympt-cli GITHUB_ACTOR=test
export GITHUB_SHA="$(git rev-parse HEAD)" GITHUB_RUN_NUMBER=42 GITHUB_SERVER_URL=https://github.com
export VERSION=0.1.4 GITHUB_REF_NAME=main CHANNEL=stable
for f in ympt-{linux,macos}-{x64,arm64} ympt-windows-x64-{gnu,msvc}.exe ympt-windows-arm64-msvc.exe; do echo "$f" > "dist/$f"; done
unset YMPT_MINISIGN_PUBLIC_KEY YMPT_MINISIGN_PRIVATE_KEY
export GITHUB_REF_PROTECTED=true
if bash publish.sh; then exit 1; fi
if YMPT_MINISIGN_PUBLIC_KEY=public bash publish.sh; then exit 1; fi
test ! -s log
command -v minisign >/dev/null
ed25519=
if (minisign -h 2>&1 || true) | grep -q 'Ed25519 key'; then ed25519=-E; fi
minisign -G $ed25519 -W -p "$root/pub" -s "$root/key" >/dev/null
YMPT_MINISIGN_PUBLIC_KEY=$(tail -1 pub)
YMPT_MINISIGN_PRIVATE_KEY=$(cat key)
export YMPT_MINISIGN_PRIVATE_KEY YMPT_MINISIGN_PUBLIC_KEY
minisign -G $ed25519 -W -p "$root/other.pub" -s "$root/other.key" >/dev/null
if YMPT_MINISIGN_PUBLIC_KEY="$(tail -1 other.pub)" bash publish.sh 2>/dev/null; then exit 1; fi
test ! -s log
bash publish.sh
minisign -Vm dist/SHA256SUMS -P "$YMPT_MINISIGN_PUBLIC_KEY"
grep -Fxq '# ympt v0.1.4' dist/SHA256SUMS
if GITHUB_REF_PROTECTED=false bash publish.sh; then exit 1; fi
unset YMPT_MINISIGN_PRIVATE_KEY YMPT_MINISIGN_PUBLIC_KEY

grep -q 'release create v0.1.4 --draft' log
grep -q 'ympt-cli:latest' log
grep -q 'release edit v0.1.4 --draft=false --latest=true' log

grep -Fxq 'ympt v0.1.4' dist/title
grep -q 'first change' dist/notes.md
grep -q 'commits/v0.1.4' dist/notes.md
grep -q '版本亮点' dist/notes.md
grep -Fxq 'Stable changes' dist/notes.md
if grep -Fq 'Preview changes' dist/notes.md; then exit 1; fi
python3 - <<'CHECK'
import tarfile
import zipfile
from pathlib import Path

expected = {
    "ympt-linux-x64.tar.gz": "ympt-linux-x64",
    "ympt-linux-arm64.tar.gz": "ympt-linux-arm64",
    "ympt-macos-x64.tar.gz": "ympt-macos-x64",
    "ympt-macos-arm64.tar.gz": "ympt-macos-arm64",
    "ympt-windows-arm64-msvc.zip": "ympt-windows-arm64-msvc.exe",
    "ympt-windows-x64-msvc.zip": "ympt-windows-x64-msvc.exe",
    "ympt-windows-x64-gnu.zip": "ympt-windows-x64-gnu.exe",
}
assert set(Path("dist/assets").read_text().splitlines()) == set(expected)
for filename, binary in expected.items():
    path = Path("dist") / filename
    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as z:
            assert z.read("ympt.exe") == (Path("dist") / binary).read_bytes()
            readme = z.read("README.md")
            names = z.namelist()
    else:
        with tarfile.open(path) as tar:
            assert tar.getmember("ympt").mode == 0o755
            assert tar.extractfile("ympt").read() == (Path("dist") / binary).read_bytes()
            readme = tar.extractfile("README.md").read()
            names = tar.getnames()
    assert b"/blob/v0.1.4/SECURITY.md" in readme
    assert {"README.en.md", "docs/public/logo-128.png", "docs/public/terminal.svg"} <= set(names)
    assert {"LICENSE", "README.md", "completions/ympt.zsh", "man/man1/ympt.1"} <= set(names)
CHECK
git tag v0.1.0-dev.3.g9eba2a2
git -c user.name=test -c user.email=test@example.invalid commit --allow-empty -qm "next change"
export GITHUB_SHA="$(git rev-parse HEAD)"
export VERSION=0.1.5-dev.42.g${GITHUB_SHA:0:7} CHANNEL=dev GITHUB_REF_NAME=dev
: >log
bash publish.sh
grep -q -- '--prerelease' log
grep -Fxq "ympt v$VERSION (Preview: dev)" dist/title
grep -q "compare/v0.1.0-dev.3.g9eba2a2...v$VERSION" dist/notes.md
grep -q "next change" dist/notes.md
grep -Fxq 'Preview changes' dist/notes.md
if grep -Fq 'Stable changes' dist/notes.md; then exit 1; fi
if grep -q 'first change' dist/notes.md; then exit 1; fi
test "$(wc -l < dist/SHA256SUMS)" -eq 7
if grep -q "dev.3 用户" dist/notes.md; then exit 1; fi
git tag "v$VERSION"
export GITHUB_RUN_NUMBER=43 VERSION="${VERSION/.42./.43.}"
bash publish.sh
test "$(wc -l < dist/SHA256SUMS)" -eq 7
grep -q 'ympt-cli:dev' log
if grep -q 'ympt-cli:latest' log; then exit 1; fi
grep -q -- '--latest=false' log
: >log
if FAIL_IMAGE=yes bash publish.sh; then exit 1; fi
if grep -q 'release edit' log; then exit 1; fi

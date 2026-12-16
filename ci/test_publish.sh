#!/usr/bin/env bash
# Simulate publishing locally. No registry credentials or GitHub API access.
set -euo pipefail
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
cp Dockerfile ci/publish.sh "$root/"
cd "$root"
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
export GH_TOKEN=placeholder GITHUB_REPOSITORY=YemaPT/ympt-cli GITHUB_ACTOR=test
export GITHUB_SHA=12345678 GITHUB_RUN_NUMBER=42 GITHUB_SERVER_URL=https://github.com
export VERSION=0.1.4 GITHUB_REF_NAME=main CHANNEL=stable
for f in ympt-{x86_64,aarch64}-unknown-linux-musl ympt-{x86_64,aarch64}-apple-darwin ympt-x86_64-pc-windows-{gnu,msvc}.exe; do echo "$f" > "dist/$f"; done
bash publish.sh
grep -q 'release create v0.1.4 --draft' log
grep -q 'ympt-cli:latest' log
grep -q 'release edit v0.1.4 --draft=false --latest=true' log
test "$(wc -l < dist/SHA256SUMS)" -eq 6
export VERSION=0.1.5-dev.42.g1234567 CHANNEL=dev GITHUB_REF_NAME=dev
: >log
bash publish.sh
grep -q -- '--prerelease' log
grep -q 'ympt-cli:dev' log
if grep -q 'ympt-cli:latest' log; then exit 1; fi
grep -q -- '--latest=false' log
: >log
if FAIL_IMAGE=yes bash publish.sh; then exit 1; fi
if grep -q 'release edit' log; then exit 1; fi

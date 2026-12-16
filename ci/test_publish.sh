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
if command -v minisign >/dev/null; then
  ed25519=
  if (minisign -h 2>&1 || true) | grep -q 'Ed25519 key'; then ed25519=-E; fi
  minisign -G $ed25519 -W -p "$root/pub" -s "$root/key" >/dev/null
  export GITHUB_REF_PROTECTED=true
  YMPT_MINISIGN_PUBLIC_KEY=$(tail -1 pub)
  YMPT_MINISIGN_PRIVATE_KEY=$(cat key)
  export YMPT_MINISIGN_PRIVATE_KEY YMPT_MINISIGN_PUBLIC_KEY
  bash publish.sh
  minisign -Vm dist/SHA256SUMS -P "$YMPT_MINISIGN_PUBLIC_KEY"
  grep -Fxq '# ympt v0.1.4' dist/SHA256SUMS
  if GITHUB_REF_PROTECTED=false bash publish.sh; then exit 1; fi
  unset YMPT_MINISIGN_PRIVATE_KEY YMPT_MINISIGN_PUBLIC_KEY
fi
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

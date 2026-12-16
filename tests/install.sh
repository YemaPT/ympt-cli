#!/bin/sh
# Validate the release installer without network requests or global installation.
set -eu
base=$(mktemp -d)
trap 'rm -rf "$base"' EXIT
export PATH="$base:$PATH" YMPT_INSTALL_DIR="$base/bin"
export YMPT_MIRROR=https://mirror.invalid/ YMPT_REPO=YemaPT/ympt-cli
export fixture="${YMPT_BIN:-target/debug/ympt}"
YMPT_VERSION="v$("$fixture" --version | cut -d " " -f2)"
export YMPT_VERSION
case "$(uname -m)" in
  x86_64|amd64) arch=x86_64 ;;
  aarch64|arm64) arch=aarch64 ;;
  *) exit 1 ;;
esac
case "$(uname -s)" in
  Linux) target=$arch-unknown-linux-musl ;;
  Darwin) target=$arch-apple-darwin ;;
  *) exit 1 ;;
esac
export asset="ympt-$target"
export checksum="$(shasum -a 256 "$fixture" | awk '{print $1}')"
cat > "$base/curl" <<'STUB'
#!/bin/sh
set -eu
while [ "$#" -gt 3 ]; do shift; done
test "$2" = -o
url="https://github.com/$YMPT_REPO/releases/download/$YMPT_VERSION"
case "$1" in
  "$url/SHA256SUMS") printf '%s  %s\n' "$checksum" "$asset" >"$3" ;;
  "$YMPT_MIRROR$url/$asset") cp "$fixture" "$3" ;;
  *) exit 1 ;;
esac
STUB
chmod +x "$base/curl"
sh install.sh
cmp "$fixture" "$YMPT_INSTALL_DIR/ympt"
printf 'previous version\n' > "$YMPT_INSTALL_DIR/ympt"
for invalid in bad "$(printf '%064d' 0)"; do
    if checksum="$invalid" sh install.sh >"$base/log" 2>&1; then exit 1; fi
    test "$(cat "$YMPT_INSTALL_DIR/ympt")" = "previous version"
done

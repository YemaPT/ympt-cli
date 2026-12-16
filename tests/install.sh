#!/bin/sh
# Validate the release installer without network requests or global installation.
set -eu
base=$(mktemp -d)
trap 'rm -rf "$base"' EXIT
export HOME="$base/home" SHELL=/bin/bash
unset ZDOTDIR XDG_CONFIG_HOME
mkdir -p "$HOME"
export PATH="$base:$PATH" YMPT_INSTALL_DIR="$base/bin"
export YMPT_MIRROR=https://mirror.invalid/ YMPT_REPO=YemaPT/ympt-cli
export fixture="${YMPT_BIN:-target/debug/ympt}"
YMPT_VERSION="v$("$fixture" --version | cut -d " " -f2)"
export YMPT_VERSION
# Exercise a preview with the same public key environment as the release job.
case "$YMPT_VERSION" in
    *-*) export YMPT_MINISIGN_PUBLIC_KEY="$(tail -1 tests/minisign.pub)" ;;
    *) unset YMPT_MINISIGN_PUBLIC_KEY ;;
esac
case "$(uname -m)" in
  x86_64|amd64) arch=x64 ;;
  aarch64|arm64) arch=arm64 ;;
  *) exit 1 ;;
esac
case "$(uname -s)" in
  Linux) target=linux-$arch ;;
  Darwin) target=macos-$arch ;;
  *) exit 1 ;;
esac
export asset="ympt-$target.tar.gz"
cp "$fixture" "$base/ympt"
if [ "$(wc -c <"$base/ympt")" -gt 67108864 ]; then strip -g "$base/ympt"; fi
fixture="$base/ympt"
export archive="$base/$asset"
COPYFILE_DISABLE=1 tar -czf "$archive" -C "$base" ympt
checksum="$(shasum -a 256 "$archive" | awk '{print $1}')"
export checksum
cat > "$base/curl" <<'STUB'
#!/bin/sh
set -eu
if [ "${4:-}" = https://raw.githubusercontent.com/YemaPT/ympt-cli/main/install.sh ]; then
    cat install.sh
    exit 0
fi
while [ "$#" -gt 3 ]; do shift; done
test "$2" = -o
YMPT_VERSION=${YMPT_VERSION:-latest}
url="https://github.com/$YMPT_REPO/releases/download/$YMPT_VERSION"
if [ "$YMPT_VERSION" = latest ]; then
    url="https://github.com/$YMPT_REPO/releases/latest/download"
fi
case "$1" in
  "$YMPT_MIRROR$url/SHA256SUMS"*) cp "$signed/${1##*/}" "$3" ;;
  "$url/SHA256SUMS") printf '%s  %s\n' "$checksum" "$asset" >"$3" ;;
  "$YMPT_MIRROR$url/$asset") cp "$archive" "$3" ;;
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

if command -v minisign >/dev/null && ! printf '%s' "$YMPT_VERSION" | grep -q '-'; then
    export signed="$base"
    ed25519=
    if (minisign -h 2>&1 || true) | grep -q 'Ed25519 key'; then ed25519=-E; fi
    minisign -G $ed25519 -W -p "$base/pub" -s "$base/key" >/dev/null
    YMPT_MINISIGN_PUBLIC_KEY=$(tail -1 "$base/pub")
    export YMPT_MINISIGN_PUBLIC_KEY
    printf '# ympt %s\n%s  %s\n' "$YMPT_VERSION" "$checksum" "$asset" >"$base/SHA256SUMS"
    minisign -S -s "$base/key" -m "$base/SHA256SUMS"
    sh install.sh
    cmp "$fixture" "$YMPT_INSTALL_DIR/ympt"
    printf 'tamper\n' >>"$base/SHA256SUMS"
    if sh install.sh >"$base/log" 2>&1; then exit 1; fi
fi

# Exercise profile selection in a private home, independent of the CI runner.
test ! -e "$HOME/.bashrc"
unset YMPT_INSTALL_DIR YMPT_MINISIGN_PUBLIC_KEY YMPT_VERSION
# Use a tiny stable fixture for repeated installs via releases/latest/download.
printf '%s\n' '#!/bin/sh' 'echo "ympt 1.0.0"' > "$base/ympt"
COPYFILE_DISABLE=1 tar -czf "$archive" -C "$base" ympt
checksum=$(shasum -a 256 "$archive" | awk '{print $1}')
cat > "$base/ps" <<'STUB'
#!/bin/sh
echo "$caller"
STUB
chmod +x "$base/ps"
export caller=-zsh ZDOTDIR="$HOME/zsh config"
if checksum=bad sh install.sh >"$base/log" 2>&1; then exit 1; fi
test ! -e "$ZDOTDIR/.zshrc"
PATH="$HOME/.local/bin/:$PATH" sh install.sh >"$base/log"
if grep -Fq 'export PATH=' "$base/log"; then exit 1; fi
test ! -e "$ZDOTDIR/.zshrc"
PATH="$HOME/.local/bin-extra:$PATH" sh install.sh >"$base/log"
grep -Fqx 'export PATH="$HOME/.local/bin:$PATH"' "$base/log"
sh install.sh
test "$(grep -c '^# ympt-cli$' "$ZDOTDIR/.zshrc")" = 1
test ! -e "$HOME/.bashrc"
if command -v zsh >/dev/null; then
    zsh -f -c '. "$ZDOTDIR/.zshrc"; . "$ZDOTDIR/.zshrc"; test "$(command -v ympt)" = "$HOME/.local/bin/ympt"'
fi
caller=unknown
printf '# existing' > "$HOME/.bash_login"
sh install.sh
test ! -e "$HOME/.profile"
test "$(head -1 "$HOME/.bash_login")" = '# existing'
bash --noprofile --norc -c '
    before=$PATH
    . "$HOME/.bash_login"
    . "$HOME/.bashrc"
    test "$PATH" = "$HOME/.local/bin:$before" && test "$(command -v ympt)" = "$HOME/.local/bin/ympt"
'
caller=fish sh install.sh >"$base/log"
grep -Fqx 'set -gx PATH "$HOME/.local/bin" $PATH' "$base/log"
grep -q 'set -gx PATH' "$HOME/.config/fish/config.fish"

# The README only runs the installer. Activation is a separate, copyable step.
command_line=$(grep '^ympt_sh=' README.md)
test "$command_line" = "$(grep '^ympt_sh=' README.en.md)"
export caller=bash
bash --noprofile --norc -ec "$command_line" >"$base/log"
grep -Fqx 'export PATH="$HOME/.local/bin:$PATH"' "$base/log"
PATH="$HOME/.local/bin:$PATH" bash --noprofile --norc -ec "$command_line" >"$base/log"
if grep -Fq 'export PATH=' "$base/log"; then exit 1; fi

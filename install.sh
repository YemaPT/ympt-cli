#!/bin/sh
set -eu
umask 077
repo=${YMPT_REPO:-YemaPT/ympt-cli}
dest=${YMPT_INSTALL_DIR:-"$HOME/.local/bin"}
tag=${YMPT_VERSION:-latest}
mirror=${YMPT_MIRROR:-}
case "$(uname -m)" in
    x86_64|amd64) arch=x64 ;;
    arm64|aarch64) arch=arm64 ;;
    *) echo "不支持的架构" >&2; exit 1 ;;
esac
case "$(uname -s)" in
    Linux) target=linux-$arch ;;
    Darwin) target=macos-$arch ;;
    *) echo "请从 GitHub Releases 下载对应平台文件" >&2; exit 1 ;;
esac
case "$mirror" in
    "") ;;
    https://*) mirror=${mirror%/}/ ;;
    *) echo "镜像必须使用 HTTPS" >&2; exit 1 ;;
esac
base="https://github.com/$repo/releases"
if [ "$tag" = latest ]; then base="$base/latest/download"; else base="$base/download/$tag"; fi
if [ "$tag" != latest ]; then
    printf '%s\n' "$tag" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-[a-z0-9.-]+)?$'
fi
name=ympt-$target.tar.gz
mkdir -p "$dest"
work=$(mktemp -d "$dest/.ympt-install.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
fetch() {
    curl --proto '=https' --proto-redir '=https' --connect-timeout 10 --max-time 180 -fsSL "$1" -o "$2"
}
# Explicit prereleases are distributed with GitHub-hosted checksums only.
case "$tag" in *-*) unset YMPT_MINISIGN_PUBLIC_KEY ;; esac
if [ -n "${YMPT_MINISIGN_PUBLIC_KEY:-}" ]; then
    fetch "$mirror$base/SHA256SUMS" "$work/SHA256SUMS"
    fetch "$mirror$base/SHA256SUMS.minisig" "$work/SHA256SUMS.minisig"
    minisign -Vm "$work/SHA256SUMS" -P "$YMPT_MINISIGN_PUBLIC_KEY"
    signed=$(sed -n '1s/^# ympt //p' "$work/SHA256SUMS")
    printf '%s\n' "$signed" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+$'
    if [ "$tag" != latest ]; then test "$tag" = "$signed"; fi
    tag=$signed
    base="https://github.com/$repo/releases/download/$tag"
else
    fetch "$base/SHA256SUMS" "$work/SHA256SUMS"
fi
fetch "$mirror$base/$name" "$work/$name"
(
    cd "$work"
    expected=$(awk -v name="$name" '$2 == name {print $1}' SHA256SUMS)
    case "$expected" in
        *[!a-fA-F0-9]*|"") echo "无效的 SHA-256 摘要" >&2; exit 1 ;;
    esac
    test "${#expected}" -eq 64
    printf '%s  %s\n' "$expected" "$name" > verify
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum -c verify
    else
        shasum -a 256 -c verify
    fi
    # Only stream the selected member to a private path, never unpack archive paths.
    (ulimit -f 131072 && tar -xOzf "$name" ympt) >ympt
    test "$(wc -c <ympt)" -le 67108864
    chmod 755 ympt
    version=$(./ympt --version)
    printf '%s\n' "$version" | grep -Eq '^ympt [0-9]+\.[0-9]+\.[0-9]+(-[a-z0-9.-]+)?$'
    if [ "$tag" != latest ]; then test "$version" = "ympt ${tag#v}"; fi
    printf '%s\n' "$version"
)
mv -f "$work/ympt" "$dest/ympt"
printf '已安装 %s/ympt\n' "$dest"

append_path() {
    profile=$1
    if [ -f "$profile" ] && grep -Fqx "$path_line" "$profile"; then
        return
    fi
    if { [ ! -e "$profile" ] || [ -f "$profile" ]; } &&
        mkdir -p "${profile%/*}" &&
        printf '\n# ympt-cli\n%s\n' "$path_line" >>"$profile"; then
        printf '已将 PATH 配置写入 %s\n' "$profile"
    else
        printf '无法更新 %s，请手动配置 PATH。\n' "$profile" >&2
    fi
}

configure_path() {
    [ -n "${HOME:-}" ] && [ "$dest" = "$HOME/.local/bin" ] || return 0
    case ":${PATH}:" in
        *:"$dest":*|*:"$dest/":*) return 0 ;;
    esac

    # The installer runs under sh. Prefer the calling shell over the login shell.
    parent=$(ps -p "$PPID" -o comm= 2>/dev/null || :)
    shell=${parent##*/}
    case "${shell#-}" in
        bash|zsh|fish|sh|dash|ksh) shell=${shell#-} ;;
        *) shell=${SHELL:-}; shell=${shell##*/} ;;
    esac
    activate='export PATH="$HOME/.local/bin:$PATH"'
    path_line='case ":$PATH:" in *:"$HOME/.local/bin":*|*:"$HOME/.local/bin/":*) ;; *) export PATH="$HOME/.local/bin:$PATH" ;; esac'
    case "$shell" in
        zsh) append_path "${ZDOTDIR:-$HOME}/.zshrc" ;;
        bash)
            append_path "$HOME/.bashrc"
            # Login Bash reads only the first available login file.
            for file in .bash_profile .bash_login .profile; do
                if [ -f "$HOME/$file" ] || [ "$file" = .profile ]; then
                    append_path "$HOME/$file"
                    break
                fi
            done
            ;;
        sh|dash|ksh) append_path "$HOME/.profile" ;;
        fish)
            activate='set -gx PATH "$HOME/.local/bin" $PATH'
            path_line='contains -- "$HOME/.local/bin" $PATH; or set -gx PATH "$HOME/.local/bin" $PATH'
            append_path "${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish"
            ;;
        *) printf '无法确定启动文件，请手动将 %s 加入 PATH。\n' "$dest" >&2; return 0 ;;
    esac
    printf '要在当前终端使用 ympt，请执行：\n%s\n' "$activate"
}
configure_path

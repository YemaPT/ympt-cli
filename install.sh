#!/bin/sh
set -eu
umask 077
repo=${YMPT_REPO:-YemaPT/ympt-cli}
dest=${YMPT_INSTALL_DIR:-"$HOME/.local/bin"}
tag=${YMPT_VERSION:-latest}
mirror=${YMPT_MIRROR:-}
case "$(uname -m)" in
    x86_64|amd64) arch=x86_64 ;;
    arm64|aarch64) arch=aarch64 ;;
    *) echo "不支持的架构" >&2; exit 1 ;;
esac
case "$(uname -s)" in
    Linux) target=$arch-unknown-linux-musl ;;
    Darwin) target=$arch-apple-darwin ;;
    *) echo "请从 GitHub Releases 下载对应平台文件" >&2; exit 1 ;;
esac
case "$mirror" in
    "") ;;
    https://*) mirror=${mirror%/}/ ;;
    *) echo "镜像必须使用 HTTPS" >&2; exit 1 ;;
esac
base="https://github.com/$repo/releases"
if [ "$tag" = latest ]; then base="$base/latest/download"; else base="$base/download/$tag"; fi
name=ympt-$target
mkdir -p "$dest"
work=$(mktemp -d "$dest/.ympt-install.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
fetch() {
    curl --proto '=https' --proto-redir '=https' --connect-timeout 10 --max-time 180 -fsSL "$1" -o "$2"
}
fetch "$base/SHA256SUMS" "$work/SHA256SUMS"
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
    chmod 755 "$name"
    version=$("./$name" --version)
    if [ "$tag" != latest ]; then test "$version" = "ympt ${tag#v}"; fi
    printf '%s\n' "$version"
)
mv -f "$work/$name" "$dest/ympt"
printf '已安装 %s/ympt\n' "$dest"

#!/bin/sh
# Only GitHub-hosted Ubuntu 24.04 runners. Never edit the runner's APT configuration.
set -eu
test "$#" -gt 0
if [ "$(lsb_release -cs)" != noble ]; then
    echo "Expected Ubuntu 24.04 (noble)" >&2
    exit 1
fi
case "$(dpkg --print-architecture)" in
    amd64)
        archive=https://archive.ubuntu.com/ubuntu
        security=https://security.ubuntu.com/ubuntu ;;
    arm64)
        archive=https://ports.ubuntu.com/ubuntu-ports
        security=$archive ;;
    *) echo "Unsupported Ubuntu architecture" >&2; exit 1 ;;
esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
sources="$work/ubuntu.list"
key=/usr/share/keyrings/ubuntu-archive-keyring.gpg
cat >"$sources" <<EOF
deb [signed-by=$key] $archive noble main universe
deb [signed-by=$key] $archive noble-updates main universe
deb [signed-by=$key] $security noble-security main universe
EOF

ubuntu_apt() {
    sudo apt-get -o Dir::Etc::sourcelist="$sources" -o Dir::Etc::sourceparts=- \
        -o APT::Get::List-Cleanup=false -o APT::Update::Error-Mode=any \
        -o Acquire::Retries=3 -o Acquire::https::Timeout=30 "$@"
}

ubuntu_apt update -qq
ubuntu_apt install -y --no-install-recommends "$@"

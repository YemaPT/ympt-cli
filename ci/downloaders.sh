#!/bin/sh
set -eu
sudo apt-get update -qq
sudo apt-get install -y --no-install-recommends qbittorrent-nox transmission-daemon rtorrent deluged deluge-web python3-libtorrent
sudo systemctl stop transmission-daemon deluged deluge-web || true
cat >> "$GITHUB_ENV" <<'ENV'
YMPT_QB=/usr/bin/qbittorrent-nox
YMPT_TRANSMISSION=/usr/bin/transmission-daemon
YMPT_RTORRENT=/usr/bin/rtorrent
YMPT_DELUGE=/usr/bin
ENV

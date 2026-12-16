# ympt-cli

Find matches on YemaPT for completed torrents across qBittorrent, Transmission, Deluge and rTorrent. Preview the plan before adding a task. Cross-seeding keeps the source task in place.

[中文](README.md) · [User guide](https://yemapt.github.io/ympt-cli/en/) · [Releases](https://github.com/YemaPT/ympt-cli/releases) · [Changelog](CHANGELOG.md)

![Dry run using synthetic tasks, with one candidate and no changes to the client](docs/public/terminal.svg)

## Install a preview

Choose a tagged preview from Releases. Follow the installation commands in that release or verify the archive against SHA256SUMS and add the extracted binary to PATH. Until the first stable release, avoid `latest`. Linux and macOS ship x64 and ARM64 tarballs. Windows offers native ARM64 MSVC and x64 MSVC or GNU ZIPs. For Docker, use `ghcr.io/yemapt/ympt-cli:dev` on linux/amd64 or linux/arm64.

## First run

Have your YemaPT API Auth Key and client credentials ready. Skip initialization if you already have a configuration.

```sh
ympt config init
ympt config check
ympt seed --dry-run
```

Dry runs may populate the cache but leave client tasks unchanged. A pending layout needs further verification. After checking ownership and paths, run `ympt seed --mode cross-seed --limit 1` and confirm interactively. Account takeover is disabled by default. Only manage authorized tasks.

- [Clients, remote access and Docker](https://yemapt.github.io/ympt-cli/en/clients.html)
- [Automation, JSON, exit codes and safety](https://yemapt.github.io/ympt-cli/en/automation.html)
- [Contributing and local tests](https://yemapt.github.io/ympt-cli/en/contributing.html)

## Community and security

Ask questions in [Discussions](https://github.com/YemaPT/ympt-cli/discussions) and report bugs via [Issues](https://github.com/YemaPT/ympt-cli/issues/new/choose). Never post credentials, tracking URLs, torrents or raw logs. Report vulnerabilities privately following [SECURITY.md](SECURITY.md).

Licensed under [GPL-3.0-only](LICENSE).

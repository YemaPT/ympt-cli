![ympt-cli](docs/public/logo-128.png)

# ympt-cli

Find matches on YemaPT for completed torrents across qBittorrent, Transmission, Deluge and rTorrent. Preview the plan before adding a task. Cross-seeding keeps the source task in place.

[中文](README.md) · [User guide](https://yemapt.github.io/ympt-cli/en/) · [Releases](https://github.com/YemaPT/ympt-cli/releases) · [Changelog](CHANGELOG.md)

![Dry run using synthetic tasks, with one candidate and no changes to the client](docs/public/terminal.svg)

## One-command preview install

These commands run the GitHub installer for `v0.1.0-dev.7.g7413c9f`. It detects your architecture, checks the archive SHA-256 and executable version, and replaces any existing ympt binary at the destination.

**Linux / macOS**

```sh
ympt_tag=v0.1.0-dev.7.g7413c9f; ympt_sh=$(curl -fsSL --max-time 60 "https://raw.githubusercontent.com/YemaPT/ympt-cli/$ympt_tag/install.sh") && YMPT_VERSION="$ympt_tag" sh -c "$ympt_sh" && export PATH="$HOME/.local/bin:$PATH"
```

**Windows PowerShell**

```powershell
& { $ErrorActionPreference = 'Stop'; $v = 'v0.1.0-dev.7.g7413c9f'; $s = Invoke-RestMethod -TimeoutSec 60 "https://raw.githubusercontent.com/YemaPT/ympt-cli/$v/install.ps1"; & ([scriptblock]::Create($s)) -Version $v; $env:Path = "$HOME\.local\bin;$env:Path" }
```

Run `ympt --version` in the same terminal. Add `.local/bin` under your home directory to PATH for future sessions. See [Releases](https://github.com/YemaPT/ympt-cli/releases) for other versions and manual downloads. For Docker, use `ghcr.io/yemapt/ympt-cli:dev` on linux/amd64 or linux/arm64.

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

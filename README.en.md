![ympt-cli](docs/public/logo-128.png)

# ympt-cli

Find matches on YemaPT for completed torrents across qBittorrent, Transmission, Deluge and rTorrent. Preview the plan before adding a task. Cross-seeding keeps the source task in place.

[中文](README.md) · [User guide](https://yemapt.github.io/ympt-cli/en/) · [Releases](https://github.com/YemaPT/ympt-cli/releases) · [Changelog](CHANGELOG.md)

![Dry run using synthetic tasks, with one candidate and no changes to the client](docs/public/terminal.svg)

## One-command installation

Install the [latest stable release](https://github.com/YemaPT/ympt-cli/releases/latest). The scripts download the matching archive from GitHub and check its SHA-256 and binary version before replacing the installed executable.

**Linux / macOS (Bash / Zsh)**

```sh
ympt_sh=$(curl -fsSL --max-time 60 https://raw.githubusercontent.com/YemaPT/ympt-cli/main/install.sh) && sh -c "$ympt_sh"
```

**Windows PowerShell**

```powershell
& { $ErrorActionPreference = 'Stop'; $s = Invoke-RestMethod -TimeoutSec 60 "https://raw.githubusercontent.com/YemaPT/ympt-cli/main/install.ps1"; & ([scriptblock]::Create($s)) }
```

On Linux and macOS, the installer adds `~/.local/bin` to your shell startup files if needed. If prompted, run the displayed command or open a new terminal. Verify with `ympt --version`. For Docker use `ghcr.io/yemapt/ympt-cli:latest` on linux/amd64 or linux/arm64.

<details>
<summary>Try the dev preview (optional)</summary>

For a fresh install, choose a dev build marked **Pre-release** in [Releases](https://github.com/YemaPT/ympt-cli/releases) and follow its installation instructions. Previews use SHA-256 checksums over GitHub HTTPS without a Minisign signature.

If you already have ympt, check for a newer dev build first. Run the second command only if an update is available.

```sh
ympt upgrade --channel dev --check
ympt upgrade --channel dev
```

For Docker, pull the preview image.

```sh
docker pull ghcr.io/yemapt/ympt-cli:dev
```

To return to stable, run `ympt upgrade --channel stable` or recreate the container with `:latest`.

</details>

## Web management

Run `ympt web --open` and sign in at `http://127.0.0.1:28732` with `admin` / `adminadmin` on a fresh installation. The bundled Chinese UI covers setup, client checks, previews, execution and monitoring. The default listener is `0.0.0.0:28732` (configurable via `-p`, `--listen`, or `YMPT_WEB_LISTEN`). Use a trusted network, change the password immediately under 系统设置 → 管理账号 and keep the port off the public internet. `ympt daemon` starts scheduling together with the Web UI by default (pass `--no-web` for headless mode); existing schedules may execute immediately. See the [Web guide](https://yemapt.github.io/ympt-cli/guide/web.html).

## First run

Have your YemaPT API Auth Key and client credentials ready. Skip initialization if you already have a configuration.

```sh
ympt config init
ympt config check
ympt seed --dry-run
```

Checks and dry runs list only actionable tasks. After execution, the table and JSON `items` show only actions and failures. The summary covers the full scan. Use `--filter all` to include skipped tasks.

Run `ympt seed repair --dry-run` to find incomplete YemaPT tasks with a single matching source from another tracker on the same client. After confirmation, `ympt seed repair` removes the YemaPT task, keeps the files and requests a source recheck. It returns without waiting for verification. Once the source is complete, run `ympt seed` separately to cross-seed again.

Dry runs may populate the cache but leave client tasks unchanged. A pending layout needs further verification. After checking ownership and paths, run `ympt seed --mode cross-seed --limit 1` and confirm interactively. Account takeover is disabled by default. Only manage authorized tasks.

- [Clients, remote access and Docker](https://yemapt.github.io/ympt-cli/en/clients.html)
- [Automation, JSON, exit codes and safety](https://yemapt.github.io/ympt-cli/en/automation.html)
- [Contributing and local tests](https://yemapt.github.io/ympt-cli/en/contributing.html)

## Community and security

Ask questions in [Discussions](https://github.com/YemaPT/ympt-cli/discussions) and report bugs via [Issues](https://github.com/YemaPT/ympt-cli/issues/new/choose). Never post credentials, tracking URLs, torrents or raw logs. Report vulnerabilities privately following [SECURITY.md](SECURITY.md).

Licensed under [GPL-3.0-only](LICENSE).

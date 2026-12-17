# Install ympt and preview your first match

ympt finds completed torrents that match content on YemaPT. It compares piece hashes, checks the source again before adding a task, and leaves cross-site source tasks in place. Account takeover is off by default.

## Install ympt

Choose Latest on [Releases](https://github.com/YemaPT/ympt-cli/releases) for a stable build. To try a preview, use the full tag in that release's instructions. Preview checksums come from GitHub over HTTPS. Stable releases include a Minisign signature.

| OS | x64 | ARM64 |
| --- | --- | --- |
| Linux | linux-x64 | linux-arm64 |
| macOS | macos-x64 | macos-arm64 |
| Windows | windows-x64-msvc or windows-x64-gnu | windows-arm64-msvc |

For a manual install, compare the archive's SHA-256 against the matching line in SHA256SUMS before extracting it. Unix archives use tar.gz. Windows uses ZIP. Add the directory containing ympt to PATH. The PowerShell installer selects native MSVC by default. Only x64 supports `-Toolchain gnu`.

## Connect and review

Get your API Auth Key from your YemaPT account security settings. Enter only the key when prompted. Prepare your download client's Web UI credentials and at least one completed task. Skip initialization if you already have a configuration.

```sh
ympt --version
ympt config init
ympt config check --offline
ympt config check
ympt seed --dry-run
```

![Real dry-run output for three synthetic tasks](/terminal.svg)

The wizard checks the API account. Offline validation checks configuration. Online validation samples completed tasks and can briefly create test links when hard links are configured. A dry run may update the cache, but does not download target torrents from YemaPT or change client tasks.

Checks and dry runs list only actionable tasks. After execution, the table and JSON `items` show only actions and failures. The summary covers the full scan. Use `--filter all` to include skipped tasks.

Run `ympt seed repair --dry-run` to find incomplete YemaPT tasks with a single matching source from another tracker on the same client. After confirmation, `ympt seed repair` removes the YemaPT task, keeps the files and requests a source recheck. It returns without waiting for verification. Once the source is complete, run `ympt seed` separately to cross-seed again.

`cross-seed` indicates a candidate. `incomplete` includes tasks still being checked. `pending` means the target layout is unknown until its metadata is available.

## Try one task

```sh
ympt seed --mode cross-seed --limit 1
```

Use `s` to confirm individually or `q` to leave. Verify the save path, completion and tracker in the client before enabling automation. Leave tasks paused when verification fails.

Run `ympt upgrade --check` for stable releases or `ympt upgrade --channel dev --check` for previews. Review the notes before removing `--check`. Restart a running daemon after upgrading.

# 安装

目前只有预览版。请从 [GitHub Releases](https://github.com/YemaPT/ympt-cli/releases) 选带有 Preview 标记的版本。**同一标签的安装脚本、校验和与压缩包必须配套使用。** 在首个正式版发布前，不带版本号的安装脚本可能返回 404。

## 选择压缩包

| 系统 | x64 | ARM64 |
| --- | --- | --- |
| Linux（musl） | `ympt-linux-x64.tar.gz` | `ympt-linux-arm64.tar.gz` |
| macOS | `ympt-macos-x64.tar.gz` | `ympt-macos-arm64.tar.gz` |
| Windows | `ympt-windows-x64-msvc.zip` 或 `ympt-windows-x64-gnu.zip` | `ympt-windows-arm64-msvc.zip` |

Linux 和 macOS 用 `uname -m` 查看架构。`x86_64` 选 x64，`aarch64` 和 `arm64` 选 ARM64。Windows 默认选择 MSVC。每个包都包含程序、README、许可证、补全脚本和 Man 手册。日常使用无需 Rust 或 Python。

从同一 Release 下载 `SHA256SUMS`，与本地文件摘要逐字核对后再解压。Linux 可用 `sha256sum 文件名`，macOS 用 `shasum -a 256 文件名`，PowerShell 用 `Get-FileHash 文件名 -Algorithm SHA256`。预览版校验和来自 GitHub HTTPS，不能替代独立签名。

## Linux 和 macOS

下面固定一个已发布的预览版作为示例。请在空目录中下载，检查脚本后再运行。也可使用最新 Release 内提供的对应命令。

```sh
tag=v0.1.0-dev.7.g7413c9f
curl -fSL --max-time 60 "https://raw.githubusercontent.com/YemaPT/ympt-cli/$tag/install.sh" -o install.sh
```

```sh
YMPT_VERSION="$tag" sh install.sh
"$HOME/.local/bin/ympt" --version
```

### PATH 与新终端

上面示例中的旧版脚本不会自动配置 PATH。本分支的安装脚本在安装成功后检查 PATH。默认目录 `$HOME/.local/bin` 缺失时，脚本按调用它的 Shell 追加配置，识别失败时参考 `$SHELL`。重复安装不会重复追加。

- Zsh 使用 `.zshrc`，支持已导出的 `ZDOTDIR`。
- Bash 使用 `~/.bashrc`，并按登录顺序选择 `~/.bash_profile`、`~/.bash_login` 或 `~/.profile`。
- Fish 使用 `~/.config/fish/config.fish`，支持 `XDG_CONFIG_HOME`。
- sh、dash 和 ksh 使用 `~/.profile`。

安装脚本无法改变当前终端的环境。若脚本提示配置 PATH，请复制提示中的命令并执行，或打开新终端，再运行 `ympt --version`。

使用 `YMPT_INSTALL_DIR` 改到其他目录时，请自行配置 PATH。`YMPT_MIRROR` 接受 HTTPS 前缀。使用镜像时，预览版校验和仍从 GitHub 直取。

## Windows

在 PowerShell 的空目录中下载脚本并检查。

```powershell
$tag = 'v0.1.0-dev.7.g7413c9f'
Invoke-WebRequest -UseBasicParsing -TimeoutSec 60 "https://raw.githubusercontent.com/YemaPT/ympt-cli/$tag/install.ps1" -OutFile install.ps1 -ErrorAction Stop
```

```powershell
.\install.ps1 -Version $tag
& "$HOME\.local\bin\ympt.exe" --version
```

把 `$HOME\.local\bin` 加入用户 PATH 后即可直接运行 `ympt`。x64 可选 `-Toolchain gnu`。如执行策略不允许运行脚本，改用经校验的 ZIP 手动安装。

## Docker 和源码

NAS 使用 [Docker 部署](../deployment/docker.md)。需要本地编译时请使用 Rust 1.89 或更高版本、Cargo 和平台 C 工具链，在仓库根目录运行 `cargo build --release --locked`。可执行文件位于 `target/release/`。

下一步：[第一次辅种](./getting-started.md) · [升级](./upgrade.md)

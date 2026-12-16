# 安装

在 [GitHub Releases](https://github.com/YemaPT/ympt-cli/releases) 查找标为 Latest 的正式版。只有 Pre-release 时请按下方预览版示例安装。脚本和压缩包应使用同一版本。

## 选择压缩包

| 系统 | x64 | ARM64 |
| --- | --- | --- |
| Linux（musl） | `ympt-linux-x64.tar.gz` | `ympt-linux-arm64.tar.gz` |
| macOS | `ympt-macos-x64.tar.gz` | `ympt-macos-arm64.tar.gz` |
| Windows | `ympt-windows-x64-msvc.zip` 或 `ympt-windows-x64-gnu.zip` | `ympt-windows-arm64-msvc.zip` |

Linux 和 macOS 用 `uname -m` 查看架构。`x86_64` 选 x64，`aarch64` 和 `arm64` 选 ARM64。Windows 默认选择 MSVC。每个包都包含程序、README、许可证、补全脚本和 Man 手册。日常使用无需 Rust 或 Python。

从同一 Release 下载 `SHA256SUMS`，与本地文件摘要逐字核对后再解压。Linux 可用 `sha256sum 文件名`，macOS 用 `shasum -a 256 文件名`，PowerShell 用 `Get-FileHash 文件名 -Algorithm SHA256`。预览版校验和来自 GitHub HTTPS，不能替代独立签名。

## Linux 和 macOS

正式版发布后可使用 [首页的一键安装命令](https://github.com/YemaPT/ympt-cli#一键安装)，或从对应 Release 复制带版本的命令。下方示例固定在已发布的预览版，便于下载后先检查脚本。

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

示例中的旧版安装器需要手动将 `$HOME\.local\bin` 加入 PATH。新版 PowerShell 安装器自动设置当前进程和用户 PATH。`-NoModifyPath` 可禁用该行为。指定 `-InstallDir` 自定义目录时，需同时使用 `-AddToPath` 才会修改 PATH。x64 可选 `-Toolchain gnu`。如果程序被占用，先停止 `ympt daemon` 再安装。执行策略限制脚本时可校验 ZIP 后手动安装。

## Docker 和源码

NAS 使用 [Docker 部署](../deployment/docker.md)。需要本地编译时请使用 Rust 1.89 或更高版本、Cargo 和平台 C 工具链，在仓库根目录运行 `cargo build --release --locked`。可执行文件位于 `target/release/`。

下一步：[第一次辅种](./getting-started.md) · [升级](./upgrade.md)

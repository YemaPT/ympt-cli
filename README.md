![ympt-cli](docs/public/logo-128.png)

# ympt-cli

**用已有文件在 YemaPT 辅种。** 连接一个或多个下载器，按分片匹配已完种的内容。先预演，再确认添加，跨站辅种会保留原任务。

[![main Release](https://github.com/YemaPT/ympt-cli/actions/workflows/release.yml/badge.svg?branch=main)](https://github.com/YemaPT/ympt-cli/actions/workflows/release.yml?query=branch%3Amain)
[![dev CI](https://github.com/YemaPT/ympt-cli/actions/workflows/ci.yml/badge.svg?branch=dev&event=push)](https://github.com/YemaPT/ympt-cli/actions/workflows/ci.yml?query=branch%3Adev)
[![最新稳定版](https://img.shields.io/github/v/release/YemaPT/ympt-cli?label=release)](https://github.com/YemaPT/ympt-cli/releases/latest)
[![下载量](https://img.shields.io/github/downloads/YemaPT/ympt-cli/total)](https://github.com/YemaPT/ympt-cli/releases)
[![Docker GHCR](https://img.shields.io/badge/Docker-GHCR-1669a8?logo=docker&logoColor=white)](https://github.com/orgs/YemaPT/packages/container/package/ympt-cli)
[![Rust 1.89+](https://img.shields.io/badge/Rust-1.89%2B-93431f?logo=rust)](CONTRIBUTING.md)
[![GPL-3.0-only](https://img.shields.io/badge/license-GPL--3.0--only-08705b)](LICENSE)

[使用手册](https://yemapt.github.io/ympt-cli/) · [安装](https://yemapt.github.io/ympt-cli/guide/installation.html) · [Docker](https://yemapt.github.io/ympt-cli/deployment/docker.html) · [常见问题](https://yemapt.github.io/ympt-cli/guide/faq.html) · [更新日志](CHANGELOG.md) · [English](README.en.md)

![使用合成数据运行 ympt seed --dry-run，三项任务中有一项可辅种，未写入下载器](docs/public/terminal.svg)

## 一键安装

以下命令安装 [最新稳定版](https://github.com/YemaPT/ympt-cli/releases/latest)。脚本从 GitHub 下载对应架构的压缩包，核验 SHA-256 和程序版本后替换旧程序。

**Linux / macOS (Bash / Zsh)**

```sh
ympt_sh=$(curl -fsSL --max-time 60 https://raw.githubusercontent.com/YemaPT/ympt-cli/main/install.sh) && sh -c "$ympt_sh"
```

**Windows PowerShell**

```powershell
& { $ErrorActionPreference = 'Stop'; $s = Invoke-RestMethod -TimeoutSec 60 "https://raw.githubusercontent.com/YemaPT/ympt-cli/main/install.ps1"; & ([scriptblock]::Create($s)) }
```

Linux 和 macOS 安装脚本会按需将 `~/.local/bin` 加入 [Shell 启动文件](https://yemapt.github.io/ympt-cli/guide/installation.html)。如有提示，复制提示中的命令在当前终端执行，或打开新终端。运行 `ympt --version` 验证安装。

### 手动安装与 Docker

| 平台 | x64 | ARM64 |
| --- | --- | --- |
| Linux / macOS | tar.gz | tar.gz |
| Windows | MSVC（默认）或 GNU ZIP | MSVC ZIP |
| Docker | linux/amd64 | linux/arm64 |

手动安装请先核对同一 Release 的 `SHA256SUMS`，解压后将程序加入 PATH。PowerShell 安装脚本自动识别架构。Docker 用户可先拉取镜像，再按 [Compose 指南](https://yemapt.github.io/ympt-cli/deployment/docker.html)挂载配置。

```sh
docker pull ghcr.io/yemapt/ympt-cli:latest
```

<details>
<summary>试用 dev 预览版（可选）</summary>

首次试用请在 [Releases](https://github.com/YemaPT/ympt-cli/releases) 选择标有 **Pre-release** 的 dev 版本，复制该页面的安装命令。预览版通过 GitHub HTTPS 校验 SHA-256，不提供 Minisign 签名。

已有 ympt 时，先检查预览版是否比当前版本新。有更新时再执行第二条命令。

```sh
ympt upgrade --channel dev --check
ympt upgrade --channel dev
```

Docker 用户可拉取预览镜像。

```sh
docker pull ghcr.io/yemapt/ympt-cli:dev
```

切回稳定版请运行 `ympt upgrade --channel stable`。容器用户请改回 `:latest` 并重建容器。

</details>

## Web 管理台

运行 `ympt web --open`，打开 `http://127.0.0.1:28732`，首次使用 `admin` / `adminadmin` 登录，可通过向导配置、测试下载器、预演并确认辅种。默认监听 `0.0.0.0:28732`（支持 `-p`、`--listen` 或 `YMPT_WEB_LISTEN`），请在可信网络中立即到「系统设置 → 管理账号」修改密码，切勿直接暴露到公网。运行 `ympt daemon` 会默认同时开启自动巡检和管理台（纯无头巡检请加 `--no-web`），已有配置可能立即执行。见 [Web 管理、NAS 与 Docker 部署](https://yemapt.github.io/ympt-cli/guide/web.html)。

## 第一次使用

准备 YemaPT 个人中心的 API Auth Key、下载器登录信息和至少一个已完成的任务。首次使用时通过向导创建配置，已有配置请跳过第一条命令。

```sh
ympt config init
ympt config check
ympt seed --dry-run
```

检查和预演默认只列出可操作的任务，实际执行后只列出已操作和失败的任务。表格和 JSON 均可加 `--filter all` 查看全部明细。

预演会更新本地缓存，不申请目标种子下载凭证，也不修改下载器。`cross-seed` 表示找到候选，`pending` 表示还要核对目标布局。

确认账号、保存目录和[操作影响](https://yemapt.github.io/ympt-cli/concepts/safety.html)后，尝试一项跨站辅种。输入 `s` 逐项确认，`q` 退出。

```sh
ympt seed --mode cross-seed --limit 1
```

**异号接管默认关闭。** 只操作有权管理的任务。守护进程不会等待人工确认，请先完成手动预演。

## 辅种后进度不足 100%

先用 `ympt seed repair --dry-run` 查找同一下载器中可用的外站原种。用 `ympt seed repair --limit 1` 交互确认一项。命令只移除未完成的本站任务并保留文件，向下载器提交外站原种校验请求后即结束。待原种校验和补下载完成后，需要重新辅种时再运行 `ympt seed`。详见[修复命令](https://yemapt.github.io/ympt-cli/reference/commands.html#修复未完成的辅种)。

## 使用手册

| 我想…… | 从这里开始 |
| --- | --- |
| 连接下载器 | [qBittorrent](https://yemapt.github.io/ympt-cli/clients/qbittorrent.html) · [Transmission](https://yemapt.github.io/ympt-cli/clients/transmission.html) · [Deluge](https://yemapt.github.io/ympt-cli/clients/deluge.html) · [rTorrent](https://yemapt.github.io/ympt-cli/clients/rtorrent.html) |
| 在 NAS 或盒子上运行 | [路径映射](https://yemapt.github.io/ympt-cli/deployment/paths.html) · [SSH、SFTP、WebDAV 与 FTP](https://yemapt.github.io/ympt-cli/deployment/remote.html) |
| 处理不同文件名或账号 | [分片匹配](https://yemapt.github.io/ympt-cli/concepts/matching.html) · [硬链接](https://yemapt.github.io/ympt-cli/advanced.html#硬链接) · [安全接管](https://yemapt.github.io/ympt-cli/features/takeover.html) |
| 自动巡检 | [守护进程](https://yemapt.github.io/ympt-cli/features/daemon.html) · [Webhook 与通知](https://yemapt.github.io/ympt-cli/advanced.html#入站回调) · [缓存管理](https://yemapt.github.io/ympt-cli/features/cache.html) |
| 编写脚本或接入 AI Agent | [配置参考](https://yemapt.github.io/ympt-cli/reference/config.html) · [命令速查](https://yemapt.github.io/ympt-cli/reference/commands.html) · [JSON 与退出码](https://yemapt.github.io/ympt-cli/reference/json.html) |
| 更新已有安装 | [从 yema 迁移](https://yemapt.github.io/ympt-cli/guide/migration.html) · [升级与渠道](https://yemapt.github.io/ympt-cli/guide/upgrade.html) |

## 反馈与贡献

使用问题可在 [Discussions](https://github.com/YemaPT/ympt-cli/discussions) 交流。提交故障或建议请使用 [Issue 模板](https://github.com/YemaPT/ympt-cli/issues/new/choose)。欢迎改进代码、文档和示例，请先阅读[贡献指南](CONTRIBUTING.md)和[验收说明](TESTING.md)。

## 安全与许可

请按[安全策略](SECURITY.md)私下报告漏洞。请勿公开密钥、Tracker 地址、真实种子、完整配置或原始日志。

项目采用 [GPL-3.0-only](LICENSE)。

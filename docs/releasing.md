# 发布 ympt-cli

## 首次推送前

默认发布目标为 `YemaPT/ympt-cli`，Cargo 包名、命令和配置目录仍为 `ympt`、`ympt`、`~/.ympt`。创建 main 分支只跑测试，便于配置发布保护和签名。后续推送程序改动或手动在 main 触发发布时，首个正式版本为 v0.1.0。

1. 在 GitHub 创建仓库，默认分支选 main。启用 Actions，允许发布任务用 GITHUB_TOKEN 写入仓库内容和 Packages。检查标签规则是否允许该任务创建 `v*`。将主分支及工作流变更纳入审核。
2. 先完成下文的仓库保护设置，再添加密钥。手动配置时在 Settings → Environments 新建 `live-test`，Deployment branches and tags 仅选择分支 main。密钥放在此 Environment 内，避免放在仓库级或组织级。启用前检查站点对云主机下载、IP 和客户端版本的要求。
3. 可启用 Immutable Releases。工作流先向草稿上传所有资产，再发布。首次推送 GHCR 后检查软件包可见性，公开下载需将软件包设为 Public。

| Environment Secret | 值 |
|---|---|
| YEMAPT_AUTH_KEY | 专用测试账号的 AuthKey 原值 |
| YEMAPT_TEST_TORRENT_IDS | 逗号分隔的正整数 ID，最多 16 个不同的 ID |
| YEMAPT_EXPECTED_UID | 预期账号数字 ID |

三个值都没有时，发布摘要会记录跳过真实测试。只填一部分、UID 不符、内容超限、下载超时或辅种失败都会阻止发布。不要把凭证放在工作流输入、仓库文件或命令行。第一次可使用 Actions → Release → Run workflow，选择 main 和 test 验证环境。

## 仓库保护与 PR 审核

首次推送前，先确认 [.github/CODEOWNERS](https://github.com/YemaPT/ympt-cli/blob/dev/.github/CODEOWNERS) 里的邮箱已绑定到拥有仓库写权限的 GitHub 账号。所有文件都要求代码所有者审核，包含测试、工作流、依赖和构建脚本。**默认规则没有绕过者。自己的 PR 需要另一位有写权限的代码所有者批准。** 单人维护时，先安排第二位可信审核人并将其账号追加到同一行，再启用这套规则。仅设置 Git 提交邮箱无法取得审核权限。

在公开的 YemaPT/ympt-cli 已有 main 后，用具有仓库管理权限的账号登录 GitHub CLI。从可信的 main 检出目录执行。请勿在未审核的 PR 代码目录中运行管理脚本。

```sh
# 只读检查，未满足条件时返回非零
python3 ci/github_security.py
# 设置 Actions 权限，创建缺少的环境和规则集，再读回验证
python3 ci/github_security.py --apply
```

工具只操作 github.com 上指定的公开仓库，不读取或写入密钥。已存在的同名环境或规则与目标不一致时需要人工核对。组织策略可能限制仓库管理员修改设置。也可以按下表在网页上手动配置。

| 设置位置 | 目标 |
|---|---|
| Actions → General | 外部贡献者的 Fork PR 均需批准才运行工作流。默认令牌只读，禁止 Actions 自行批准 PR |
| Environments → live-test | 仅允许 main 分支，不能加入标签、其他分支或 PR 引用。仅在这里设置三项 Environment Secrets |
| Rules → Rulesets | 使用 [ympt-main 规则](https://github.com/YemaPT/ympt-cli/blob/dev/.github/main-ruleset.json)。禁止强推和删除，要求 PR、代码所有者审核、最新推送由他人批准、解决全部讨论和更新到最新 main |
| Required status checks | 选择来自 GitHub Actions 的 `ympt-ci-required`。文档、安全检查、三系统测试矩阵和 Docker 测试都必须成功 |

批准外部工作流运行和批准合并是两个独立操作。Fork PR 不接收真实账号密钥。普通 CI 没有引用 live-test。合并到 main 后，代码可能在真实测试中运行，审核时特别留意网络请求、日志、依赖变化和上传产物。真实测试默认不另设人工批准，以便主干自动发布。配置凭据后若 GitHub 未标记 main 为受保护分支，工作流在执行真实测试前失败。该标记只能判断是否存在保护，具体规则需用上述命令核对。

## CI 安装与发布测试

普通 CI 和发布工作流共用测试矩阵。Cargo 编译前，四种运行器用临时程序测试带公钥的预览安装路径。Linux 还会用临时密钥和模拟的 GitHub、Docker 命令测试正式版签名、预览版发布和失败中止。编译后保留真实 CLI 安装测试。测试失败、取消或跳过都会阻止发布。

Ubuntu 24.04 运行器通过 `ci/apt-install.sh` 临时指定官方软件源和 Ubuntu 签名密钥。更新和安装都隔离其他源，不修改系统源文件。下载超时 30 秒，瞬时故障最多重试 3 次。索引更新失败立即中止，不使用旧索引继续安装。切换 Ubuntu 发行版时要同步检查源和测试。

## 安全检查

三项检查分别运行在独立的只读任务中，工具下载版本与 SHA-256 固定在 [ci/security.sh](https://github.com/YemaPT/ympt-cli/blob/dev/ci/security.sh)。本地已有对应工具时可以运行以下命令。

```sh
USE_LOCAL_TOOLS=1 bash ci/security.sh gitleaks
USE_LOCAL_TOOLS=1 bash ci/security.sh cargo-audit
USE_LOCAL_TOOLS=1 bash ci/security.sh actionlint
```

- Gitleaks 扫描当前提交的完整祖先历史及合并差异，包括已删除文件。启用默认规则和 YemaPT AuthKey 专用规则，输出脱敏。发现真实凭据应先撤销和轮换，再清理历史。
- cargo audit 根据 RustSec 最新公告检查 Cargo.lock。已知漏洞阻止发布，停止维护等提示保留在日志中。没有忽略任何漏洞编号。
- Actionlint 检查两个工作流。1.7.12 暂不认识并发队列字段，脚本先单独确认发布工作流存在精确的 `queue: max`，再将去掉该行的内容交给 Actionlint，其他诊断正常阻断。

## 文档站部署

预览期站点从 dev 发布。README、站点源码或构建配置变化时运行 Pages 工作流。GitHub Pages 的 Source 选择 GitHub Actions。构建任务只读仓库，部署任务仅上传静态文件，不使用站点凭据。项目路径是 /ympt-cli/。修改文档不生成 CLI 标签。

## 触发规则

| 操作 | 结果 |
|---|---|
| PR 或普通分支 push | 运行 CI，含四下载器、12 种 Docker 部署的普通与硬链接两组测试及模拟账号验收 |
| main 仅修改根目录 Markdown、RST 、docs 下的文档与常见图片或 Issue 与 PR 模板 | CI 照常执行，跳过真实下载和发版 |
| main 其他 push | 完整测试后自动发布，首次 v0.1.0，以后取最高稳定标签的 Patch 加一 |
| Run workflow 选择 main | patch、minor、major 或 custom，custom 要填更高的稳定版本号。已有正式标签的提交跳过重复 Patch，明确选择 minor、major、custom 可为同一提交发布更高版本 |
| Run workflow 选择非 main 分支 | 使用下一个候选 Patch 发布预览版，跳过真实账号，忽略版本递增类型 |
| Run workflow 选择 test | 只测试，main 可运行真实验收，不创建标签 |

手动选择 minor 或 major 会基于当时的最高稳定标签计算版本。避免重复点击，若某个作业失败，请使用原工作流的重试入口。

预览标签如 `v0.1.4-feature-rss.128.ga8f32bc`。其中 `feature/rss` 规范化为 `feature-rss`，128 来自 Release 工作流运行序号，末尾为短提交号。分支名会转小写，非字母数字序列变为连字符。避免创建规范化后相同的分支名。过长、空白、纯数字及保留渠道名会附加摘要，实际渠道见 plan 日志。

## 测试和发布顺序

- CI 运行 Rust、CLI、安装器、远程协议、交互、性能、版本规划、模拟发布和容器测试。普通测试使用合成数据，无需私人种子。
- 仅 main 真实验收任务使用 GitHub Hosted Runner 和 live-test。先检查身份与全部元数据，再下载。总内容上限 64 MiB，每份最多等待 300 秒。Transmission 下载一次，临时目录内复用数据。ID 依次分配给 qBittorrent、Transmission、Deluge、rTorrent，不足四个会循环使用。保留私有标记，模拟源指向回环地址，真实目标暂停添加。可能产生站点下载记录。临时文件不会上传或缓存。
- 发布运行串行排队。构建只在临时工作区内同步 Cargo.toml 与 Cargo.lock 的版本，仓库中的基准版本不随发版提交。要从标签源码复现该版本，先执行 `python3 ci/version.py 0.1.4`（替换为对应版本，去掉 v），再执行 `cargo build --locked --release`。
- 确认七个二进制文件的版本、帮助及离线配置可用。Linux 另测安装与镜像。`ci/package.py` 将程序、说明、许可证、补全和手册打成四个 tar.gz 和三个 ZIP，生成 SHA256SUMS。文件名按系统和架构命名，例如 `ympt-linux-arm64.tar.gz` 和 `ympt-windows-arm64-msvc.zip`。Windows ARM64 在原生运行器上验证 PE 架构和安装脚本，仅提供 MSVC。
- `ci/release_notes.py` 优先取 `CHANGELOG.md` 的对应版本章节，缺失时使用“尚未发布”。预览版从最近可达的同渠道标签开始比较，找不到则回退到正式标签。正式版只与正式标签比较。页面列出最近 30 个非合并提交和完整变更链接。推送 amd64、arm64 镜像后发布 GitHub Release，自动产生标签。
- 稳定镜像包含完整版本、主次版本、主版本和 latest。预览镜像只更新对应完整版本和分支渠道。Docker 用户需要重新拉取镜像。
- 如构建或上传失败，在原运行里选择 Re-run failed jobs。只允许续传同一提交的草稿，不覆盖已发布资产。若上次失败遗留同版本的其他提交草稿，先核对并处理该草稿。GHCR 和 GitHub Release 分两步更新，最终发布失败时需检查镜像标签。

## 本地演练

使用 Python 3.11 以上运行 `python3 ci/test_version.py`。在 Linux 上运行 `bash ci/test_publish.sh` 使用临时 gh 和 docker 替身测试发布顺序，不访问外部仓库。安装四款下载器和 python3-libtorrent 后，按 TESTING.md 指定下载器环境变量，运行 `python3 tests/live_offline.py -v` 验证完整账号测试流程。真实入口为 `tests/prepare_live.py`，仅在明确配置三个环境变量后访问站点。

## 发布签名

1. 从可信环境离线生成独立 Minisign 密钥对。CLI 验证器使用 Ed25519。Minisign 2.x 用 `minisign -G -E -W`，旧版用 `minisign -G -W`，两者都生成无口令格式，私钥明文具有完整签名能力，应离线备份并限制访问。不要把私钥存进仓库、普通 Actions Secrets、开发分支或日志。
2. 仓库变量 `YMPT_MINISIGN_PUBLIC_KEY` 放公钥文件第二行。Environment `release-signing` 仅允许受保护的 main 分支，Secret `YMPT_MINISIGN_PRIVATE_KEY` 放完整多行私钥。`ci/github_security.py` 会检查或初始化此环境及 live-test 的分支限制。preview 环境不存放任何密钥。建议对签名环境额外要求人工审核。
3. 正式发布的二进制内置公钥。启用签名后，main 缺私钥、分支未保护、签名不匹配均阻止发布。`SHA256SUMS` 首行为 `# ympt vX.Y.Z`，签名覆盖版本和七个平台压缩包的摘要。另附 `SHA256SUMS.minisig`。预览版不使用正式签名密钥。显式指定预览标签或跟踪 dev 时，安装脚本和 CLI 均直接从 GitHub HTTPS 获取 SHA256SUMS，校验后再安装。未配置密钥的仓库仍使用原始 GitHub 摘要校验。
4. 公钥需通过独立可信渠道分发。安装脚本支持环境变量 `YMPT_MINISIGN_PUBLIC_KEY`，签名模式依赖本机 minisign。CLI 有内置验证器，未内置公钥时可配置 `upgrade.public_key`。正式版签名验证失败不会退回无签名下载。`upgrade.proxy` 单独控制升级流量。镜像应支持 GitHub 的 latest/download 和 download/vX.Y.Z 路径。降级需显式 `--force`，切换预览渠道除外。
5. 换钥前用旧钥签发过渡版本并在该版本编入新公钥。当前自动发布任务要求同一把公钥验签，需要为过渡版本单独审核构建和签名流程。密钥泄露时立即停发、撤销并通过独立渠道公布新公钥，提示用户手工重装。镜像仍可隐藏最新版本，首次安装请独立核对版本。

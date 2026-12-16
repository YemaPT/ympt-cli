# 发布 ympt-cli

## 首次推送前

默认发布目标为 `YemaPT/ympt-cli`，Cargo 包名、命令和配置目录仍为 `ympt`、`ympt`、`~/.ympt`。首次推送含程序代码的 main 会尝试发布 v0.1.0。只想先验证时，可以先禁用发布工作流，或者先推送开发分支运行 CI。

1. 在 GitHub 创建仓库，默认分支选 main。启用 Actions，允许发布任务用 GITHUB_TOKEN 写入仓库内容和 Packages。检查标签规则是否允许该任务创建 `v*`。将主分支及工作流变更纳入审核。
2. 在 Settings → Environments 新建 `live-test`，Deployment branches and tags 仅选择分支 main。密钥放在此 Environment 内，避免放在仓库级或组织级。启用前检查站点对云主机下载、IP 和客户端版本的要求。
3. 可启用 Immutable Releases。工作流先向草稿上传所有资产，再发布。首次推送 GHCR 后检查软件包可见性，公开下载需将软件包设为 Public。

| Environment Secret | 值 |
|---|---|
| YEMAPT_AUTH_KEY | 专用测试账号的 AuthKey 原值 |
| YEMAPT_TEST_TORRENT_IDS | 逗号分隔的正整数 ID，最多 16 个不同的 ID |
| YEMAPT_EXPECTED_UID | 预期账号数字 ID |

三个值都没有时，发布摘要会记录跳过真实测试。只填一部分、UID 不符、内容超限、下载超时或辅种失败都会阻止发布。不要把凭证放在工作流输入、仓库文件或命令行。第一次可使用 Actions → Release → Run workflow，选择 main 和 test 验证环境。

## 触发规则

| 操作 | 结果 |
|---|---|
| PR 或普通分支 push | 运行 CI，含四下载器、12 种 Docker 部署及模拟账号验收 |
| main 仅修改根目录 Markdown、RST 或 docs 下的文档与常见图片 | CI 照常执行，跳过真实下载和发版 |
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
- 确认六个二进制文件的版本、帮助及离线配置可用。Linux 另测安装与镜像。生成 SHA256SUMS 和发布说明。推送 amd64、arm64 镜像后发布 GitHub Release，自动产生标签。
- 稳定镜像包含完整版本、主次版本、主版本和 latest。预览镜像只更新对应完整版本和分支渠道。Docker 用户需要重新拉取镜像。
- 如构建或上传失败，在原运行里选择 Re-run failed jobs。只允许续传同一提交的草稿，不覆盖已发布资产。若上次失败遗留同版本的其他提交草稿，先核对并处理该草稿。GHCR 和 GitHub Release 分两步更新，最终发布失败时需检查镜像标签。

## 本地演练

使用 Python 3.11 以上运行 `python3 ci/test_version.py`。在 Linux 上运行 `bash ci/test_publish.sh` 使用临时 gh 和 docker 替身测试发布顺序，不访问外部仓库。安装四款下载器和 python3-libtorrent 后，按 TESTING.md 指定下载器环境变量，运行 `python3 tests/live_offline.py -v` 验证完整账号测试流程。真实入口为 `tests/prepare_live.py`，仅在明确配置三个环境变量后访问站点。

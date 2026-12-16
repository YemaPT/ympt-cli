# ympt-cli

YemaPT 辅种命令行工具。扫描 qBittorrent、Transmission、Deluge 或 rTorrent 中的完种任务，按分片内容批量查重。跨站辅种保留外站任务。账号切换仅适用于你有权管理的任务。

## 快速开始

安装脚本默认下载最新正式版。首个正式版发布前，请打开 [Releases](https://github.com/YemaPT/ympt-cli/releases)，按最新预览版说明指定完整标签安装，避免默认的 `latest` 地址返回 404。预览版从 GitHub HTTPS 获取校验和。旧版 `dev.3` 用户请按新版说明覆盖安装一次，此后可使用 `ympt upgrade`。

PowerShell 自动识别 Windows ARM64 和 x64，默认使用对应的 MSVC ZIP。x64 也可传 `-Toolchain gnu` 选择 GNU ZIP。在可信的仓库副本中执行 `.\install.ps1`，默认安装到 `$HOME\.local\bin`。Linux 和 macOS 可使用 `sh install.sh`。首次安装建议从独立可信渠道确认公钥，设置 `YMPT_MINISIGN_PUBLIC_KEY` 并安装 minisign。安装脚本本身也需要从可信来源获取。


本地编译需要 Rust 1.89 或更新版本、Cargo 和平台 C 工具链。SQLite 随二进制编译。日常运行不需要 Python、OpenSSL 或外部数据库。

```sh
cargo build --release --locked
./target/release/ympt --version
cargo install --locked --path .
ympt config init
ympt config check
ympt seed --dry-run
ympt seed --mode cross-seed --limit 1 -y
```

向导会验证 AuthKey 和下载器，绑定实际账号 ID。也可以用 `ympt config init --template` 写出[入门模板](examples/config.yaml)，填写 `~/.ympt/config.yaml` 或设置 `YEMAPT_AUTH_KEY` 和 `QB_NAS_PASSWORD`。密钥来自 YemaPT 的个人中心 → 安全设置 → API Auth Key。只填写原值，去掉 Bearer 和网页 Cookie。

**默认关闭异号接管。** 旧配置中显式写入的 `enable_takeover: true` 会继续生效。 共享下载器首次执行前，请核对 `expected_user_id`、`only_takeover_users` 和 `ignore_foreign_users`。守护进程按配置自动执行，没有交互确认。

| 命令 | 用途 |
| --- | --- |
| `ympt config` | 显示配置、数据库和日志路径及脱敏生效配置。`--reveal` 显示敏感值 |
| `ympt config init --template --full -o full.yaml` | 输出带中文注释的[完整配置](examples/full.yaml)，包含示例地址和局部覆盖 |
| `ympt config init --from-legacy ~/.yema` | 转换旧版 setting.json，合并 infoPieces.cache 和 qb_torrent.cache 的有效分片记录，保留旧目录 |
| `ympt config check --offline` | 检查 YAML、字段、类型、枚举、单位和范围 |
| `ympt config check --client qb-nas` | 额外实测账号、站点查询、下载器、读写权限及最多三条完种样本 |
| `ympt seed check --filter actionable` | 只读盘点，也支持 all、cross-seed、takeover、seeding、unindexed、mismatch、incomplete |
| `ympt seed -n --tracker mteam` | 预演。只读客户端下载器状态和元数据，查询收录情况 |
| `ympt seed --mode takeover -y` | 仅处理符合保护策略的异号任务 |
| `ympt cache links` | 只读盘点所有已启用下载器均未报告的硬链接候选目录 |
| `ympt cache` | 查看三级缓存、条目过期统计、数据库体积和历史记录数 |
| `ympt cache clear` | 删除过期及长期未见记录、按容量淘汰并执行 VACUUM |
| `ympt cache clear --pt-miss` | 仅清理未收录记录。`--pt` 清理所有站点查询，`--all` 清理三级缓存，均保留历史 |
| `ympt daemon --once-now` | 前台常驻，立即运行一次已启用任务，随后按配置调度 |
| `ympt completions bash` | 输出补全脚本，支持 bash、zsh、fish、powershell 和 elvish |
| `ympt man` | 输出可保存为 ympt.1 的手册 |
| `ympt upgrade --check` | 检查版本并尝试获取更新说明，不修改可执行文件。已签名正式版仅用 GitHub API 补充同标签说明，获取失败时 `notes` 为空 |

## 预演、归属和文件安全

1. 按客户端和 `pieces_hash` 分组，跨实例去重后每批最多查询 100 个哈希。分片摘要为 `SHA1(十进制字节长度 + ":" + 原始 info.pieces)`，info hash 取自原始 Bencode 字典片段。混合种使用 v1 分片。纯 v2 任务归为 `unsupported_v2`，不影响同批任务。每个 HTTP 响应或种子文件上限 64 MiB。
2. 本号已做种时跳过整组。无法辨认的本站 UID、受保护账号、混合 Tracker 和多个异号冲突会阻止自动接管。来源筛选不会隐藏同组内的保护信息。`--info-hash` 只处理指定任务。开启本地分片缓存时，回调会按分片索引找出已知同源哈希，再向当前下载器核对是否存在及 Tracker 归属。已做种时跳过重复申请下载凭证，未指定的任务只读。缓存为空或关闭时，正式添加前仍会复查目标哈希。
3. `seed check` 和 `--dry-run` 不申请下载凭证，不从站点下载种子，不更改下载器。两者允许更新本地缓存。预演仅使用本地缓存判断目标布局，缓存缺失时显示 `pending`。正式执行时校验并缓存目标布局，后续对同一 ID 可报告 `matched` 或 `mismatch`。
4. 写入前校验 Bencode、分片长度、数量、摘要、Tracker 用户和种子 ID，并重新读取源任务状态及真实文件树。源任务不完整、校验中、异常或目录改变时不注入。`only_completed: false` 只扩大盘点范围。`skip_checking: always` 仍受完种和布局门禁约束。
5. 布局不同可选择 `skip`、`recheck_paused` 或 `auto_rename`。另可配置四款客户端通用的 [`link_dir` 硬链接](docs/advanced.md)。内置改名仅在 qBittorrent 上使用，先暂停添加，再改目录或文件名并重校验。如果未及时确认完整，保留暂停状态，需核验后手动恢复。其他客户端按暂停校验处理。
6. 同哈希接管原地更新 Tracker。rTorrent 先插入并确认新地址生效，再禁用旧地址。默认 `update_tracker` 遇到不同哈希会保留旧任务。显式选择 `replace` 时，暂停添加新任务并请求客户端校验。核对新旧任务的完种状态、目录、文件和 Tracker 后，若 `add_paused: false`，还会启动新任务并确认进入做种或排队状态，最后才移除旧任务且保留文件。`seed.policy.replace_verify_timeout` 默认 5 分钟，最大 24 小时，大文件可调长。校验尚未完成或响应不确定时，两项任务可能同时保留。核实后手动处理，避免重复删除。

```yaml
yemapt:
  auth_key_file: /run/secrets/yemapt
  expected_user_id: 2048
seed:
  policy:
    enable_takeover: true
    takeover_mode: update_tracker
    only_takeover_users: ["1024"]
    ignore_foreign_users: ["1088"]
    takeover_extra_tags: [takeover]
    max_add_per_run: 20
    add_interval: 500ms
```

上面是局部示例，需要另配 `clients`。同一用户同时出现在两份名单时保护优先。

## 多实例与远程文件

客户端使用唯一 `id`。将差异写入 `clients[].seed.filter` 或 `clients[].seed.policy`。列表整体覆盖，标量逐项覆盖。默认值见 [defaults.yaml](src/defaults.yaml)。全局 `--home` 优先于 `YMPT_HOME`，默认 `~/.ympt`。用 `-c` 单独指定配置文件。配置支持 `${VAR}` 和 `${VAR:-fallback}`，解析后再对字符串插值。环境覆盖形如 `YMPT__YEMAPT__AUTH_KEY`、`YMPT__CLIENTS__0__PASSWORD` 和 `YMPT__CACHE__PATH`，优先级高于文件。命令行的 `--category`、`--up-limit`、`--no-cache` 优先级最高。

| 客户端 | 元数据来源 | 写入特点 |
| --- | --- | --- |
| qBittorrent 4/5 | WebAPI pieceHashes，失败后尝试 export，可配置本地 BT_backup | 分类、标签、上下行 B/s、分享率和时长限制。默认关闭 Auto TMM。按 WebAPI 版本区分 paused 和 stopped |
| Transmission 3/4 | RPC torrentFile，可映射容器路径 | 自动协商 409。分类和标签合并到 labels，先暂停设置单种限速、优先级、分享率和空闲时间，再按策略启动。4.x 可配 group。始终由客户端校验 |
| Deluge 2 | state 目录内小写哈希文件 | WebUI JSON-RPC，断开时连接第一个已配置 daemon。Label 插件只支持单标签，优先采用小写类目，无类目时拼接标签。支持 seed_mode、KiB/s、分享率和 remove_at_ratio |
| rTorrent / ruTorrent | loaded_file、tied_to_file 或 session 目录内大写哈希文件 | HTTP XML-RPC、scgi://host:port 或 unix:///path。custom1、custom tags、预定义 throttle 和 ratio_group 自定义字段。仅可实测数据文件大小及 mtime 时写入 libtorrent_resume。需配置对应客户端规则才能执行自定义限速和分享率策略 |

不同客户端只应用其协议支持的参数。下载器保存目录始终用客户端看到的路径。`data_path_mappings` 用于本机核对数据，`torrent_source.path_mappings` 只用于读取种子元数据，按最长目录前缀匹配。配置 `root` 时可直接指定挂载后的种子目录。远程模式支持 `webdav`、`ftp`、显式 TLS 的 `ftps`、`sftp` 和 `ssh`。FTP 是明文协议。SSH 使用密码或 `private_key_path`，主机公钥必须预先在 `known_hosts`（默认 ~/.ssh/known_hosts）中。WebDAV 和 FTPS 可用 `ca_file` 指定 PEM 根证书。SSH 模式只执行带路径转义的只读 cat 命令。

### Docker 部署时如何填写地址和路径

以 Transmission 为例，`url` 必须能从 **运行 ympt 的环境** 访问。下表中宿主机发布端口假设为 19091，下载器容器的内部端口为 9091。

| 下载器 | ympt | 客户端 url 示例 | 种子文件怎么读 |
|---|---|---|---|
| 容器 | 宿主机 | `http://127.0.0.1:19091` | 下载器发布 `127.0.0.1:19091:9091`，将容器内种子路径映射到宿主机实际目录 |
| 宿主机 | 容器 | `http://127.0.0.1:9091` | Linux 下 ympt 使用 `--network host`，将宿主机种子目录只读挂载到 ympt |
| 容器 | 另一个容器 | `http://downloader:9091` | 加入同一个自定义网络，使用服务名和内部端口。把下载器的种子目录只读挂载到 ympt，无需发布 RPC 端口 |

普通桥接网络中的 `127.0.0.1` 指向容器自身。双容器部署时，确认下载器允许来自 ympt 的连接，并将所用服务名加入 Transmission 的 RPC 主机白名单。保留 RPC 认证。qBittorrent 使用 WebAPI 导出时无需共享种子目录。

Deluge 可将下载器的 `state` 目录只读挂载到 ympt，rTorrent 对应的是 `session` 目录。在各自的 `torrent_source.root` 填写 ympt 看到的挂载路径。rTorrent 的 SCGI 端口只应对可信调用方开放。四款下载器的三种部署均有[实测记录与复测命令](TESTING.md)。

### 在 Docker 中读取 Transmission 的种子

先看 Transmission RPC 返回的 `torrentFile`。假设其目录是 `/config/Torrents`，同一目录只读挂载到 ympt 容器的 `/mnt/种子 files`，在对应客户端下填写以下配置。

```yaml
torrent_source:
  mode: local
  path_mappings:
    - from: /config/Torrents
      to: "/mnt/种子 files"
```

`from` 要逐字匹配下载器返回的目录，包括大小写。实测 macOS 上能打开的 `torrents` 无法匹配 RPC 返回的 `Torrents`。请在 ympt 容器内运行 `ympt config check --client tr` 和 `ympt seed check --client tr --no-cache`，将 `tr` 换成实际客户端 ID。配置正确后，Transmission 可以直接在自己的保存目录中复检，ympt 容器无需挂载下载内容。

## 自动化和输出

```sh
ympt --json seed check --client qb-nas,tr-docker --filter takeover
ympt seed -y --client qb-nas --info-hash "%I" --quiet
ympt seed --refresh --limit 10 --mode cross-seed -y --json
```

全局 `--json` 输出单个 JSON 对象。种子命令也接受 `-o json`，结果含 `summary` 和 `items`。守护模式每轮输出一行 JSON。普通结果写 stdout，日志、提示和错误写 stderr。`--quiet` 关闭普通文本和非错误终端日志，显式 JSON 结果仍保留。非交互写操作需要 `-y`。退出码 0 表示成功或无候选，1 表示运行失败，2 表示参数或配置有误，3 表示存在客户端或单种失败。不要仅凭进程成功启动判断是否添加成功，检查 `items[].result`。

`--refresh` 绕过全部站点查询缓存，保留本地分片。只刷新未收录项可先运行 `ympt cache clear --pt-miss`。SQLite 使用 WAL，最近 500 次摘要保存在 seed_run_history。日志按日写入 logs，默认保留 14 份。敏感头和未知响应体采用遮蔽摘要，避免调试信息带出凭据或种子字节。

## 容器和发布

```sh
docker compose up -d --build
docker compose logs -f ympt
docker compose exec ympt ympt config check
docker compose exec ympt ympt seed --dry-run
```

拿到离线镜像时可以跳过编译和拉取。下面以 Linux ARM64 为例，x86_64 主机将两处 arm64 换为 amd64。

```sh
docker load -i dist/ympt-arm64.tar
mkdir -p ympt-data
export YMPT_IMAGE=ympt:0.1.0-arm64
export YMPT_USER="$(id -u):$(id -g)"
docker compose up -d --no-build --pull never
```

镜像包含可写临时目录和时区数据，Compose 默认使用 UTC，可设置 `TZ=Asia/Shanghai`。只读根文件系统运行时请加 `--tmpfs /tmp:rw,mode=1777`。SSH 公钥文件可只读挂载到 `/run/ssh/known_hosts` 并将 `torrent_source.known_hosts` 指向该路径。

空目录首次启动会写入入门模板并待机。配置文件权限为 0600。Compose 默认以容器内 root 运行，Linux 上建议预先创建可写的 ympt-data 目录并按上例指定宿主机用户，这样普通用户也能编辑模板。编辑宿主机 `./ympt-data/config.yaml`，确保 URL 从容器内可达。保存触发在线检查，失败会显示 unhealthy 并保留上次有效配置。支持 SIGHUP 重读，SIGINT / SIGTERM 等待当前注入步骤结束。出站通知默认只在变更或失败时发送。详见[通知和入站回调](docs/advanced.md)。程序使用 PID 文件锁和单次写入锁。容器内升级请重新构建或拉取镜像。

## 安装与升级

仓库名为 [YemaPT/ympt-cli](https://github.com/YemaPT/ympt-cli)，命令仍为 `ympt`。可从 [Releases](https://github.com/YemaPT/ympt-cli/releases) 下载 Linux musl、macOS 的 `.tar.gz` 或 Windows 的 `.zip`。先用 `SHA256SUMS` 校验压缩包，解压后使用 `ympt` 或 `ympt.exe`。每个包都含 README、许可证、四种 Shell 补全和 Man 手册。也可以在 Linux 和 macOS 运行 `sh install.sh` 安装至 `~/.local/bin`。可用 `YMPT_VERSION`、`YMPT_INSTALL_DIR`、`YMPT_MIRROR` 定制安装。

```sh
ympt upgrade --check
ympt upgrade --channel dev --check
ympt upgrade --channel feature-rss
ympt upgrade --channel stable
ympt upgrade --version v0.1.0 -y
```

默认使用正式版。可在配置中写入 `upgrade.channel: dev` 跟踪某一预览渠道，命令行的 `--channel` 仅对当前调用生效。显式切回 stable 可从预览版回退到最近的正式版。旧配置的 `allow_prerelease: true` 仍可用于跨渠道选择最高版本，设置渠道后以渠道为准。分支查询最多检查最近 1000 个发布。正式版有可信公钥时，先验证 Minisign 签名，再校验文件 SHA-256 和候选程序版本，镜像可覆盖全部下载。无公钥或选择预览渠道时仍从 GitHub 直取校验和。详见[签名与换钥](docs/releasing.md#发布签名)。

`main` 上的程序变更通过测试后自动发布正式版，纯文档更新跳过发版。其他分支通过 GitHub Actions 手动发布预览版。容器用户拉取 `ghcr.io/yemapt/ympt-cli:latest` 或对应分支渠道镜像，并重新创建容器。

提交 PR 时会触发三平台常规测试、Docker 测试、密钥扫描、Rust 依赖审计和工作流检查。外部贡献者可能需要等待维护者批准运行。普通 PR 测试使用模拟账号，无需提供野马密钥。

详细操作见 [发布与密钥配置](docs/releasing.md) 和 [验收说明](TESTING.md)。

## 许可

项目使用 [GNU GPL v3.0](LICENSE)（GPL-3.0-only）。

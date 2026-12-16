# ympt 验收与复测

所有命令从仓库根目录运行。日常使用只需 ympt 可执行文件。开发需要稳定版 Rust 和系统 C 编译工具。Python 3.12 及以上用于 CLI 黑盒测试。

## 运行基础测试

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
export YMPT_BIN=target/release/ympt
python3 tests/integration.py -v
python3 tests/benchmark.py
sh tests/install.sh
```

未指定 `YMPT_BIN` 时默认使用 `target/debug/ympt`，Windows 自动添加 .exe。基础测试创建临时目录、假密钥、HTTP 回环服务和 SQLite 库。每次重新启动二进制，断言退出码、stdout 的 JSON 及 stderr 脱敏。它不依赖个人下载器或站点账号。

- Rust 测试覆盖命令定义、分片摘要、Bencode 结构与路径、归属、布局、配置、缓存淘汰和升级。Unix 升级测试在临时目录内运行测试程序的副本，验证错误摘要、错误版本与成功替换。
- 集成测试覆盖配置合并、环境变量、密钥文件、迁移、三层缓存、101 个哈希分批、回调、账号保护、部分失败、超时重试、失效 ID、只读预演、布局不匹配、接管、退出码和信号。四个真实客户端用例需要下方环境变量，Unix 信号测试在 Windows 上自动跳过。
- 性能用例预填 10,000 条完种任务的三级缓存，站点结果均为未收录。断言只读取一次任务列表，没有逐条读取分片、Tracker、文件树或重新查询收录。计时包含 CLI 启动和模拟服务响应，不含预填数据库。
- 设置 `YMPT_TEST_LINKS=1` 重新运行两套 Docker 测试，会更换目标文件名并核对源和目标共享同一 inode。CI 对 12 种部署分别验证原布局和硬链接。镜像冒烟测试还会验证普通用户、上海时区和 50 万条缓存淘汰。
- 安装测试使用本地 curl 替身，验证镜像 URL、原始来源摘要、安装结果，以及摘要格式错误或内容不匹配时保留旧文件。

## 真实下载器

将以下变量设为本机相应的程序路径后重新运行 `python3 tests/integration.py -v`。可以只设一个。每个用例启动独立进程、临时配置和合成数据，测试结束后关闭。建议在隔离的测试机上运行。qBittorrent 用例需要支持独立 profile 和自动确认启动提示的版本，图形版本还需要桌面会话。

| 变量 | 本次实测版本 | 验证内容 |
| --- | --- | --- |
| `YMPT_QB` | qBittorrent 5.2.3 | 完种、分类、标签、限速、关闭 Auto TMM、保护名单、替换与原地接管、文件及目录改名后重校验 |
| `YMPT_TRANSMISSION` | transmission-daemon 4.1.5 | 会话协商、读取 torrentFile、添加、标签、限速、两种接管 |
| `YMPT_DELUGE` | 包含 deluged 和 deluge-web 的目录，2.2.0 | WebUI 登录、连接 daemon、Label、暂停添加、两种接管 |
| `YMPT_RTORRENT` | rTorrent 0.16.29 | Unix SCGI、会话文件、添加、分类标签、插入新 Tracker 并禁用旧地址 |

测试文件使用 1 KiB 合成内容，检查操作后原文件内容不变。基础套件的 YemaPT OpenAPI 由本地 HTTP 服务模拟，测试密钥和签名均无效。真实账号联调单独执行。旧版 qBittorrent 使用协议模拟，Transmission 3 未在本机实测。

## 文件服务与交互

```sh
python3 -m venv .venv
. .venv/bin/activate
python -m pip install asyncssh pyftpdlib pyopenssl pexpect
python tests/remote.py -v
python tests/interactive.py -v
```

回环服务器覆盖 FTP、显式 FTPS、SSH 与 SFTP，包括测试 CA、主机密钥、认证和连接复用。另有 WebDAV 认证 GET 测试。路径包含中文、空格、单引号、#、+ 和 %。SSH 和 SFTP 还验证了主机密钥不匹配时拒绝读取。交互用例通过伪终端运行初始化向导和确认提示，验证用户 ID、密钥不回显、跳过与确认分支。上述附加依赖仅用于开发环境。

## 容器与发布

```sh
docker compose config -q
docker compose build
sh tests/container.sh target/aarch64-unknown-linux-musl/release/ympt
```

最后一项使用与 Docker 引擎架构一致的静态 Linux 二进制。x86_64 机器需要换成对应的路径。测试使用 Dockerfile 的时区和 scratch 阶段组装发布镜像，断言镜像体积小于 16 MB，关闭网络，验证版本、自动生成模板、离线体检、未配置时待机和 SIGTERM 退出。临时容器、数据卷与测试镜像会清理。

## 本机记录

2026-12-15 在 Apple Silicon macOS 上，Rust 11 项、CLI 集成 24 项（含上述四种真实客户端）、远程文件服务 4 项、终端交互 1 项及万条热缓存测试均通过。热缓存示例用时约 0.11 秒，实际时间取决于硬件、网络和缓存状态。macOS Intel 版本还通过了转译环境中的基础集成测试。Linux 两种架构产物经文件检查为静态 ELF，Windows x64 GNU 产物为 PE32+。Windows 未做本机运行验证。

发布流程会自动创建标签，见[发布说明](docs/releasing.md)。默认仓库名为 `YemaPT/ympt-cli`。发布到其他位置请设置 `upgrade.repo`、安装脚本的 `YMPT_REPO` 及 Compose 镜像名。

### Linux 和容器补充记录

- 在独立 Linux ARM64 虚拟机中，原生 ARM64 二进制通过 20 项基础集成测试及万条缓存用例。另四项真实下载器测试已在 macOS 执行。
- Linux AMD64 在 QEMU 7.0 下出现过间歇性异常退出，转储的 ELF 架构为 AArch64，指向宿主模拟器进程。换用 QEMU 10.1.5 后，同一 AMD64 二进制连续五轮通过 20 项基础用例，另通过万条缓存用例。没有使用原生 AMD64 Linux 主机。
- Docker 29.5.2 实测两个 Linux 架构的发布镜像。ARM64 和 AMD64 离线归档分别约 3.8 MiB 和 4.0 MiB。空模板待机时 docker stats 的内存快照分别为 444 KiB 和 9.648 MiB，后者包括模拟开销。内存会随任务规模和并发数变化。
- ARM64 容器使用普通用户、可写挂载目录和模拟 HTTP 服务跑过自动创建模板、配置生效、辅种、去重、无效配置、恢复、SIGHUP 和 SIGTERM。联调后待机内存快照为 944 KiB。离线镜像也通过 Compose 启动及体检。
- Docker Hub 在获取 rust:alpine 时两次 TLS 握手超时，未完成多阶段 Dockerfile 的联网源码编译。实际镜像使用本机交叉编译的 musl 产物和 Dockerfile 的 scratch 阶段。

## 可选的真实账号复测

`tests/live.py` 会真实请求 YemaPT 下载凭证和种子，可能产生站点下载记录。它只接受明确指定的 ID，在所选下载器的临时配置中操作已下载的小文件副本。测试不会将模拟种子提交到站点。此脚本不在 CI 中运行。

准备独立输入目录，每个 ID 对应一份 `<ID>.torrent` 和一个 `payload/<ID>/` 保存目录，保留原始文件树。例如多文件种子的顶层目录放在 `payload/<ID>/` 下。将自己的 AuthKey 单独保存在仓库外权限为 0600 的文件中。设置 YMPT_QB、YMPT_BIN 和预期账号数字 ID，将 TEST_ID_A 至 TEST_ID_D 设为获准使用的种子 ID 后运行。

```sh
python -m pip install libtorrent
python tests/live.py --key "$KEY_FILE" --uid "$ACCOUNT_ID" --input "$DATA_DIR" "$TEST_ID_A" "$TEST_ID_B" "$TEST_ID_C" "$TEST_ID_D"
```

脚本保留原始私有标记和分片，替换副本的注释、Tracker 和 info.source。修改 info.source 让下载器能同时保留两份任务。模拟 Tracker 仅指向回环地址。源任务强制校验通过后，依次执行预演、暂停辅种、目标完成状态检查、SHA-256 对比和重复回调。输入目录不被修改，临时配置、测试任务和副本随测试结束清理。此脚本不负责从 Peer 首次获取内容或远程上报做种。

### 2026-12-16 真实账号验收

在临时 qBittorrent 5.2.3 配置中验证四份私有种子。前三份直接下载完成，样本 C 初期收到校验失败的分片。此时即使设置 only_completed 为 false，ympt 仍报告 incomplete，写入数为零。改用 Transmission 4.1.5 加密 TCP 连接取得剩余数据后，独立比对所有分片的 SHA-1 全部通过，再由 qBittorrent 复检。

四份样本辅种后均复检至 100%，新任务下载量均为 0 B。

每个外站副本都保留在客户端。六个文件在辅种前后的 SHA-256 一致。四个目标都取得过 Tracker 成功响应，样本 D 后续出现过超时与 stream truncated。命令中的 seeding 表示客户端存在已完种的本号任务，不保证每次 Tracker 上报成功。

用新配置再次运行 tests/live.py，四个 ID 同批通过。对外站哈希重复执行 check 和 seed 均返回四组 seeding，新增为零。补充回归覆盖目标正在复检、目标已移除及异号同源任务，断言未引发全量扫描、无关接管或冗余的站点下载请求。该轮 macOS 回归通过 Rust 11 项、CLI 25 项、远程协议 4 项、终端交互及万条缓存用例。Linux ARM64 原生与 AMD64 在 QEMU 10.1.5 上均通过 21 项基础用例。镜像在旧 QEMU 7 环境仍遇到过间歇性异常，复测通过。

### 2026-12-16 四客户端与路径复测

四份数据均由临时 Transmission 下载至 100%。本轮每个客户端各测一个 ID，使用真实 YemaPT 账号、独立下载器配置和含中文、空格的保存路径。

| 下载器 | 样本 | ympt 读取种子的方式 |
|---|---:|---|
| qBittorrent 5.2.3 | 样本 A | WebAPI 导出 |
| Transmission 4.1.5 | 样本 B | 本地 RPC torrentFile，另用 Linux ARM64 Docker 只读映射复测 |
| Deluge 2.2.0 | 样本 C | SFTP 读取 Linux 上的小写哈希文件 |
| rTorrent 0.16.29 | 样本 D | Unix SCGI 控制下载器，SSH 读取 Linux 上的种子文件 |

各组预演均命中指定 ID，实际新增一项，源和目标均完成，数据 SHA-256 未变，重复回调新增零项。目标暂停添加，结果仅说明客户端可复用已有数据，未验证 Tracker 长期上报。

复测时设置上表对应的下载器环境变量和 YMPT_BIN。默认 qBittorrent 可批量运行，其他下载器每次指定一个 ID。

```sh
python tests/live.py --key "$KEY_FILE" --uid "$ACCOUNT_ID" --input "$DATA_DIR" --client transmission "$TEST_ID_B"
python tests/live.py --key "$KEY_FILE" --uid "$ACCOUNT_ID" --input "$DATA_DIR" --client deluge --source "$SFTP_JSON" "$TEST_ID_C"
python tests/live.py --key "$KEY_FILE" --uid "$ACCOUNT_ID" --input "$DATA_DIR" --client rtorrent --source "$SSH_JSON" "$TEST_ID_D"
```

`--source` 指向仅包含 `torrent_source` 对象内容的 JSON 文件。本轮使用 mode、host、port、username、private_key_path、known_hosts 和 root。测试脚本不会向远端写文件。预先把 `prepare()` 生成的模拟种子和保留原始 info 的目标元数据放在远端目录，供初次扫描和无缓存检查读取。两份元数据均可使用回环 Tracker，避免复制私人链接。Deluge 用小写哈希加 .torrent，rTorrent 本轮使用 source.torrent 和大写目标哈希加 .torrent。实测目录为 `/tmp/ympt tests/盒子/qa's files`。

### Docker 路径回归

在原生 Linux 上使用本地 Docker、主机网络和真实 Transmission，以下命令使用模拟站点。镜像名按本机架构调整。

```sh
YMPT_IMAGE=ympt:0.1.0-arm64 YMPT_TRANSMISSION=/usr/bin/transmission-daemon python3 tests/docker_paths.py -v
```

本轮在 macOS 通过独立 Colima Linux 虚拟机运行容器，另用临时 SSH 转发连接宿主机下载器和模拟服务。只读挂载元数据，下载内容始终留在宿主机。故意写错目录大小写时，配置检查退出 1，执行退出 3，没有申请下载凭证或添加任务。补上精确的目录映射后，最长前缀匹配生效，两个任务均完成，保存目录不变，下载字节数均为零。

另在该虚拟机中用临时 OpenSSH 服务分别验证 Docker + SSH 和 Docker + SFTP。两组使用模拟站点与真实 Transmission，均未挂载种子和下载目录。错误远程目录阻止添加，修正后均通过。上述跨主机转发和远程服务由临时环境提供，不包含在原生 Linux 挂载测试脚本内。

### 2026-12-16 三种 Docker 部署

在 Ubuntu 24.04 ARM64、Docker 29.5.2 和 Transmission 4.0.5 下使用本地模拟站点复测，三项全部通过。

| 用例 | 下载器 | ympt | 实际 RPC 连接 |
|---|---|---|---|
| test_host_cli | 容器 | Linux 宿主机 | 发布到宿主机回环地址的随机端口 |
| test_mount | Linux 宿主机 | 容器 | host 网络和回环地址 |
| test_separate_containers | 容器 | 独立容器 | 自定义 bridge 网络内的 downloader:9091，断言无发布端口 |

每项使用独立目录，先故意配置错误路径，再校验正确映射、预演、实际添加和无缓存检查。检查两个哈希、原始保存目录、100% 完成状态、零下载字节以及文件内容。双容器场景中测试程序直接通过 Linux 网桥 IP 核对下载器状态，ympt 通过 Docker DNS 连接。

要运行全部三项，在 Linux 原生 Docker 上提供包含 `transmission-daemon` 的测试镜像。脚本直接调用该程序，并以当前用户运行。以下命令可在已安装 Transmission 的 Ubuntu ARM64 主机上临时制作本轮所用的本地测试镜像。

```sh
rootfs=$(mktemp -d)
mkdir -m 1777 "$rootfs/tmp"
cp -L --parents /usr/bin/transmission-daemon $(ldd /usr/bin/transmission-daemon | grep -o '/[^ ]*') "$rootfs"
tar -C "$rootfs" -cf - . | docker import - tr-test:4
YMPT_BIN=dist/ympt-aarch64-unknown-linux-musl YMPT_IMAGE=ympt:0.1.0-arm64 \
  YMPT_TRANSMISSION=/usr/bin/transmission-daemon YMPT_TR_IMAGE=tr-test:4 \
  python3 tests/docker_paths.py -v
```

省略 YMPT_TR_IMAGE 会跳过下载器在容器内的两项测试。测试下载器使用临时配置，未启用认证，仅用于隔离测试。

### 2026-12-16 四下载器 Docker 交叉验证

本轮在 Ubuntu 24.04 ARM64 上实测 12 组，均通过。使用真实下载器和 ympt 发布二进制、模拟站点与合成的小文件，不使用用户账号。宿主机指运行 Docker 的 Linux 虚拟机。宿主机与容器内使用相同版本的下载器，测试镜像在一次性虚拟机内由 Ubuntu 软件包及运行库制作，仅供本地使用。

| 下载器 | 下载器在容器 | ympt 在容器 | 两个独立容器 | ympt 获取种子信息 |
|---|---|---|---|---|
| qBittorrent-nox 4.6.3 | 通过 | 通过 | 通过 | WebAPI，无元数据挂载 |
| Transmission 4.0.5 | 通过 | 通过 | 通过 | RPC torrentFile 路径映射 |
| Deluge 2.1.2.dev0 | 通过 | 通过 | 通过 | WebUI、Label 插件和 state 目录 |
| rTorrent 0.9.8 | 通过 | 通过 | 通过 | TCP SCGI 和 session 目录 |

单容器场景下另一端运行在宿主机。下载器在容器内时只发布到宿主机回环地址。ympt 单独在容器内时使用 host 网络。双容器测试断言下载器没有发布端口，ympt 通过自定义网络中的 downloader 名称访问下载器。所有 ympt 容器均未挂载下载内容，所需的元数据目录采用只读挂载。

新增九项逐组检查配置、预演、新增一项、两个哈希的完成状态和保存路径、文件内容、无缓存扫描及重复执行零新增。qBittorrent、Deluge 显式请求复检，rTorrent 由 ympt 触发客户端校验并检查剩余字节。Deluge 冷启动时 Docker 端口可能先于 WebUI 就绪，测试只在等待就绪阶段重试连接重置。修正后串行、并行复测均通过。

在独立 Linux Docker 测试机上安装 qbittorrent-nox、deluged、deluge-web、rtorrent 和 transmission-daemon。准备一个同版本、无固定入口的测试镜像，包含这些命令、Label 插件、sh 和 sleep。下例使用本地镜像名 bt-test:local。脚本使用测试专用配置和当前 UID/GID。SCGI 无认证，勿将测试端口公开。

```sh
export YMPT_BIN=dist/ympt-aarch64-unknown-linux-musl
export YMPT_IMAGE=ympt:0.1.0-arm64
export YMPT_BT_IMAGE=bt-test:local
export YMPT_TR_IMAGE="$YMPT_BT_IMAGE"
export YMPT_TRANSMISSION=/usr/bin/transmission-daemon
python3 tests/docker_clients.py -v
python3 tests/docker_paths.py -v
```

## 辅种与调度验收

本轮使用本地回环服务及虚构账号，未向线上站点写入。Linux ARM64 上的四款真实下载器分别覆盖普通注入和硬链接注入，路径包含空格及中文。二者各自覆盖 CLI 在宿主机、下载器在宿主机、不同容器三种部署。硬链接用例额外断言目标与来源是同一个文件。

`make remote` 包括 FTP、FTPS、SSH、SFTP 跨周期强制断开连接的测试。`tests/minisign.pub` 是一次性签名测试公钥，仅用于验证固定签名及篡改拒绝，不用于发行。安装和发布演练在临时目录生成独立测试密钥。`tests/install.ps1` 用本机二进制和模拟 HTTP 下载检查初装、覆盖安装及错误摘要保护。

`test_layout` 验证首次 `seed check` 和 `seed --dry-run` 返回 `pending`，不申请下载凭证。正式执行下载目标种子后，后续预演能从本地缓存识别布局差异。

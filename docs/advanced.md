# 辅种和调度配置

以下片段合并到现有配置即可。同名的 clients、daemon 或 yemapt 节点不要重复声明。所有可选功能都可独立启用。先运行 `ympt config check --offline` 和 `ympt seed check --json`。

## 硬链接

```yaml
clients:
  - id: nas
    type: qbittorrent
    url: http://qb:8080
    username: admin
    password: "${QB_NAS_PASSWORD}"
    data_path_mappings:
      - {from: /downloads, to: /mnt/data}
    seed:
      policy:
        link_dir: /downloads/ympt-links
        auto_tmm: false
```

`from` 和 `link_dir` 是下载器路径，`to` 是 CLI 路径。示例中先创建 `/mnt/data/ympt-links`。两端路径相同可省略映射。不同容器应将同一数据卷的共同父目录分别挂到两端，确保源文件和链接目标能在同一挂载内创建硬链接。CLI 需有读取源文件和创建链接的权限。仅有远程 SSH、SFTP 或 FTP 种子文件访问权限无法建立本地硬链接。

只有跨站且布局不同时才采用链接。CLI 要求完种、文件逐一对应、顺序与长度一致，拒绝路径逃逸、符号链接和现有目标目录。可以换文件名、换根目录或在单文件与仅含同一文件的目录之间转换。拆分、拼接与复制不受支持。预演不会创建目录，缺少目标文件树时只能报告待验证。正式执行会读完整数据并逐片校验，按 `link_dir/<目标哈希>/` 创建文件树，再暂停添加并主动请求四款下载器执行校验。即使 `add_paused: false`，硬链接任务也保持暂停。CLI 在发布链接前校验内容，下载器随后独立核对实际挂载，可能产生两次完整读盘。请确认客户端校验通过再手动恢复。

`ympt config check` 在线检查和 daemon 加载配置时会在链接目录创建临时目录，最多抽取 3 个可读取的完种任务，分别用首个文件试建硬链接并立即移除。测试不会写入文件内容，但会临时改变链接计数和文件元数据。分开挂载的 Docker 卷即使同盘也可能报跨设备错误。没有可采样任务时只验证目标目录可写。`--offline` 不做磁盘探测。

`ympt cache links --json` 只读列出候选目录。它检查所有启用的下载器，包含未完种和暂停的任务，有任一下载器读取失败就中止。只检查链接根目录下名称为 40 位十六进制的直接子目录，跳过符号链接。结果中的 `candidates` 仍可能被停用的下载器、改名的任务或其他应用引用，不会自动删除。原始文件已删除时，目录中的链接可能是仅存的副本。

**硬链接共享文件内容。** 使用专用、可信、禁止其他用户写入的链接目录，防止其他进程并发替换文件。禁止对链接目标执行修复下载、覆盖或改写。准备失败会清理临时链接。添加请求超时或提交状态不确定时保留已验证目录，先查目标哈希。若确认下载器没有引用它，可移除该目标目录后重试。

## 入站回调

```yaml
daemon:
  callback_enabled: true
yemapt:
  tracker_domains: [tracker.example.org]
```

在 `ympt daemon` 默认模式（启用 Web 端口 `28732`）下，只需设置 `daemon.callback_enabled: true`（或在 Web 管理台「自动巡检 → 下载器事件回调」中开启），即可直接使用通用回调路径 `/api/webhook`，默认无需配置令牌：

```sh
curl -fsS --max-time 5 -X POST "http://127.0.0.1:28732/api/webhook?info_hash=$INFO_HASH"
```

也支持 `POST /api/webhook` JSON 请求体 `{"info_hash":"..."}`。若需额外保护，可选填 `daemon.token`（传入 `Authorization: Bearer <token>` 或 `?token=<token>`）；若在 `--no-web` 模式下使用独立回调端口，可继续同时配置 `daemon.listen` 和 `daemon.token`：

```yaml
daemon:
  listen: "127.0.0.1:9321"
  token: "${YMPT_HOOK_TOKEN}"
```

令牌用独立的随机值，如 `openssl rand -hex 32`，勿复用站点密钥。监听地址和令牌一起配置才可接收回调。跨容器可改用 `0.0.0.0:9321` 并限制到私有 Docker 网络，不向公网映射端口。跨主机使用 HTTPS 反向代理。以下请求中的 `INFO_HASH` 取自已完种任务。

```sh
curl --max-time 5 --fail -X POST http://127.0.0.1:9321/api/webhook \
  -H "Authorization: Bearer $YMPT_HOOK_TOKEN" \
  -H "Content-Type: application/json" \
  -d "{\"info_hash\":\"$INFO_HASH\"}"
```

只接收单个 40 位十六进制哈希。请求体上限 512 字节，要求 Content-Length。4 个工作线程并行接收请求，单连接读取限时 2 秒。每秒最多接受 64 个通过鉴权和格式检查的请求。内存队列最多容纳 2048 个不同哈希，入队时忽略大小写并去重。202 表示已入队或队列已有同一哈希。401 表示令牌错误，429 或 503 可稍后重试。重启可能丢失未处理事件，建议保留全量巡检兜底。回调可独立于周期任务启用，只对下载器中已有的任务触发跨站辅种。

新种订阅可交给 RSS 工具。下载完成后，由下载器发送回调，ympt 会跳过该任务的未命中缓存，重新查询匹配结果。

`tracker_domains` 额外信任精确主机名，默认信任 yemapt.org 及其子域。不要填写反代的共享父域。API 地址不会自动成为可信 Tracker。配置额外域名后仍可使用 qBittorrent 的 Tracker 缓存，按小写、排序、去重后的域名列表比对，集合变化时重新读取。使用 Tracker 过滤时仍读取实时地址，实际写入前再次核对。

## 出站通知

```yaml
daemon:
  webhook: "${YMPT_NOTIFY_URL}"
  notify_on: changes
  notify_format: json
  # chat_id: "${YMPT_CHAT_ID}"
```

`changes` 只通知新增、接管或失败。`failure` 只通知失败，`success` 只通知有变更且无失败的轮次，`always` 通知每轮。发送失败只记录警告。请将完整通知 URL 作为凭据保管。

| 格式 | 地址和参数 |
| --- | --- |
| json | 接收原始统计摘要的 HTTP(S) 地址 |
| telegram | 机器人 sendMessage 地址，另填字符串 chat_id |
| bark | 设备推送地址，接收 title 和 body |
| wechat、dingtalk | 企业微信或钉钉机器人文本消息地址 |
| feishu | 飞书自定义机器人地址 |
| discord | Discord Webhook 地址 |

需要额外动态签名的机器人可通过自己的受信网关转发。默认不会向第三方推送任何消息。

## 单独代理出站通知

```yaml
daemon:
  webhook: "${YMPT_NOTIFY_URL}"
  notify_proxy: "http://192.168.1.2:7890"
```

`daemon.notify_proxy` 仅用于发送通知，支持热重载，沿用站点超时。可以用 `YMPT__DAEMON__NOTIFY_PROXY` 覆盖。不要在公开配置中填写代理密码。设置该字段不会改变下载器、站点 API 和升级连接。

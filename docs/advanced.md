# 辅种和调度配置

以下片段合并到现有配置即可。所有可选功能都可独立启用。先运行 `ympt config check --offline` 和 `ympt seed check --json`。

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

只有跨站且布局不同时才采用链接。CLI 要求完种、文件逐一对应、顺序与长度一致，拒绝路径逃逸、符号链接和现有目标目录。可以换文件名、换根目录或在单文件与仅含同一文件的目录之间转换。拆分、拼接与复制不受支持。预演不会创建目录，缺少目标文件树时只能报告待验证。正式执行会读完整数据并逐片校验，按 `link_dir/<目标哈希>/` 创建文件树，再暂停添加。请在下载器中确认校验完成后恢复。

**硬链接共享文件内容。** 使用专用、可信、禁止其他用户写入的链接目录，防止其他进程并发替换文件。禁止对链接目标执行修复下载、覆盖或改写。准备失败会清理临时链接。添加请求超时或提交状态不确定时保留已验证目录，先查目标哈希。若确认下载器没有引用它，可移除该目标目录后重试。

## 入站回调

```yaml
daemon:
  listen: "127.0.0.1:9321"
  token: "${YMPT_HOOK_TOKEN}"
yemapt:
  tracker_domains: [tracker.example.org]
```

令牌用独立的随机值，如 `openssl rand -hex 32`，勿复用站点密钥。监听地址和令牌一起配置才可接收回调。跨容器可改用 `0.0.0.0:9321` 并限制到私有 Docker 网络，不向公网映射端口。跨主机使用 HTTPS 反向代理。以下请求中的 `INFO_HASH` 取自已完种任务。

```sh
curl --max-time 5 --fail -X POST http://127.0.0.1:9321/api/webhook \
  -H "Authorization: Bearer $YMPT_HOOK_TOKEN" \
  -H "Content-Type: application/json" \
  -d "{\"info_hash\":\"$INFO_HASH\"}"
```

只接收单个 40 位十六进制哈希。请求体上限 512 字节，要求 Content-Length。每秒最多 16 个请求，队列容量 128。202 表示进入内存队列，同批重复项合并。401 表示令牌错误，429 或 503 可稍后重试。重启可能丢失未处理事件，建议保留全量巡检兜底。回调可独立于周期任务启用，只对下载器中已有的任务触发跨站辅种。

新种订阅可交给 RSS 工具。下载完成后，由下载器发送回调，ympt 会跳过该任务的未命中缓存，重新查询匹配结果。

`tracker_domains` 额外信任精确主机名，默认信任 yemapt.org 及其子域。不要填写反代的共享父域。配置额外域名时会直接读实时 Tracker，避免沿用旧域名下的缓存。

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

# JSON 与退出码

全局 `--json` 输出单个 JSON 对象。种子命令也接受 `-o json`，结果含 `summary` 和 `items`。守护模式每轮输出一行 JSON。普通结果写 stdout，日志、提示和错误写 stderr。`--quiet` 关闭普通文本和非错误终端日志，显式 JSON 结果仍保留。非交互写操作需要 `-y`。退出码 0 表示成功或无候选，1 表示运行失败，2 表示参数或配置有误，3 表示存在客户端或单种失败。不要仅凭进程成功启动判断是否添加成功，检查 `items[].result`。

`seed check` 和各类预演默认只返回可操作的 `items`。实际运行 `seed` 或 `seed repair` 时，默认只返回新增、接管、已请求校验和失败项。没有明细时 `items` 是空数组，`summary` 仍统计全部扫描结果。需要完整明细的脚本请显式加 `--filter all`。

`seed repair` 的 `items[].progress_percent` 是扫描时本站任务的进度百分比（0 到 100，未知时为 `null`）。找到唯一外站原种后，`source_trackers` 列出其去重后的 Tracker 主机名，不包含路径、端口或凭据。`summary.actionable` 统计本轮限额内的可修复项，`summary.recheck_requested` 统计成功提交的校验请求。校验是否完成请在下载器中查看。

## 脚本与 AI Agent

先运行只读命令，解析 stdout，不要让脚本把警告和 JSON 拼接到一起。

```sh
ympt seed check --filter actionable --json
```

下面只保留报告中与决策有关的字段，来自一次合成任务预演。

```json
{
  "summary": {
    "scanned": 3, "added": 0, "taken_over": 0, "failed": 0,
    "counts": {"cross-seed": 1, "incomplete": 2}
  },
  "items": [
    {"client": "local", "status": "cross-seed", "torrent_id": 123, "layout": "pending", "actionable": true}
  ]
}
```

| 退出码 | 建议动作 |
| --- | --- |
| 0 | 读取统计和候选。零新增也可以是成功 |
| 1 | 检查站点或连接错误，可能没有 JSON |
| 2 | 修正参数、配置或缺失的交互确认后再试 |
| 3 | 检查失败项以及下载器当前状态，不重放整批写入 |

`items` 可能受筛选和分组影响，长度不一定等于扫描数。仅在明确获准后传 `-y`，同时限定客户端、哈希和模式。脚本不要自行把预演结果当成写入授权。出现超时先重查任务，再决定是否重试。日志和报告中的文件名、账号及路径也可能敏感。

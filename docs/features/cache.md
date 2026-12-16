# 缓存与历史

`--refresh` 绕过全部站点查询缓存，保留本地分片。只刷新未收录项可先运行 `ympt cache clear --pt-miss`。SQLite 使用 WAL，最近 500 次摘要保存在 seed_run_history。日志按日写入 logs，默认保留 14 份。敏感头和未知响应体采用遮蔽摘要，避免调试信息带出凭据或种子字节。

## 选择刷新范围

| 缓存 | 默认行为 | 何时刷新 |
| --- | --- | --- |
| 本地分片 | 默认 TTL 为 0，孤立记录 60 天后清理 | 客户端元数据异常时用 `--no-cache` 排查 |
| 站点匹配 | 命中 30 天，未命中 6 小时 | 新发布的种子用 `--refresh` |
| Tracker | 默认 30 分钟 | 归属变化后核对实时任务 |

```sh
ympt cache
ympt seed check --refresh
ympt cache links --json
```

`ympt cache clear` 会清理过期记录并整理 SQLite 文件，可能暂时占用磁盘和锁。`--all` 清除三级缓存但保留历史。`cache links` 只列候选目录，请先确认文件是否还有其他引用。

## 查询运行摘要

```sh
ympt cache history
ympt cache history --failed --limit 10 --json
```

默认显示最近 20 条，`--limit` 可选 1 到 500。`--failed` 先筛选有任务失败的记录，再按写入顺序倒序取数。终端显示本地时间。JSON 的 `history` 数组中，`started_at` 是 Unix 毫秒，其他字段为 `run_id`、`trigger`、`scanned`、`added`、`taken_over` 和 `failed`。连接失败等未产生汇总的错误请查日志。

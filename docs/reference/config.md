# 配置参考

客户端使用唯一 `id`。将差异写入 `clients[].seed.filter` 或 `clients[].seed.policy`。列表整体覆盖，标量逐项覆盖。默认值见 [defaults.yaml](https://github.com/YemaPT/ympt-cli/blob/main/src/defaults.yaml)。全局 `--home` 优先于 `YMPT_HOME`，默认 `~/.ympt`。用 `-c` 单独指定配置文件。配置支持 `${VAR}` 和 `${VAR:-fallback}`，解析后再对字符串插值。环境覆盖形如 `YMPT__YEMAPT__AUTH_KEY`、`YMPT__CLIENTS__0__PASSWORD` 和 `YMPT__CACHE__PATH`，优先级高于文件。命令行的 `--category`、`--up-limit`、`--no-cache` 优先级最高。

## 找到生效值

```sh
ympt config
ympt config init --template --full -o full.yaml
ympt config check --offline
```

`full.yaml` 是参考文件。请避免覆盖已有文件。示例用到的变量名见[完整模板](https://github.com/YemaPT/ympt-cli/blob/main/examples/full.yaml)。显示生效配置时不要把 `--reveal` 输出贴到公开场合。

## 常用设置

| 路径 | 默认或示例 | 如何调整 |
| --- | --- | --- |
| `network.proxy_mode` | `system` | 默认跟随系统代理（自动绕过本机及系统例外地址）；设为 `direct` 可全局直连。`yemapt.proxy`、`clients[].proxy`、`daemon.notify_proxy`、`upgrade.proxy` 也可单独填 `direct`、`system` 或代理 URL |
| `yemapt.auth_key` / `auth_key_file` | 个人 API 密钥或文件 | 选一种方式。密钥文件只允许运行用户读取 |
| `yemapt.expected_user_id` | 本人数字 ID | 防止切换到意外账号 |
| `yemapt.tracker_domains` | 空列表 | 只增加可信的精确主机名 |
| `yemapt.batch_size` | 100 | 每批查重数量 |
| `yemapt.timeout` / `max_retries` | 20s / 3 | 控制站点请求等待和重试 |
| `clients[].type` / `url` | 下载器类型和 RPC 地址 | 同一个类型可配置多个实例 |
| `clients[].torrent_source` | 按客户端设置 | 访问种子文件，参见[下载器指南](../clients/index.md) |
| `seed.filter` | 默认要求完种 | 按 Tracker、标签、分类、路径和大小筛选 |
| `seed.policy.max_add_per_run` | 0 不限 | 初次批量写入建议调低 |
| `seed.policy.add_interval` | 200ms | 注入任务间隔 |
| `seed.policy.enable_takeover` | false | 开启前核对账号归属 |
| `seed.policy.layout_mismatch_policy` | auto_rename | 可选 skip 或 recheck_paused |
| `seed.policy.add_paused` | false | 硬链接任务始终暂停 |
| `daemon.notify_proxy` | 未配置 | 仅用于出站通知 |
| `daemon.tasks.seed` | 1h 周期 | 定时辅种配置，见[自动巡检](../features/daemon.md) |
| `daemon.tasks.repair` | 默认关闭，6h 周期 | 定时修复配置，独立于定时辅种，按需开启 |
| `cache` | SQLite | [缓存管理](../features/cache.md) |
| `logging` | info，按日保留 14 份 | 使用 format 设置 pretty 或 json |
| `upgrade.channel` | 正式版 | 预览版填写 dev |

## 所有内置默认值

以下内容在建站时直接取自源码。空的 `clients` 需要替换，不能直接用作完整配置。

<<< ../../src/defaults.yaml

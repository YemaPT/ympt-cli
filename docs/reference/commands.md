# 命令速查

使用 `ympt --help` 查看入口，在命令后附加 `--help` 查看可用参数。下面包含写操作，执行前请先阅读[安全边界](../concepts/safety.md)。

| 命令 | 用途 |
| --- | --- |
| `ympt web --open` | 仅启动[Web 管理台](../guide/web.md)（不跑定时巡检），默认监听 `0.0.0.0:28732`，可用 `-p` / `--listen` / `YMPT_WEB_LISTEN` 调整 |
| `ympt daemon` | 前台常驻，同时运行自动巡检与 Web 管理台；加 `--no-web` 关闭管理台 |
| `ympt config` | 显示配置、数据库和日志路径及脱敏生效配置。`--reveal` 显示敏感值 |
| `ympt config init --template --full -o full.yaml` | 输出带中文注释的[完整配置](https://github.com/YemaPT/ympt-cli/blob/main/examples/full.yaml)，包含示例地址和局部覆盖 |
| `ympt config init --from-legacy ~/.yema` | 转换旧版 setting.json，合并 infoPieces.cache 和 qb_torrent.cache 的有效分片记录，保留旧目录 |
| `ympt config check --offline` | 检查 YAML、字段、类型、枚举、单位和范围 |
| `ympt config check --client qb-nas` | 额外实测账号、站点查询、下载器、读写权限及最多三条完种样本 |
| `ympt seed check --filter actionable` | 只读盘点，默认仅列可操作项，也支持 all、cross-seed、takeover、seeding、unindexed、mismatch、incomplete |
| `ympt seed -n --tracker mteam` | 预演。只读客户端下载器状态和元数据，查询收录情况 |
| `ympt seed repair --dry-run` | 查找具有唯一匹配外站原种的未完成本站任务，详见[修复说明](#修复未完成的辅种) |
| `ympt seed --mode takeover -y` | 仅处理符合保护策略的异号任务 |
| `ympt cache links` | 只读盘点所有已启用下载器均未报告的硬链接候选目录 |
| `ympt cache` | 查看三级缓存、条目过期统计、数据库体积和历史记录数 |
| `ympt cache clear` | 删除过期及长期未见记录、按容量淘汰并执行 VACUUM |
| `ympt cache clear --pt-miss` | 仅清理未收录记录。`--pt` 清理所有站点查询，`--all` 清理三级缓存，均保留历史 |
| `ympt completions bash` | 输出补全脚本，支持 bash、zsh、fish、powershell 和 elvish |
| `ympt man` | 输出可保存为 ympt.1 的手册 |
| `ympt upgrade --check` | 检查版本并尝试获取更新说明，不修改可执行文件。已签名正式版仅用 GitHub API 补充同标签说明，获取失败时 `notes` 为空 |

表格和 JSON 的 `items` 默认使用相同的显示规则。汇总和 JSON 的 `summary` 统计本轮全部扫描结果。

| 命令 | 默认明细 |
| --- | --- |
| `seed check`、`seed --dry-run`、`seed repair --dry-run` | 仅可操作项，排除超出本轮限额的任务 |
| `seed`、`seed repair` 实际执行 | 新增、接管、已提交校验和失败项 |

没有符合条件的任务时，表格只打印汇总，JSON 返回 `"items": []`。加 `--filter all` 可查看完整明细，例如 `ympt seed check --filter all --json`。筛选只影响输出，写操作的范围请用 `--mode`、`--client` 或 `--info-hash` 限定。

## 修复未完成的辅种

原种跳过校验时，即使显示 100%，文件也可能缺片。用 `seed repair` 请求同一下载器校验外站原种。支持 qBittorrent、Transmission、Deluge 和 rTorrent，普通辅种和守护巡检不会自动修复。

```sh
ympt seed repair --dry-run --json
ympt seed repair --client qb-nas --limit 1
# 将示例哈希替换为未完成的本站任务哈希
ympt seed repair --client qb-nas --info-hash 0123456789abcdef0123456789abcdef01234567 --tracker mteam
```

`--info-hash` 指定未完成的本站任务，`--tracker` 筛选外站原种。省略哈希会扫描所有符合条件的本站任务，包括正在下载的任务。CLI 无法区分手动添加和自动辅种，请先预演并核对范围。非交互执行加 `-y`。

- 仅处理当前账号、单 Tracker、明确缺片的本站任务。原种须显示已完成，目录、文件布局和分片一致，并符合来源筛选条件。不同目录的硬链接、纯 v2或关闭跨站辅种 的情况不处理。
- 进度列显示扫描时本站任务的完成百分比，仍缺片且接近完成时显示 `>99.99%`。原种站点列显示匹配原种的 Tracker 主机名。预演时若没有跳过原因或操作结果，表格会隐藏结果列。
- JSON 中 `info_hash` 为本站任务，`source_hash` 为外站原种。加 `--filter all` 可查看跳过原因，包括找不到来源的 `no_source` 和存在多个来源的 `multiple_sources`，两者均保留任务。可通过 `--tracker` 缩小来源范围。
- 确认后复核任务状态和归属，仅移除本站任务并保留数据文件。确认移除后，向下载器提交外站原种的强制校验请求。返回 `recheck_requested` 表示请求已提交，校验结果请在下载器中查看。批量操作不会等待前一条校验完成。
- `repair` 不申请本站种子、不启动或暂停原种，也不自动辅种。下载器可能按原种状态自行补下载。若原种已暂停且校验发现缺片，可在下载器中恢复下载。待原种完整后，需要重新辅种时单独运行 `ympt seed`，或在 `ympt seed --mode cross-seed` 后加 `--info-hash` 和外站原种的哈希，仅处理该原种。

## 常见组合

```sh
ympt seed check --client qb-nas --filter actionable
ympt seed --mode cross-seed --limit 1 --dry-run
ympt seed --dry-run --tracker example --no-cache
ympt --json seed check --refresh
```

`--client` 与 `--info-hash` 可用逗号分隔多个值。脚本请参考 [JSON 和退出码](./json.md)。`--help` 展示当前安装版本支持的参数，`ympt man` 输出手册。

查询最近运行情况请看 [缓存与历史](../features/cache.md)，例如 `ympt cache history --failed --json`。

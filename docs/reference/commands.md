# 命令速查

使用 `ympt --help` 查看入口，在命令后附加 `--help` 查看可用参数。下面包含写操作，执行前请先阅读[安全边界](../concepts/safety.md)。

| 命令 | 用途 |
| --- | --- |
| `ympt config` | 显示配置、数据库和日志路径及脱敏生效配置。`--reveal` 显示敏感值 |
| `ympt config init --template --full -o full.yaml` | 输出带中文注释的[完整配置](https://github.com/YemaPT/ympt-cli/blob/main/examples/full.yaml)，包含示例地址和局部覆盖 |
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

## 常见组合

```sh
ympt seed check --client qb-nas --filter actionable
ympt seed --mode cross-seed --limit 1 --dry-run
ympt seed --dry-run --tracker example --no-cache
ympt --json seed check --refresh
```

`--client` 与 `--info-hash` 可用逗号分隔多个值。脚本请参考 [JSON 和退出码](./json.md)。`--help` 展示当前安装版本支持的参数，`ympt man` 输出手册。

查询最近运行情况请看 [缓存与历史](../features/cache.md)，例如 `ympt cache history --failed --json`。

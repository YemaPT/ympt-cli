# 选择下载器

| 客户端 | 元数据来源 | 写入特点 |
| --- | --- | --- |
| qBittorrent 4/5 | WebAPI pieceHashes，失败后尝试 export，可配置本地 BT_backup | 分类、标签、上下行 B/s、分享率和时长限制。默认关闭 Auto TMM。按 WebAPI 版本区分 paused 和 stopped |
| Transmission 3/4 | RPC torrentFile，可映射容器路径 | 自动协商 409。分类和标签合并到 labels，先暂停设置单种限速、优先级、分享率和空闲时间，再按策略启动。4.x 可配 group。始终由客户端校验 |
| Deluge 2 | state 目录内小写哈希文件 | WebUI JSON-RPC，断开时连接第一个已配置 daemon。Label 插件只支持单标签，优先采用小写类目，无类目时拼接标签。支持 seed_mode、KiB/s、分享率和 remove_at_ratio |
| rTorrent / ruTorrent | loaded_file、tied_to_file 或 session 目录内大写哈希文件 | HTTP XML-RPC、scgi://host:port 或 unix:///path。custom1、custom tags、预定义 throttle 和 ratio_group 自定义字段。仅可实测数据文件大小及 mtime 时写入 libtorrent_resume。需配置对应客户端规则才能执行自定义限速和分享率策略 |

## 按下载器查看示例

- [qBittorrent](./qbittorrent.md) 可优先尝试 WebAPI 模式。
- [Transmission](./transmission.md) 先核对 RPC 返回的种子文件路径。
- [Deluge](./deluge.md) 使用 Web UI 和 daemon 的 state 目录。
- [rTorrent](./rtorrent.md) 需要 RPC 和 session 文件访问权限。

多实例使用不同的 `id`，例如 `ympt seed check --client qb-nas,tr` 只盘点这两个实例。

# 变更记录

## 尚未发布

- `seed repair` 现在显示本站任务的进度和外站原种的 Tracker 主机名。预演隐藏空结果列，汇总显示可修复数和已提交的校验请求数。JSON 同步提供这些字段。

- 新增 `ympt seed repair`。先用 `ympt seed repair --dry-run` 预演。确认有唯一匹配的外站原种后，移除未完成的本站任务并保留文件，提交原种校验请求后立即结束。待原种完整后，可单独运行 `ympt seed` 重新辅种。
- `seed check` 和预演默认只列可操作项，实际执行只列已操作和失败项。表格和 JSON 的 `items` 同步精简，`summary` 仍统计全部扫描结果。依赖完整明细的脚本请加 `--filter all`。

## [0.1.0]

### 辅种与数据保护

- 支持 qBittorrent、Transmission、Deluge 和 rTorrent。根据分片匹配已完种内容，先运行 `ympt seed --dry-run` 查看候选，再按需确认添加。
- 异号接管默认关闭。已有配置保留显式设置。跨哈希替换须核验新任务、目录、归属及启动状态，失败时保留原任务。
- 文件布局不一致时可选择硬链接。写入前校验分片，添加后暂停并触发下载器校验。纯 v2 种子暂时跳过。

### 自动化与部署

- 支持定时巡检、配置热重载、带鉴权的下载完成回调以及 Telegram、Bark、企业微信、飞书、钉钉和 Discord 通知。`daemon.notify_proxy` 可单独设置通知代理。
- `ympt cache history --failed --json` 查询失败的运行摘要。SQLite 保留最近 500 条记录。
- 支持本地目录、SSH、SFTP、FTP、FTPS、WebDAV 和容器路径映射。Windows 用户也可以连接 Linux 种子目录。

### 安装与更新

- 提供 Linux、macOS 和 Windows 的 x64 与 ARM64 包，Windows x64 另提供 GNU 包。默认安装目录支持 PATH 配置。容器状态卷仍为 `/root/.ympt`。
- 正式版校验和使用 Minisign 签名。预览版从 GitHub HTTPS 获取 SHA-256。升级后请重启守护进程。

### 从旧版迁移

- Python yema 用户请备份配置，按[迁移指南](https://yemapt.github.io/ympt-cli/guide/migration.html)导入，再检查路径与账号并预演。
- 早期裸文件预览版用户请从 Release 重新安装。曾在旧日志中暴露通知凭据的用户请轮换令牌。

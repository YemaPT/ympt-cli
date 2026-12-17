# 常见问题

## 安装脚本提示 404

检查 [Releases](https://github.com/YemaPT/ympt-cli/releases) 中是否有对应平台的压缩包。指定版本时请使用同一标签的脚本和版本号。旧版裸程序文件名与新版压缩包不同，按[安装说明](./installation.md)覆盖一次。

## 能登录下载器，但读不到种子

网络地址可达不代表文件可读。核对 RPC 返回的种子路径和 ympt 看到的路径，注意目录大小写。Transmission 常见问题是 `Torrents` 与 `torrents` 混用。容器用户先看[地址和路径映射](../deployment/paths.md)。

## 为什么扫描后没有新增

先执行 `ympt seed check --filter all`，检查任务状态、过滤条件和已有本站任务。`unindexed` 表示本次未查到站内匹配。刚在站内发布时可运行 `ympt seed check --refresh --filter all`，避免重复清空整个数据库。`pending` 只表示还缺少布局信息。

## 为什么添加后一直暂停

确认 `add_paused`、布局策略及客户端校验进度。硬链接任务即使校验完成也需要手动恢复。若显示 0%，先核对客户端真正看到的文件，不要直接开始下载。

## 硬链接出现 EXDEV

源数据与链接目录需要位于同一挂载内。在 Docker 中挂载共同父目录，再配置 `data_path_mappings`。分别挂载两个子目录即使位于同一块硬盘也可能失败。

## 回调返回 401、429 或 503

401 检查独立的 Bearer 令牌。429 表示回调过快，503 可能表示队列已满。延迟后再提交，保留定时巡检作为兜底。详见[回调约定](../advanced.md#入站回调)。

## 仍然无法解决

请记录 `ympt --version`、下载器版本、部署关系、退出码和两段式错误。先移除地址、用户名、文件名、令牌和凭据，再[提交故障](https://github.com/YemaPT/ympt-cli/issues/new/choose)。不要上传真实种子或 `--reveal` 输出。漏洞按[安全策略](https://github.com/YemaPT/ympt-cli/blob/main/SECURITY.md)私下反馈。

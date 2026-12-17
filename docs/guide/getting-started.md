# 第一次辅种

准备好一份已经下载完成、仍在下载器中做种的任务。下面以本机 qBittorrent 为例，先完成一次不会写入下载器的预演。

## 1. 确认版本和凭据

[安装程序](./installation.md) 后执行 `ympt --version`。如果找不到命令，请先把解压目录加入 PATH。Docker 用户请看 [Compose 部署](../deployment/docker.md)。

在 YemaPT 个人中心 → 安全设置 → API Auth Key 获取密钥。只输入原值，不含 Bearer 前缀。另准备下载器 Web 界面地址和登录信息。请勿把密钥粘贴到工单或命令行。

## 2. 建立配置

```sh
ympt config init
ympt config check --offline
ympt config check
```

向导会连接站点和下载器，核对账号 ID。离线检查只验证配置；在线检查还会读取已完成的任务并检查权限。启用硬链接时，在线检查会试建临时链接。配置默认在 `~/.ympt/config.yaml`。已有配置的用户跳过初始化。

不便交互？用 `ympt config init --template` 生成模板，按[对应下载器](../clients/index.md)填写地址和凭据。环境变量需要在实际运行进程中可见。

## 3. 先读报告

```sh
ympt seed --dry-run
ympt seed check --filter all
```

![模拟下载器的真实终端输出，三项中只有一项符合辅种条件](/terminal.svg)

示例中扫描了 3 项，预演只列出 1 项可操作任务。汇总里的 `incomplete` 包含未完成或正在检查的任务。用 `--filter all` 查看全部明细，表格和 JSON 都支持。`cross-seed` 表示有站内候选，`pending` 表示还没有目标布局信息。预演不会从站点下载目标种子或改动下载器，可能更新本地缓存。没有候选时可按[排查步骤](./faq.md)定位。

## 4. 只尝试一项

```sh
ympt seed --mode cross-seed --limit 1
```

这一步会申请目标种子下载凭证。终端出现确认时，输入 `s` 逐项确认、`q` 放弃。执行后到下载器查看目标任务的保存位置、完成度和 Tracker。校验未通过时保持暂停。确认路径正确后再考虑[自动巡检](../features/daemon.md)。

旧配置可能允许接管。第一次运行请显式使用 `--mode cross-seed`，并查看[操作影响表](../concepts/safety.md)。

## 向导连接失败

通过站点验证后可重试连接或重新填写下载器，无需再次输入 Auth Key。需要稍后修复时可明确选择保存草稿。草稿包含凭据，保存在目标文件旁，文件名追加 `.draft`。它不会覆盖已有草稿或启用配置。手动修正后可用 `ympt -c config.yaml.draft config check` 验证，再移至正式配置路径。

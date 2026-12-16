# 从旧版 yema 迁移

1. 先暂停旧版定时任务，备份旧目录。不要让两个程序同时写入下载器。
2. 使用独立目录演练转换。旧版路径按实际位置填写。
3. 比对账号、客户端地址、路径映射和接管策略。不要把脱敏配置直接贴到公开工单。

```sh
ympt --home ~/.ympt-trial config init --from-legacy ~/.yema
ympt --home ~/.ympt-trial config check --offline
ympt --home ~/.ympt-trial config check
ympt --home ~/.ympt-trial seed --dry-run
```

转换读取 `setting.json`，合并 `infoPieces.cache` 和 `qb_torrent.cache` 中可识别的分片记录，保留旧目录。不能把缓存当作完成度证明。确认预演结果后，继续指定同一个 `--home`，或者配置 `YMPT_HOME`。回退前先停止新调度并核对已经添加的任务。切换配置不会撤销下载器中的操作。

从 Rust 预览版 dev.3 升级的用户无需导入旧版 yema 配置，请看[升级说明](./upgrade.md)。

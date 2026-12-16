# 异号接管

**默认关闭异号接管。** 旧配置中显式写入的 `enable_takeover: true` 会继续生效。 共享下载器首次执行前，请核对 `expected_user_id`、`only_takeover_users` 和 `ignore_foreign_users`。守护进程按配置自动执行，没有交互确认。

同哈希接管原地更新 Tracker。rTorrent 先插入并确认新地址生效，再禁用旧地址。默认 `update_tracker` 遇到不同哈希会保留旧任务。显式选择 `replace` 时，暂停添加新任务并请求客户端校验。核对新旧任务的完种状态、目录、文件和 Tracker 后，若 `add_paused: false`，还会启动新任务并确认进入做种或排队状态，最后才移除旧任务且保留文件。`seed.policy.replace_verify_timeout` 默认 5 分钟，最大 24 小时，大文件可调长。校验尚未完成或响应不确定时，两项任务可能同时保留。核实后手动处理，避免重复删除。

```yaml
yemapt:
  auth_key_file: /run/secrets/yemapt
  expected_user_id: 2048
seed:
  policy:
    enable_takeover: true
    takeover_mode: update_tracker
    only_takeover_users: ["1024"]
    ignore_foreign_users: ["1088"]
    takeover_extra_tags: [takeover]
    max_add_per_run: 20
    add_interval: 500ms
```

上面是局部示例，需要另配 `clients`。同一用户同时出现在两份名单时保护优先。

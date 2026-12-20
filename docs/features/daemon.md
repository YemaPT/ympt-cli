# 自动巡检

先完成一次手动预演。守护模式不等待交互确认，默认模板启用周期任务。若只测试回调或尚未确认目录，先把 `enabled` 设为 `false`。

```yaml
daemon:
  tasks:
    seed:
      enabled: true
      interval: 1h
      jitter: 45s
      run_on_start: false
```

```sh
ympt daemon
```

此命令保持前台运行，并默认启动 [Web 管理台](../guide/web.md)（`0.0.0.0:28732`）。不需要 Web 时使用 `ympt daemon --no-web`；调整端口可用 `-p 28733`、`--listen` 或环境变量 `YMPT_WEB_LISTEN`。`interval` 控制周期，`jitter` 为多实例错开执行时间，`run_on_start` 控制启动时是否立即执行。只想手动执行一次时用 `ympt seed`。

## 值守与恢复

从同一主目录的另一个终端执行 `ympt daemon --health`。程序使用 PID 锁和写入锁。修改配置后先运行 `ympt config check --offline`。守护进程重载时会做在线检查，失败时保留上次可用配置并显示异常状态。Unix 可发送 SIGHUP 触发重读。SIGINT 或 SIGTERM 会等待当前注入步骤结束。

用 `ympt daemon --json` 可按行读取每轮结果。请单独保留 stderr 日志，检查每轮 `summary.failed`。通知失败只记录警告，不会使本轮任务回滚。

[入站完成回调](../advanced.md#入站回调) · [出站通知](../advanced.md#出站通知) · [Docker](../deployment/docker.md)

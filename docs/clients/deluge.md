# Deluge

开启 Deluge Web，先在 Web UI 配置与 daemon 的连接。这里填写 Web UI 密码。示例假设已将 daemon 的 state 目录只读挂载到 ympt 运行环境。

## 最小配置

使用独立的 `config.yaml` 测试。先在运行 ympt 的环境中设置示例引用的变量，已有配置只需合并 `clients` 下的实例，避免重复 ID。

```yaml
yemapt:
  auth_key: "${YEMAPT_AUTH_KEY}"
clients:
  - id: deluge
    type: deluge
    url: http://127.0.0.1:8112
    password: "${DELUGE_WEB_PASSWORD}"
    torrent_source:
      mode: local
      root: /mnt/deluge/state
```

## 验证连接

```sh
ympt config check --offline
ympt config check --client deluge
ympt seed check --client deluge --no-cache
```

## 文件与权限

检查 `state` 目录内是否存在以小写哈希命名的种子。连接断开时会尝试第一个已配置的 daemon，多实例要先核对顺序。只读挂载应指向 daemon 的数据目录，不能只挂载 Web 容器。使用分类前启用 Label 插件，单任务仅支持单个标签。

[容器路径映射](../deployment/paths.md) · [使用远程种子目录](../deployment/remote.md) · [支持能力对照](./index.md)

# Transmission

启用 RPC 并为 ympt 的来源地址和访问主机名配置白名单。保留用户名和密码。这里假设 Transmission 运行在容器中，RPC 映射到宿主机 19091，ympt 运行在宿主机。

## 最小配置

使用独立的 `config.yaml` 测试。先在运行 ympt 的环境中设置示例引用的变量，已有配置只需合并 `clients` 下的实例，避免重复 ID。

```yaml
yemapt:
  auth_key: "${YEMAPT_AUTH_KEY}"
clients:
  - id: tr
    type: transmission
    url: http://127.0.0.1:19091
    username: tradmin
    password: "${TR_PASSWORD}"
    torrent_source:
      mode: local
      path_mappings:
        - from: /config/Torrents
          to: /srv/transmission/Torrents
```

## 验证连接

```sh
ympt config check --offline
ympt config check --client tr
ympt seed check --client tr --no-cache
```

## 文件与权限

RPC 提供 `torrentFile` 路径。请先确认实际值，再把 `to` 改为本机可读目录。若返回 403，检查允许列表。409 通常是会话协商，CLI 自动处理。新增后由 Transmission 校验，未完成前不要移除来源任务。

[容器路径映射](../deployment/paths.md) · [使用远程种子目录](../deployment/remote.md) · [支持能力对照](./index.md)

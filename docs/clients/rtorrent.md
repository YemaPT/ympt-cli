# rTorrent

通过受保护的 HTTP XML-RPC 网关访问 rTorrent。路径使用实际网关地址，ruTorrent 的网页首页不能替代 RPC 端点。以下示例把 session 目录只读挂载到 ympt。

## 最小配置

使用独立的 `config.yaml` 测试。先在运行 ympt 的环境中设置示例引用的变量，已有配置只需合并 `clients` 下的实例，避免重复 ID。

```yaml
yemapt:
  auth_key: "${YEMAPT_AUTH_KEY}"
clients:
  - id: rt
    type: rtorrent
    url: https://box.example.org/RPC2
    username: rpc-user
    password: "${RT_RPC_PASSWORD}"
    torrent_source:
      mode: local
      root: /mnt/rtorrent/session
```

## 验证连接

```sh
ympt config check --offline
ympt config check --client rt
ympt seed check --client rt --no-cache
```

## 文件与权限

客户端也支持 `scgi://host:port` 或 `unix:///path`。只在可信网络内提供 SCGI。核对 loaded_file、tied_to_file 和 session 中的大写哈希文件。若希望写入快速恢复数据，还需通过数据映射读取文件大小和修改时间。自定义限速与分享率规则需要服务端配合。

[容器路径映射](../deployment/paths.md) · [使用远程种子目录](../deployment/remote.md) · [支持能力对照](./index.md)

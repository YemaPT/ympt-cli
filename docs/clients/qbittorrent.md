# qBittorrent

在「选项 → Web UI」启用 Web 用户界面并设置登录凭据。地址填写 Web UI 根地址，不追加 API 路径。下例假设它与 ympt 在同一台主机。

## 最小配置

使用独立的 `config.yaml` 测试。先在运行 ympt 的环境中设置示例引用的变量，已有配置只需合并 `clients` 下的实例，避免重复 ID。

```yaml
yemapt:
  auth_key: "${YEMAPT_AUTH_KEY}"
clients:
  - id: qb-nas
    type: qbittorrent
    url: http://127.0.0.1:8080
    username: admin
    password: "${QB_NAS_PASSWORD}"
    torrent_source:
      mode: api
```

## 验证连接

```sh
ympt config check --offline
ympt config check --client qb-nas
ympt seed check --client qb-nas --no-cache
```

## 文件与权限

优先通过 WebAPI 获取分片，必要时尝试导出种子。此方式不要求共享 BT_backup。若配置本地读取，请将 BT_backup 只读挂载。两个容器同网时把地址换成实际服务名，例如 `http://qb:8080`。登录被拒绝时检查反向代理路径和 Web UI 主机名限制，不要为排障关闭认证。分类可能改变自动管理的目录，默认保持 `auto_tmm: false`。

[容器路径映射](../deployment/paths.md) · [使用远程种子目录](../deployment/remote.md) · [支持能力对照](./index.md)

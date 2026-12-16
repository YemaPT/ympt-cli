# 容器地址与目录映射

不同客户端只应用其协议支持的参数。下载器保存目录始终用客户端看到的路径。`data_path_mappings` 用于本机核对数据，`torrent_source.path_mappings` 只用于读取种子元数据，按最长目录前缀匹配。配置 `root` 时可直接指定挂载后的种子目录。远程模式支持 `webdav`、`ftp`、显式 TLS 的 `ftps`、`sftp` 和 `ssh`。FTP 是明文协议。SSH 使用密码或 `private_key_path`，主机公钥必须预先在 `known_hosts`（默认 ~/.ssh/known_hosts）中。WebDAV 和 FTPS 可用 `ca_file` 指定 PEM 根证书。SSH 模式只执行带路径转义的只读 cat 命令。

## Docker 部署时如何填写地址和路径

以 Transmission 为例，`url` 必须能从 **运行 ympt 的环境** 访问。下表中宿主机发布端口假设为 19091，下载器容器的内部端口为 9091。

| 下载器 | ympt | 客户端 url 示例 | 种子文件怎么读 |
|---|---|---|---|
| 容器 | 宿主机 | `http://127.0.0.1:19091` | 下载器发布 `127.0.0.1:19091:9091`，将容器内种子路径映射到宿主机实际目录 |
| 宿主机 | 容器 | `http://127.0.0.1:9091` | Linux 下 ympt 使用 `--network host`，将宿主机种子目录只读挂载到 ympt |
| 容器 | 另一个容器 | `http://downloader:9091` | 加入同一个自定义网络，使用服务名和内部端口。把下载器的种子目录只读挂载到 ympt，无需发布 RPC 端口 |

普通桥接网络中的 `127.0.0.1` 指向容器自身。双容器部署时，确认下载器允许来自 ympt 的连接，并将所用服务名加入 Transmission 的 RPC 主机白名单。保留 RPC 认证。qBittorrent 使用 WebAPI 导出时无需共享种子目录。

Deluge 可将下载器的 `state` 目录只读挂载到 ympt，rTorrent 对应的是 `session` 目录。在各自的 `torrent_source.root` 填写 ympt 看到的挂载路径。rTorrent 的 SCGI 端口只应对可信调用方开放。四款下载器的三种部署均有[实测记录与复测命令](https://github.com/YemaPT/ympt-cli/blob/main/TESTING.md)。

## 在 Docker 中读取 Transmission 的种子

先看 Transmission RPC 返回的 `torrentFile`。假设其目录是 `/config/Torrents`，同一目录只读挂载到 ympt 容器的 `/mnt/种子 files`，在对应客户端下填写以下配置。

```yaml
torrent_source:
  mode: local
  path_mappings:
    - from: /config/Torrents
      to: "/mnt/种子 files"
```

`from` 要逐字匹配下载器返回的目录，包括大小写。实测 macOS 上能打开的 `torrents` 无法匹配 RPC 返回的 `Torrents`。请在 ympt 容器内运行 `ympt config check --client tr` 和 `ympt seed check --client tr --no-cache`，将 `tr` 换成实际客户端 ID。配置正确后，Transmission 可以直接在自己的保存目录中复检，ympt 容器无需挂载下载内容。

## 两个容器共享挂载

```text
NAS 宿主机                       下载器容器             ympt 容器
/srv/tr/Torrents      ───────→ /config/Torrents   → /sources/tr (只读)
/volume1/data         ───────→ /downloads         → /mnt/data
                                  ↑ RPC                │
                                  └── http://tr:9091 ──┘
```

同一网络的服务用内部端口。宿主机上没有容器时直接使用本机 RPC 和真实路径。跨主机则按[远程读取](./remote.md)配置种子目录。

```yaml
torrent_source:
  mode: local
  path_mappings:
    - {from: /config/Torrents, to: /sources/tr}
data_path_mappings:
  - {from: /downloads, to: /mnt/data}
```

第一段解决“去哪里读取 .torrent”。第二段解决“如何直接访问下载数据”，供硬链接或本地数据核对使用。普通 RPC 辅种不一定需要第二段。

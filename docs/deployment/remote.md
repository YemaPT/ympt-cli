# 远程种子目录

下载器 RPC 和种子元数据是两条独立的连接。假设盒子上运行 Deluge，ympt 在 NAS。首先保证 NAS 能访问 Deluge Web，然后选择一种方式读取盒子的 `state` 目录。

```text
NAS 上的 ympt ── HTTPS ────→ 盒子上的下载器 Web / RPC
             └─ SFTP / SSH → 盒子上的种子目录（只读）
                            下载内容仍由远端下载器访问
```

## SFTP 和 SSH

用下面的内容替换[客户端配置](../clients/deluge.md)中的 `torrent_source`。从可信渠道核对主机公钥并提前写入 known_hosts。容器用户应只读挂载必要的密钥和主机公钥文件。

```yaml
torrent_source:
  mode: sftp
  host: box.example.org
  port: 22
  username: seeduser
  private_key_path: /run/ssh/id_ed25519
  known_hosts: /run/ssh/known_hosts
  root: /home/seeduser/.config/deluge/state
  pool_size: 2
```

`root` 是远端路径，私钥和 known_hosts 是 ympt 看到的路径。只提供 SFTP 子系统的帐号用 `sftp`。改为 `ssh` 时需要服务器允许执行只读 cat。连接失败先检查权限和主机公钥，避免直接删除 known_hosts。

## WebDAV 与 FTPS

```yaml
torrent_source:
  mode: webdav
  url: https://box.example.org/webdav/rtorrent-session
  username: seeduser
  password: "${WEBDAV_PASSWORD}"
  path_mappings:
    - from: /home/seeduser/.session
      to: /
```

WebDAV 的 `to` 以服务暴露的路径为准。显式 TLS 的 FTP 使用 `mode: ftps`，填写 host、port、username、password 和 root。私有证书使用 `ca_file` 指定 PEM 根证书。明文 FTP 只适合隔离测试。网络路径配置完后执行 `ympt config check`，至少用一项完种任务验证读取。

仅能读取种子文件并不能创建[硬链接](../advanced.md#硬链接)，该功能要求 ympt 能直接访问实际数据。

## Windows 连接 Linux

远端 SSH、SFTP、FTP、FTPS 和 WebDAV 的目录用正斜杠，使用完整路径，避免 `~/`。未配置映射且下载器给出绝对路径时，`root` 下只拼接种子文件名。配置映射时按完整目录边界取最长前缀。`link_dir` 填下载器看到的路径，例如 `/downloads/links`。Windows CLI 通过 `data_path_mappings` 将 `/downloads` 映射至本机可见的 `Z:\downloads`，共享存储需支持硬链接。

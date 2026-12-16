# Clients and Docker

## Client access

| Client | Connection | Torrent metadata |
| --- | --- | --- |
| qBittorrent 4/5 | Web UI base URL | WebAPI piece hashes or export, optionally BT_backup |
| Transmission 3/4 | RPC with authentication | Map the exact torrentFile path, including case |
| Deluge 2 | Web UI connected to the right daemon | Mount the daemon state directory read-only |
| rTorrent | Protected XML-RPC or private SCGI | Check loaded files or the session directory |

Use one ID per instance. See the [client examples](../clients/index.md) for YAML and the [full template](https://github.com/YemaPT/ympt-cli/blob/main/examples/full.yaml) for overrides. Protect configuration and environment files. Never share output from `--reveal`.

## Container deployment

Create a directory for state and mount it at `/root/.ympt`. Start with a one-off configuration command. In a Linux shell:

```sh
mkdir -p ympt-data
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD/ympt-data:/root/.ympt" ghcr.io/yemapt/ympt-cli:latest config init --template
```

Edit the host file. Pass required variables to the container. On a shared Docker network use the client service name, since loopback refers to the ympt container itself. To reach a container from the host, use its published port. For a client on the host, use an address reachable from inside the container.

Set `daemon.tasks.seed.enabled` to false while testing. Use the [Compose example](../deployment/docker.md) and run `docker compose run --rm ympt seed --dry-run` before starting the daemon.

Use `torrent_source.path_mappings` for .torrent metadata and `data_path_mappings` for actual content. The source path belongs to the download client. The destination belongs to ympt. SSH and SFTP require a verified known_hosts entry. Remote metadata alone cannot create local hard links.

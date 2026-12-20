# Docker 与 Compose

`ympt daemon` 默认同时启动自动巡检和 [Web 管理台](../guide/web.md#docker-与-nas)（监听 `0.0.0.0:28732`）。若只需无头巡检，将 `command` 改为 `["daemon", "--no-web"]` 并移除 `ports`。

## 使用预构建镜像

在空目录创建 `compose.yaml`。默认使用最新正式版。也可以使用 Release 页列出的确切版本以便回滚。

```yaml
services:
  ympt:
    image: ghcr.io/yemapt/ympt-cli:latest
    user: "${YMPT_USER}"
    ports:
      - "28732:28732"
    environment:
      TZ: Asia/Shanghai
      YEMAPT_AUTH_KEY: "${YEMAPT_AUTH_KEY}"
      QB_NAS_PASSWORD: "${QB_NAS_PASSWORD}"
    volumes:
      - ./ympt-data:/root/.ympt
    command: ["daemon"]
    restart: unless-stopped
    stop_grace_period: 2m
```

先创建可写的状态目录，设置环境变量或用受保护的本地 .env 文件提供凭据。该示例会把环境变量传入容器，具有 Docker 管理权限的用户可能读取它们。不要提交 .env 文件。

```sh
mkdir -p ympt-data
export YMPT_USER="$(id -u):$(id -g)"
docker compose pull
docker compose run --rm ympt config init --template
```

已有配置时跳过最后一步。编辑 `./ympt-data/config.yaml`，核对下载器地址，将 `daemon.tasks.seed.enabled` 暂设为 `false`。模板中的 127.0.0.1 只指向容器自身。若使用仓库自带的 compose.yaml，另设 `YMPT_IMAGE=ghcr.io/yemapt/ympt-cli:latest` 并补充变量传递或挂载凭据文件。

```sh
docker compose run --rm ympt config check
docker compose run --rm ympt seed --dry-run
```

核对预演后再开启周期任务。若启用 `run_on_start`，启动时会立即执行。后续升级使用 `docker compose pull` 和 `docker compose up -d --no-build`。

```sh
docker compose up -d --no-build
docker compose logs -f ympt
docker compose exec ympt ympt daemon --health
```

## 本地构建与离线镜像

在仓库根目录运行 `docker compose build`。已持有离线镜像时可用 `docker load -i image.tar` 导入，设置 `YMPT_IMAGE` 为实际导入标签，并使用仓库的 `docker compose up -d --no-build --pull never`。

## 状态与权限

镜像包含可写临时目录和时区数据，仓库的 Compose 默认使用 UTC，可设置 `TZ=Asia/Shanghai`。只读根文件系统运行时请加 `--tmpfs /tmp:rw,mode=1777`。SSH 公钥文件可只读挂载到 `/run/ssh/known_hosts` 并将 `torrent_source.known_hosts` 指向该路径。

空目录首次启动会写入入门模板并待机。配置文件权限为 0600。仓库的 Compose 默认以容器内 root 运行，Linux 上建议预先创建可写的 ympt-data 目录并按上例指定宿主机用户，这样普通用户也能编辑模板。编辑宿主机 `./ympt-data/config.yaml`，确保 URL 从容器内可达。保存触发在线检查，失败会显示 unhealthy 并保留上次有效配置。支持 SIGHUP 重读，SIGINT / SIGTERM 等待当前注入步骤结束。出站通知默认只在变更或失败时发送。详见[通知和入站回调](../advanced.md)。程序使用 PID 文件锁和单次写入锁。容器内升级请重新构建或拉取镜像。

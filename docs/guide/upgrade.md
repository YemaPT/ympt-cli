# 升级与切换渠道

先查看 [Releases](https://github.com/YemaPT/ympt-cli/releases) 是否已有 Latest。只有预览版时使用 `--channel dev`。

默认使用正式版。可在配置中写入 `upgrade.channel: dev` 跟踪某一预览渠道，命令行的 `--channel` 仅对当前调用生效。显式切回 stable 可从预览版回退到最近的正式版。旧配置的 `allow_prerelease: true` 仍可用于跨渠道选择最高版本，设置渠道后以渠道为准。分支查询最多检查最近 1000 个发布。正式版有可信公钥时，先验证 Minisign 签名，再校验文件 SHA-256 和候选程序版本，镜像可覆盖全部下载。无公钥或选择预览渠道时仍从 GitHub 直取校验和。详见[签名与换钥](../releasing.md#发布签名)。

## 预览版

```sh
ympt upgrade --channel dev --check
ympt upgrade --channel dev
```

检查结果包含目标版本和发布说明。核对后再运行第二条命令。dev.3 仍使用旧文件名，需按[新版安装说明](./installation.md)覆盖一次。升级后重启正在运行的 daemon。容器用户请拉取新镜像并重新创建容器。

## 正式版发布后

届时使用 `ympt upgrade --channel stable --check` 检查正式版，再用 `ympt upgrade --channel stable` 切换。固定版本用 `--version` 指定带 v 的标签，不能同时传渠道。只有在确认版本兼容性和备份后才考虑强制回退。

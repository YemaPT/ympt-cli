---
layout: home
title: 使用手册
hero:
  name: ympt-cli
  text: 用已有文件在 YemaPT 辅种
  tagline: 连接四款下载器，按分片匹配。先预演，再确认添加。
  image:
    src: /logo.png
    alt: 终端窗口中的 YemaPT 小马
  actions:
    - theme: brand
      text: 第一次辅种
      link: /guide/getting-started
    - theme: alt
      text: 安装与升级
      link: /guide/installation
    - theme: alt
      text: Docker 部署
      link: /deployment/docker
features:
  - title: 连接下载器
    details: 选择 qBittorrent、Transmission、Deluge 或 rTorrent，按实例核对地址和种子目录。
    link: /clients/
    linkText: 对比四款下载器
  - title: 保护已有数据
    details: 了解哪些命令只读、何时需要重校验，以及切换账号对原任务的影响。
    link: /concepts/safety
    linkText: 查看操作影响
  - title: 设置自动巡检
    details: 先验证单次执行，再接入定时任务、下载完成回调和变更通知。
    link: /features/daemon
    linkText: 配置守护进程
---

## 辅种预演

![三项合成任务的真实预演报告，仅一项匹配](/terminal.svg)

## 常用入口

[从旧版迁移](./guide/migration.md) · [容器路径](./deployment/paths.md) · [硬链接](./advanced.md#硬链接) · [配置参考](./reference/config.md) · [脚本与 Agent](./reference/json.md) · [贡献指南](./development/index.md)

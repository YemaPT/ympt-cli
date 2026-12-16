# 贡献与测试

## 反馈问题

在[问题列表](https://github.com/YemaPT/ympt-cli/issues)先搜索相同现象。使用[安装与配置](https://github.com/YemaPT/ympt-cli/issues/new?template=setup.yml)、[故障](https://github.com/YemaPT/ympt-cli/issues/new?template=bug.yml)或[功能建议](https://github.com/YemaPT/ympt-cli/issues/new?template=feature.yml)模板。不公开配置、密钥、真实目录或种子文件。安全问题按[安全策略](https://github.com/YemaPT/ympt-cli/blob/main/SECURITY.md)私下报告。

## 参与开发

从 dev 建立分支。Rust 1.89+、Python 3.11+ 和平台 C 工具链可运行基本测试。普通 PR 使用合成数据，不需要站点账号。

```sh
make test
make security
```

远程协议变更运行 `make remote`。路径映射和客户端写入变更验证 `make docker`。请在 PR 中说明平台、配置兼容性和失败后如何恢复。测试依赖参见[贡献指南](https://github.com/YemaPT/ympt-cli/blob/main/CONTRIBUTING.md)，详细矩阵见[验收记录](https://github.com/YemaPT/ympt-cli/blob/main/TESTING.md)。

## 编辑文档

在项目根目录使用 Node.js 22.20 或更高兼容版本。站点源码在 docs，文档构建独立于 Rust。

```sh
npm ci --prefix docs --ignore-scripts
npm run dev --prefix docs
```

提交前运行 `npm run build --prefix docs`。更新行为时同时修改例子、测试和[更新记录](https://github.com/YemaPT/ympt-cli/blob/main/CHANGELOG.md)。[维护者发布说明](../releasing.md)包含测试凭据隔离和签名步骤。

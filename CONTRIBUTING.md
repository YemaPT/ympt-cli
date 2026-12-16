# 贡献指南

## 改进文档

中文手册与英文指南都在 docs 目录。请使用 Node.js 22.20+ 或 24，在仓库根目录运行 `make docs` 检查依赖、排版、静态构建和链接，再用 `npm run dev --prefix docs` 预览。运行 `cargo build --locked` 后执行 `python3 ci/test_doc_examples.py`，需要 Docker Compose。终端示例仅用合成数据，运行 `python3 ci/terminal_demo.py` 更新。请勿提交 node_modules、站点缓存或生成的 dist。

## 代码与测试

使用 Rust 1.89 或更高版本、C 工具链和 Python 3.11 或更高版本。建议在临时目录运行本地夹具。普通开发无需站点账号。

```sh
make test
make security
make remote
make docker
```

`make test` 包括格式、Clippy、单测、CLI 黑盒、升级脚本、版本规则和万条缓存测试。安装 `asyncssh pyftpdlib pyopenssl pexpect` 后可执行远程协议和终端测试。Linux Docker 测试依赖 Docker、musl 工具链、四款下载器和 python3-libtorrent。参考 [TESTING.md](TESTING.md) 和 [CI](.github/workflows/ci.yml)。`make security` 在 Linux x86_64 上下载校验过的工具，其他平台可设置 `USE_LOCAL_TOOLS=1` 使用已安装的 Gitleaks、cargo-audit、actionlint。

`make fuzz-smoke` 运行有限次随机输入。持续覆盖率模糊测试需安装 nightly 和 cargo-fuzz，运行 `cargo +nightly fuzz run bencode`。发现异常后将最小化、合成的输入转为固定回归用例，勿上传真实种子或私有路径。

提交前明确影响范围、配置迁移和失败恢复。协议变更请说明支持的客户端版本、宿主机与容器路径，保留旧站点兼容性。保持同步调用，所有网络访问设置超时，优先强类型配置。正常结果写 stdout，日志与错误写 stderr。新行为需要覆盖 JSON 和失败场景。

普通 PR 不需要也不应使用正式签名私钥或站点密钥。敏感问题请按 [SECURITY.md](SECURITY.md) 私下报告。仓库保护和发布流程见[发布指南](docs/releasing.md)。

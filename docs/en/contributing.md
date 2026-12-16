# Contributing

Start from dev. Rust 1.89+, a C toolchain and Python 3.11+ are needed for the basic tests. Run `make test` and `make security`. Changes to remote protocols also need `make remote`. Use `make docker` for client writes or path mapping. Use synthetic data and never attach account credentials, torrents or raw logs.

Report bugs via [Issues](https://github.com/YemaPT/ympt-cli/issues/new/choose). Include the version, operating system, client type, redacted error and exit code. Follow the [private reporting policy](https://github.com/YemaPT/ympt-cli/blob/main/SECURITY.md) for security issues.

Edit documentation under docs. Run `npm ci --prefix docs --ignore-scripts` and `npm run build --prefix docs` before sending a pull request. The [maintainer guide](../releasing.md) covers release checks and signing.

PYTHON ?= python3
.DEFAULT_GOAL := test
TARGET ?= $(shell uname -m | sed 's/^arm64$$/aarch64/')-unknown-linux-musl
export YMPT_BIN ?= target/debug/ympt

.PHONY: ui browser test security remote docker fuzz-smoke docs
ui:
	$(PYTHON) ui/package.py
	cargo build --locked

browser:
	cargo build --locked
	$(PYTHON) tests/browser.py -v

test:
	$(PYTHON) ui/package.py --check
	$(PYTHON) ci/test_preview_install.py
	cargo fmt --check
	cargo clippy --locked --all-targets -- -D warnings
	cargo test --locked
	cargo build --locked
	$(PYTHON) ci/test_version.py
	$(PYTHON) ci/test_security.py
	$(PYTHON) tests/integration.py -v
	$(PYTHON) tests/web.py -v
	cargo check --locked --no-default-features
	$(PYTHON) tests/benchmark.py
	sh tests/install.sh

docs:
	npm ci --prefix docs --ignore-scripts --no-audit --no-fund --fetch-retries=3 --fetch-timeout=45000
	npm audit --prefix docs --audit-level=high
	npm run lint --prefix docs
	npm run build --prefix docs
	$(PYTHON) ci/check_docs.py

remote:
	cargo build --locked
	$(PYTHON) tests/remote.py -v
	$(PYTHON) tests/interactive.py -v

security:
	bash ci/security.sh gitleaks
	bash ci/security.sh cargo-audit
	bash ci/security.sh actionlint

docker: export YMPT_IMAGE = ympt:ci
docker: export YMPT_TR_IMAGE = ympt-clients:ci
docker: export YMPT_BT_IMAGE = ympt-clients:ci
docker: export YMPT_BIN = target/$(TARGET)/debug/ympt
docker:
	cargo build --locked --target $(TARGET)
	docker build -f ci/Dockerfile.clients -t $(YMPT_BT_IMAGE) ci
	docker build -t $(YMPT_IMAGE) .
	$(PYTHON) tests/docker_paths.py -v
	$(PYTHON) tests/docker_clients.py -v
	YMPT_TEST_LINKS=1 $(PYTHON) tests/docker_paths.py -v
	YMPT_TEST_LINKS=1 $(PYTHON) tests/docker_clients.py -v

fuzz-smoke:
	cargo run --locked --manifest-path fuzz/Cargo.toml --bin bencode -- -runs=5000

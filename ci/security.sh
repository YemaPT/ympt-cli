#!/usr/bin/env bash
# GitHub-hosted Ubuntu x86_64. Set USE_LOCAL_TOOLS=1 for preinstalled tools.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

install_tool() {
  local url=$1 sha=$2 member=$3
  if [[ ${USE_LOCAL_TOOLS:-0} == 1 ]]; then return; fi
  curl -fsSL --proto '=https' --proto-redir '=https' --connect-timeout 10 --max-time 90 --retry 2 \
    "https://github.com/$url" -o "$tmp/tool.tgz"
  echo "$sha  $tmp/tool.tgz" | sha256sum -c -
  tar -xOzf "$tmp/tool.tgz" "$member" > "$tmp/${member##*/}"
  chmod 700 "$tmp/${member##*/}"
  export PATH="$tmp:$PATH"
}

case "${1:-}" in
  gitleaks)
    install_tool gitleaks/gitleaks/releases/download/v8.30.1/gitleaks_8.30.1_linux_x64.tar.gz \
      551f6fc83ea457d62a0d98237cbad105af8d557003051f41f3e7ca7b3f2470eb gitleaks
    test "$(git rev-parse --is-shallow-repository)" = false
    gitleaks git --config .gitleaks.toml --redact=100 --ignore-gitleaks-allow \
      --gitleaks-ignore-path "$tmp" --log-opts="--full-history -m HEAD" .
    ;;
  cargo-audit)
    install_tool rustsec/rustsec/releases/download/cargo-audit/v0.23.0/cargo-audit-x86_64-unknown-linux-gnu-v0.23.0.tgz \
      b77993532b253fcbf550996d7716465ec3d734d4e74e7f87bfb65a19add0fb59 \
      cargo-audit-x86_64-unknown-linux-gnu-v0.23.0/cargo-audit
    lock=$PWD/Cargo.lock
    (cd "$tmp" && cargo-audit audit --file "$lock")
    ;;
  actionlint)
    install_tool rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_linux_amd64.tar.gz \
      8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8 actionlint
    # v1.7.12 predates GitHub's queue option. Validate that line separately.
    for file in .github/workflows/*.yml .github/workflows/*.yaml; do
      [[ -f "$file" ]] || continue
      if [[ "$file" == .github/workflows/release.yml ]]; then
        grep -Fxq '  queue: max' "$file"
        sed '/^  queue: max$/d' "$file" | actionlint -stdin-filename "$file" -
      else
        actionlint "$file"
      fi
    done
    ;;
  *) echo 'Expected gitleaks, cargo-audit or actionlint' >&2; exit 2 ;;
esac

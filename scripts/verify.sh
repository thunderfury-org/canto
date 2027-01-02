#!/usr/bin/env bash
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

# Fail-fast syntax, line-budget, assertion, and formatting checks
bash -n scripts/*.sh scripts/netns/*.sh
./scripts/check-file-lines.sh
./scripts/check-test-assertions.sh
cargo fmt --all -- --check

# Rust lint & full test suite
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features

# Web Studio full verification (format:check, svelte-check, unit tests, UI tests, build)
npm --prefix web run verify

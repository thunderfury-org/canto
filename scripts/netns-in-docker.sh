#!/usr/bin/env bash
set -euo pipefail

# Runs scripts/netns-check.sh inside a privileged Docker container so non-root
# Linux dev hosts with Docker access can execute the full netns E2E suite locally.

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

if ! command -v docker >/dev/null 2>&1; then
    echo "ERROR: docker is required to run scripts/netns-in-docker.sh" >&2
    exit 1
fi

image="${NETNS_DOCKER_IMAGE:-ubuntu:24.04}"
canto_bin="${CANTO_BIN:-$repo_root/target/debug/canto}"

if [[ ! -x "$canto_bin" ]]; then
    echo "==> Building debug canto binary..." >&2
    cargo build
fi

rel_bin="${canto_bin#"$repo_root"/}"
if [[ "$rel_bin" == "$canto_bin" ]]; then
    echo "ERROR: CANTO_BIN ($canto_bin) must live inside the repository root ($repo_root)" >&2
    exit 1
fi

echo "==> Running netns-check.sh in privileged container ($image)..." >&2
exec docker run --rm --privileged \
    -v "$repo_root:/workspace" \
    -w /workspace \
    -e "CANTO_BIN=/workspace/$rel_bin" \
    -e "SING_BOX_VERSION=${SING_BOX_VERSION:-}" \
    -e "KEEP_NETNS=${KEEP_NETNS:-0}" \
    "$image" \
    bash -c '
        set -euo pipefail
        export DEBIAN_FRONTEND=noninteractive
        apt-get update -qq
        apt-get install -y -qq nftables iproute2 python3 curl procps ca-certificates >/dev/null
        exec ./scripts/netns-check.sh
    '

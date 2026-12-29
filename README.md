# canto

canto is a lightweight transparent proxy and configuration orchestrator designed specifically for sing-box.

Built in Rust as a single static binary, canto separates static **bootstrap config** (`canto.toml`) from managed **gateway config** (`work_dir/gateway.json`), loads a complete sing-box JSON, overlays gateway tproxy inbounds, installs nftables capture for LAN and local traffic, supervises the sing-box process, and ships an embedded **Web Studio & Gateway Console** UI.

For the in-depth architectural breakdown and design principles, see [docs/DESIGN.md](docs/DESIGN.md) and [ADR 0030](docs/adr/0030-gateway-console-and-managed-config.md).

## Key Features

- **Bootstrap / Gateway Config Separation**: `canto.toml` holds only `[canto].work_dir` and `[web]` bootstrap flags (`studio`, `gateway`, `wan_access`, `listen`). All gateway parameters live in `work_dir/gateway.json` (legacy `[singbox]` / `[network]` sections in `canto.toml` are rejected with a migration error).
- **Built-in Gateway Console (Web-first)**: Single embedded Svelte 5 UI serving 3 adaptive modes (`studio` only, `gateway` only, or hybrid). Supports private-network initial password setup (`work_dir/auth.json`), a 5-step initialization wizard, layered online config editing with nft preview and rollback, ops refresh, binary updates, and in-memory SSE logs.
- **Source Overlay**: Loads a complete sing-box JSON from a local file or HTTP(S) URL, replaces `inbounds` with mixed/tproxy/dns listeners, writes `route.default_mark`, and disables `auto_detect_interface`. URL sources refresh on an interval; a failed refresh keeps the current process and nftables rules.
- **Atomic Network Orchestration & Fail-safe Guard**: Default capture is tproxy with canto `nftables` (`table inet canto`) and policy routing. Protects proxy, `clash_api`, and (by default) console TCP ports from WAN. `NetworkGuard` rolls back firewall rules and policy routes on SIGINT/SIGTERM or process exit.
- **Web Studio**: Optional embedded config producer that assembles templates and node sources into token-protected `/sub/:token` endpoints. In hybrid mode, the Gateway Console can fill `singbox.source` from a local published profile in one click.
- **Zero Shell Dependencies**: Standalone Rust application without dependencies on bash, awk, sed, or busybox idiosyncrasies.

## Architecture

```
src/
├── main.rs            # Entry point and logging setup
├── lib.rs             # Public crate exports
├── cli/               # CLI args, run (--gateway-web), status, refresh, config, singbox
├── config/            # Bootstrap canto.toml, managed gateway.json, source cache & overlay
├── singbox/           # sing-box binary download, SHA256 verification, safe extract & versioning
├── control/           # Local gateway control socket (canto.sock), lifecycle, logs & single-flight
├── network/           # cn_ip.txt, LAN CIDR, diagnostics, nftables, policy routes & NetworkGuard
├── supervisor/        # Process supervision, 4-state gateway loop, tiered apply & binary switch
├── web/               # Shared Axum server, auth_store, /api/gateway/*, Web Studio & static assets
└── error.rs           # Unified error handling (thiserror)
```

## Quick Start

### 1. Build

```bash
npm --prefix web run build
cargo build --release
```

### 2. Zero-config Gateway Console (`--gateway-web`)

Start the Gateway Console without creating a config file first, then visit `http://<lan-ip>:5800` from a private network to set the admin password and complete the 5-step initialization wizard:

```bash
cargo run -- run --gateway-web
```

Or initialize a bootstrap `canto.toml` first:

```bash
cargo run -- config init
```

Enable `[web].enabled = true` and choose your mode via `studio = true/false` and `gateway = true/false` (hybrid mode supports both on the same port). For OpenWrt production deployments, see [deploy/openwrt/canto.toml.example](deploy/openwrt/canto.toml.example) and [docs/openwrt-gateway.md](docs/openwrt-gateway.md).

### 3. Check Status & Run

```bash
cargo run -- status
cargo run -- run
# Pure proxy mode (skip nftables and policy routing):
cargo run -- run --no-network
```

### 4. Docker (Web Studio server-only mode)

Pre-built multi-arch (`linux/amd64`, `linux/arm64`) images for Web Studio server-only mode (`studio = true`, `gateway = false`, `web.enabled = true`, with `sing-box` 1.14 included for online config checking) are published to GHCR:

- `latest` / `vX.Y.Z`: stable release tags (`v*`)
- `edge`: latest `main` branch build

```bash
docker run -d \
  --name canto-studio \
  -p 5800:5800 \
  -e CANTO_ADMIN_TOKEN=change-me-to-a-strong-password \
  -v "$(pwd)/data:/data" \
  ghcr.io/thunderfury-org/canto:latest
```

Optional bootstrap environment overrides (applied after loading `canto.toml`): `CANTO_WORK_DIR`, `CANTO_WEB_ENABLED`, `CANTO_WEB_STUDIO`, `CANTO_WEB_GATEWAY`, `CANTO_WEB_WAN_ACCESS`, `CANTO_WEB_LISTEN`, `CANTO_ADMIN_TOKEN`, `CANTO_PUBLIC_URL`, `CANTO_WEB_SOURCE_REFRESH_TTL_SECS`. You can also mount a custom bootstrap config to `/etc/canto/canto.toml`.

## Subcommands

- `canto run [--no-network] [--gateway-web]`: Run the gateway supervisor and/or built-in Web UI.
- `canto status`: Inspect sing-box binary availability, lifecycle state, source/cn_ip observability, and diagnostics.
- `canto refresh [source|cn-ip] [--force]`: Trigger an immediate refresh on the running gateway via `canto.sock`.
- `canto singbox check|install|update|rollback`: Inspect, offline-install, safely update (two-phase swap with 10s health window and automatic rollback), or roll back the managed sing-box binary.
- `canto config generate|check|init|dump-nft|update-cn-ip`: Manage bootstrap/runtime configs, validate syntax, preview nftables rules, and update `cn_ip.txt`.
- `canto clean-network`: Emergency manual teardown of canto nftables table and policy routes.

## Gateway check without a router

Unit tests and `canto config dump-nft` do not send packets. `scripts/netns-check.sh` builds a LAN/gateway/WAN topology with network namespaces and checks tproxy hijack, CN/port bypass, local output, WAN port reject, leftover rollback, HTTP(S) source fetch, last-good cache, and refresh. CI runs this on every pull request.

On Linux as root:

```bash
sudo ./scripts/netns-check.sh
```

From macOS with OrbStack:

```bash
docker run --rm --privileged -e CARGO_TARGET_DIR=/tmp/canto-target \
  -v "$PWD":/src -w /src rust:bookworm bash scripts/netns-check.sh
```

## Documentation

Detailed technical documentation is available under `docs/`:
- [System Architecture & Design Document (docs/DESIGN.md)](docs/DESIGN.md)
- [OpenWrt Production Gateway Guide (docs/openwrt-gateway.md)](docs/openwrt-gateway.md)
- [Transparent inbound selection (docs/INBOUND.md)](docs/INBOUND.md)
- [Replace ShellCrash on a test Linux gateway (docs/linux-test-gateway.md)](docs/linux-test-gateway.md)

## License

MIT

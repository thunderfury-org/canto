# canto

canto is a lightweight transparent proxy and configuration orchestrator designed specifically for sing-box.

Built in Rust as a single static binary, canto loads a complete sing-box JSON, overlays gateway tproxy inbounds, installs nftables capture for LAN and local traffic, and supervises the sing-box process.

For the in-depth architectural breakdown and design principles, see [docs/DESIGN.md](docs/DESIGN.md).

## Key Features

- **Source overlay**: Loads a complete sing-box JSON from a local file or HTTP(S) URL, replaces `inbounds` with mixed/tproxy/dns listeners, writes `route.default_mark`, and disables `auto_detect_interface`. URL sources refresh on an interval; a failed refresh keeps the current process and nftables rules.
- **Process Supervision**: Manages sing-box lifecycle with asynchronous streaming logs, configuration pre-flight validation, and graceful termination handling.
- **Atomic Network Orchestration**: Default capture is tproxy with canto `nftables` and policy routing. `bypass_cn` returns CN destinations in nft before tproxy, using `work_dir/cn_ip.txt`.
- **Fail-safe Network Guard**: Implements RAII-based cleanup ensuring firewall rules and routing policies are rolled back on SIGINT/SIGTERM or process exit.
- **Web Studio**: Optional embedded UI that assembles templates and node sources into token-protected `/sub/:token` endpoints. A gateway can set `[singbox].source` to that URL. URL refresh keeps nftables in place; identical overlayed JSON does not restart sing-box.
- **Zero Shell Dependencies**: Standalone Rust application without dependencies on bash, awk, sed, or busybox idiosyncrasies.

## Architecture

```
src/
├── main.rs            # Entry point, CLI dispatcher, and logging setup
├── lib.rs             # Public crate exports
├── cli/               # Command-line definitions (clap derive)
│   ├── mod.rs
│   └── args.rs
├── config/            # Configuration management
│   ├── mod.rs
│   ├── settings.rs    # canto settings (canto.toml)
│   └── overlay.rs     # Runtime inbound / default_mark overlay
├── singbox/           # sing-box binary download, SHA256 verification, safe extract & versioning
├── control/           # Local gateway control socket (canto.sock), scheduling & single-flight handle
├── network/           # Transparent proxy network orchestration
│   ├── mod.rs
│   ├── cnip.rs        # cn_ip.txt parse / download
│   ├── lan.rs         # LAN CIDR detection
│   ├── nftables.rs    # nftables ruleset generator and manager
│   ├── route.rs       # Policy routing manager (ip rule / ip route)
│   └── guard.rs       # RAII lifecycle guard for automatic rollback
├── supervisor/        # Child process supervision
│   ├── mod.rs
│   └── process.rs     # sing-box process runner, validator, and log stream
├── web/               # Optional Web Studio (Axum + embedded Svelte)
└── error.rs           # Unified error handling (thiserror)
```

## Quick Start

### 1. Build

```bash
cargo build --release
```

### 2. Initialize Configuration

Generate a default `canto.toml`:

```bash
cargo run -- config init
```

Point `[singbox].source` at a complete sing-box JSON file or an HTTP(S) URL that serves one, including a Web Studio `/sub/:token` endpoint.

Enable `[web]` in `canto.toml` and run `canto run` with `[network].enabled = false` to host Studio only.

### 3. Check Status

Verify your local sing-box environment and configuration:

```bash
cargo run -- status
```

### 4. Run

Launch canto in foreground with managed transparent proxying (ensure `[network].enabled = true` in `canto.toml`):

```bash
cargo run -- run
```

Or run in pure proxy mode without applying nftables rules:

```bash
cargo run -- run --no-network
```

### 5. Docker (Web Studio server-only mode)

Pre-built multi-arch (`linux/amd64`, `linux/arm64`) images for Web Studio server-only mode (`network.enabled = false`, `web.enabled = true`, with `sing-box` 1.14 included for online config checking) are published to GHCR:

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

Optional environment overrides (applied after loading `canto.toml`): `CANTO_WORK_DIR`, `CANTO_WEB_ENABLED`, `CANTO_WEB_LISTEN`, `CANTO_ADMIN_TOKEN`, `CANTO_PUBLIC_URL`, `CANTO_NETWORK_ENABLED`, `CANTO_SINGBOX_BINARY`. You can also mount a custom config to `/etc/canto/canto.toml`.

## Subcommands

- `canto run`: Overlay the source JSON, validate it, apply tproxy nftables, and supervise sing-box.
- `canto status`: Inspect sing-box binary availability, source/runtime config, and proxy parameters.
- `canto singbox check|install|update|rollback`: Inspect, offline-install, safely update (two-phase swap with 10s health window and automatic rollback), or roll back the managed sing-box binary.
- `canto config generate`: Load `source`, overlay inbounds / `default_mark`, and write `config_path`.
- `canto config check`: Validate sing-box configuration syntax using `sing-box check`.
- `canto config init`: Initialize a default `canto.toml`.
- `canto config dump-nft`: Print the tproxy nftables ruleset (reads `cn_ip.txt` if present; does not download).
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
- [Transparent inbound selection (docs/INBOUND.md)](docs/INBOUND.md)
- [Replace ShellCrash on a test Linux gateway (docs/linux-test-gateway.md)](docs/linux-test-gateway.md)

## License

MIT

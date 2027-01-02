#!/usr/bin/env bash
# Simulate a LAN gateway with network namespaces and verify canto tproxy
# hijack, CN/port bypass, local output, URL source fetch, last-good cache,
# and refresh.
#
# Requires Linux + root, nft, ip, python3, curl, and a sing-box binary.
#
# From macOS / OrbStack:
#   docker run --rm --privileged -e CARGO_TARGET_DIR=/tmp/canto-target \
#     -v "$PWD":/src -w /src rust:bookworm bash scripts/netns-check.sh
set -Eeuo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORKDIR="${WORKDIR:-/tmp/canto-netns-check}"
NS_LAN="canto-check-lan"
NS_GW="canto-check-gw"
NS_WAN="canto-check-wan"
LAN_GW="192.168.100.1"
LAN_HOST="192.168.100.2"
LAN_NET="192.168.100.0/24"
WAN_GW="1.2.3.1"
WAN_HOST="1.2.3.2"
WAN_CN="9.9.9.10"
WAN_PROXY="9.9.9.9"
WAN_FAKEIP="198.18.0.10"
WAN_NET="1.2.3.0/24"
WAN_V6_GW="2001:db9:1::1"
WAN_V6_HOST="2001:db9:1::2"
WAN_V6_PROXY="2606:4700:1::9"
WAN_V6_CN="2408:800:1::10"
WAN_V6_FAKEIP="fc00::10"
SING_BOX_VERSION="${SING_BOX_VERSION:-1.14.9}"
SOURCE_HTTP_PORT="18080"
REFRESH_SECS="2"

CANTO_PID=""
HTTP_PID=""
HTTP_8000_PID=""
HTTP_CN_PID=""
HTTP_FAKEIP_8000_PID=""
HTTP_V6_PROXY_PID=""
HTTP_V6_PROXY_8000_PID=""
HTTP_V6_CN_PID=""
HTTP_V6_FAKEIP_8000_PID=""
HTTP_V6_LAN_GUA_PID=""
HTTP_V6_LAN_ULA_PID=""
SOURCE_HTTP_PID=""
CANTO_BIN=""
SING_BOX=""
log() { printf '==> %s\n' "$*" >&2; }
fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
pass() { printf 'PASS: %s\n' "$*" >&2; }

on_err() {
    local status="$1" line="$2" cmd="$3"
    printf 'FAIL: netns-check aborted (exit %s) at line %s: %s\n' "$status" "$line" "$cmd" >&2
    if [[ -s "${WORKDIR:-}/canto.log" ]]; then
        echo '--- canto.log (tail) ---' >&2
        tail -n 120 "$WORKDIR/canto.log" >&2 || true
    fi
}

need_linux() {
    if [[ "$(uname -s)" != "Linux" ]]; then
        cat >&2 <<EOF
This check must run as root on Linux (nftables + netns).

On this Mac with OrbStack:

  docker run --rm --privileged -e CARGO_TARGET_DIR=/tmp/canto-target \
    -v "$ROOT":/src -w /src rust:bookworm bash scripts/netns-check.sh
EOF
        exit 2
    fi
    if [[ "$(id -u)" -ne 0 ]]; then
        fail "must run as root (or sudo)"
    fi
}

have() { command -v "$1" >/dev/null 2>&1; }

install_deps() {
    local missing=()
    for bin in ip nft python3 curl ss; do
        have "$bin" || missing+=("$bin")
    done
    if [[ ${#missing[@]} -eq 0 ]]; then
        return 0
    fi
    if have apt-get; then
        log "installing: ${missing[*]}"
        export DEBIAN_FRONTEND=noninteractive
        apt-get update -qq
        apt-get install -y -qq nftables iproute2 python3 curl iproute2 procps ca-certificates >/dev/null
    else
        fail "missing tools: ${missing[*]}"
    fi
}

arch_pair() {
    case "$(uname -m)" in
        x86_64 | amd64) echo "amd64" ;;
        aarch64 | arm64) echo "arm64" ;;
        *) fail "unsupported arch: $(uname -m)" ;;
    esac
}

download_sing_box_tar() {
    local tar="$1"
    local file="$WORKDIR/$tar"
    local rel="https://github.com/SagerNet/sing-box/releases/download/v${SING_BOX_VERSION}/${tar}"
    local mirrors=(
        "$rel"
        "https://ghfast.top/${rel}"
        "https://gh-proxy.com/${rel}"
        "https://mirror.ghproxy.com/${rel}"
    )
    local url
    for url in "${mirrors[@]}"; do
        log "downloading sing-box from ${url}"
        if curl -fL --retry 4 --retry-delay 2 --retry-all-errors --connect-timeout 20 \
            -o "$file" "$url"; then
            [[ -s "$file" ]] && return 0
        fi
    done
    return 1
}

ensure_sing_box() {
    if [[ -n "${SING_BOX:-}" && -x "${SING_BOX}" ]]; then
        echo "$SING_BOX"
        return 0
    fi
    if have sing-box; then
        command -v sing-box
        return 0
    fi
    local arch tar dest
    arch="$(arch_pair)"
    dest="$WORKDIR/sing-box"
    if [[ -x "$dest" ]]; then
        echo "$dest"
        return 0
    fi
    tar="sing-box-${SING_BOX_VERSION}-linux-${arch}.tar.gz"
    if ! download_sing_box_tar "$tar"; then
        log "set SING_BOX to a local sing-box binary if GitHub is unreachable"
        return 1
    fi
    tar -xzf "$WORKDIR/$tar" -C "$WORKDIR"
    cp "$WORKDIR/sing-box-${SING_BOX_VERSION}-linux-${arch}/sing-box" "$dest"
    chmod +x "$dest"
    echo "$dest"
}

ensure_canto() {
    if [[ -n "${CANTO_BIN:-}" && -x "${CANTO_BIN}" ]]; then
        echo "$CANTO_BIN"
        return
    fi
    local target_dir="${CARGO_TARGET_DIR:-$ROOT/target}"
    if [[ -x "$target_dir/debug/canto" ]]; then
        echo "$target_dir/debug/canto"
        return
    fi
    if [[ -x "$target_dir/release/canto" ]]; then
        echo "$target_dir/release/canto"
        return
    fi
    if have cargo; then
        log "building canto"
        (cd "$ROOT" && cargo build --quiet >&2)
        echo "$target_dir/debug/canto"
        return
    fi
    fail "canto binary not found; set CANTO_BIN or run on a rust image"
}

stop_pid() {
    local pid="${1:-}"
    [[ -n "$pid" ]] || return 0
    if kill -0 "$pid" 2>/dev/null; then
        kill -TERM "$pid" 2>/dev/null || true
        local i
        for i in $(seq 1 20); do
            kill -0 "$pid" 2>/dev/null || break
            sleep 0.2
        done
        if kill -0 "$pid" 2>/dev/null; then
            kill -KILL "$pid" 2>/dev/null || true
        fi
        wait "$pid" 2>/dev/null || true
    fi
}

cleanup() {
    stop_pid "${CANTO_PID:-}"
    CANTO_PID=""
    stop_pid "${HTTP_PID:-}"
    HTTP_PID=""
    stop_pid "${HTTP_8000_PID:-}"
    HTTP_8000_PID=""
    stop_pid "${HTTP_CN_PID:-}"
    HTTP_CN_PID=""
    stop_pid "${HTTP_FAKEIP_8000_PID:-}"
    HTTP_FAKEIP_8000_PID=""
    stop_pid "${HTTP_V6_PROXY_PID:-}"
    HTTP_V6_PROXY_PID=""
    stop_pid "${HTTP_V6_PROXY_8000_PID:-}"
    HTTP_V6_PROXY_8000_PID=""
    stop_pid "${HTTP_V6_CN_PID:-}"
    HTTP_V6_CN_PID=""
    stop_pid "${HTTP_V6_FAKEIP_8000_PID:-}"
    HTTP_V6_FAKEIP_8000_PID=""
    stop_pid "${HTTP_V6_LAN_GUA_PID:-}"
    HTTP_V6_LAN_GUA_PID=""
    stop_pid "${HTTP_V6_LAN_ULA_PID:-}"
    HTTP_V6_LAN_ULA_PID=""
    stop_pid "${SOURCE_HTTP_PID:-}"
    SOURCE_HTTP_PID=""
    ip netns exec "$NS_GW" nft delete table inet masq 2>/dev/null || true
    for ns in "$NS_LAN" "$NS_GW" "$NS_WAN"; do
        ip netns del "$ns" 2>/dev/null || true
    done
    ip link del veth-lan 2>/dev/null || true
    ip link del veth-wan 2>/dev/null || true
}

setup_netns() {
    ip netns add "$NS_LAN"
    ip netns add "$NS_GW"
    ip netns add "$NS_WAN"

    ip link add veth-lan type veth peer name veth-lan-gw
    ip link set veth-lan netns "$NS_LAN"
    ip link set veth-lan-gw netns "$NS_GW"

    ip link add veth-wan type veth peer name veth-wan-gw
    ip link set veth-wan netns "$NS_WAN"
    ip link set veth-wan-gw netns "$NS_GW"

    ip netns exec "$NS_LAN" bash -c "
        ip link set lo up
        ip addr add ${LAN_HOST}/24 dev veth-lan
        ip -6 addr add fd00:100::2/64 dev veth-lan nodad
        ip link set veth-lan up
        ip route add default via ${LAN_GW}
        ip -6 route add default via fd00:100::1
    "
    ip netns exec "$NS_GW" bash -c "
        ip link set lo up
        ip addr add ${LAN_GW}/24 dev veth-lan-gw
        ip -6 addr add fd00:100::1/64 dev veth-lan-gw nodad
        ip link set veth-lan-gw up
        ip addr add ${WAN_GW}/24 dev veth-wan-gw
        ip link set veth-wan-gw up
        ip route add default via ${WAN_HOST}
        sysctl -qw net.ipv4.conf.all.src_valid_mark=1
    "
    ip netns exec "$NS_WAN" bash -c "
        ip link set lo up
        ip addr add ${WAN_HOST}/24 dev veth-wan
        ip addr add ${WAN_PROXY}/32 dev veth-wan
        ip addr add ${WAN_CN}/32 dev veth-wan
        ip addr add ${WAN_FAKEIP}/32 dev veth-wan
        ip link set veth-wan up
    "
}

setup_masquerade() {
    ip netns exec "$NS_GW" nft -f - <<'NFT'
table inet masq {
    chain postrouting {
        type nat hook postrouting priority srcnat; policy accept;
        ip saddr 192.168.100.0/24 tcp dport 8000 oifname "veth-wan-gw" masquerade
        ip saddr 192.168.100.0/24 ip daddr 9.9.9.10 oifname "veth-wan-gw" masquerade
    }
}
NFT
}

source_json() {
    local level="$1"
    local fakeip_cidr="${2:-198.18.0.0/16}"
    local clash_port="${3:-9090}"
    cat <<JSON
{
  "log": { "level": "${level}", "timestamp": true },
  "dns": {
    "servers": [
      { "tag": "dns_direct", "type": "udp", "server": "223.5.5.5" },
      { "tag": "dns_fakeip", "type": "fakeip", "inet4_range": "${fakeip_cidr}", "inet6_range": "fc00::/64" }
    ],
    "rules": [
      { "query_type": ["A", "AAAA"], "server": "dns_fakeip" }
    ],
    "final": "dns_direct"
  },
  "experimental": {
    "clash_api": {
      "external_controller": "0.0.0.0:${clash_port}"
    }
  },
  "outbounds": [{ "type": "direct", "tag": "direct" }],
  "route": {
    "final": "direct",
    "default_domain_resolver": "dns_direct",
    "rule_set": [{
      "tag": "cnip",
      "type": "inline",
      "rules": [{ "ip_cidr": ["${WAN_CN}/32"] }]
    }],
    "rules": [
      { "action": "sniff" },
      { "ip_cidr": ["${WAN_CN}/32"], "action": "reject" },
      { "port": 8000, "action": "reject" },
      { "rule_set": ["cnip"], "outbound": "direct" }
    ]
  }
}
JSON
}

write_test_hosts() {
    printf '192.168.100.42 canto-local.test\n' >"$WORKDIR/test.hosts"
}

query_dns_a() {
    local server="$1"
    local domain="$2"
    local expected_ip="$3"
    ip netns exec "$NS_LAN" python3 - "$server" "$domain" "$expected_ip" <<'PY'
import ipaddress, socket, struct, sys

server, domain, expected = sys.argv[1], sys.argv[2], sys.argv[3]
family = socket.AF_INET6 if ":" in server else socket.AF_INET
query = struct.pack("!HHHHHH", 0x1234, 0x0100, 1, 0, 0, 0)
for label in domain.split("."):
    raw = label.encode("ascii")
    query += bytes([len(raw)]) + raw
query += b"\x00" + struct.pack("!HH", 1, 1)

sock = socket.socket(family, socket.SOCK_DGRAM)
sock.settimeout(3.0)
sock.sendto(query, (server, 53))
resp, _ = sock.recvfrom(512)
ancount = struct.unpack("!H", resp[6:8])[0]
if ancount < 1 or ipaddress.IPv4Address(expected).packed not in resp:
    raise SystemExit(f"unexpected DNS response from {server}: ancount={ancount} resp={resp.hex()}")
PY
}

write_canto_toml() {
    local udp="${1:-false}"
    mkdir -p "$WORKDIR/run"
    write_test_hosts
    cat >"$WORKDIR/canto.toml" <<EOF
[canto]
work_dir = "$WORKDIR/run"

[web]
enabled = false
EOF
    cat >"$WORKDIR/run/gateway.json" <<EOF
{
  "enabled": true,
  "singbox": {
    "binary": "$SING_BOX",
    "source": "$WORKDIR/source.json",
    "config_path": "$WORKDIR/run/config.json",
    "hosts_paths": ["$WORKDIR/test.hosts"]
  },
  "network": {
    "enabled": true,
    "tproxy_port": 7893,
    "dns_port": 1053,
    "mixed_port": 7890,
    "fwmark": 424081,
    "routing_mark": 424080,
    "lan_cidrs": ["$LAN_NET"],
    "udp": ${udp}
  }
}
EOF
}

write_cn_ip() {
    mkdir -p "$WORKDIR/run"
    printf '%s\n' "${WAN_CN}/32" >"$WORKDIR/run/cn_ip.txt"
}

write_file_source_config() {
    source_json debug >"$WORKDIR/source.json"
    write_canto_toml false
    write_cn_ip
}

write_url_source_config() {
    mkdir -p "$WORKDIR/http" "$WORKDIR/run"
    write_test_hosts
    source_json info >"$WORKDIR/http/source.json"
    printf '%s\n' "${WAN_CN}/32" >"$WORKDIR/http/cn_ip.txt"
    write_cn_ip
    cat >"$WORKDIR/canto.toml" <<EOF
[canto]
work_dir = "$WORKDIR/run"

[web]
enabled = false
EOF
    cat >"$WORKDIR/run/gateway.json" <<EOF
{
  "enabled": true,
  "singbox": {
    "binary": "$SING_BOX",
    "source": "http://127.0.0.1:${SOURCE_HTTP_PORT}/source.json",
    "config_path": "$WORKDIR/run/config.json",
    "refresh_interval_secs": ${REFRESH_SECS},
    "hosts_paths": ["$WORKDIR/test.hosts"]
  },
  "network": {
    "enabled": true,
    "tproxy_port": 7893,
    "dns_port": 1053,
    "mixed_port": 7890,
    "fwmark": 424081,
    "routing_mark": 424080,
    "lan_cidrs": ["$LAN_NET"],
    "cn_ip_urls": ["http://127.0.0.1:${SOURCE_HTTP_PORT}/cn_ip.txt"],
    "cn_ip_refresh_interval_secs": 3600
  }
}
EOF
}

wait_for_ready() {
    local i
    for i in $(seq 1 40); do
        if ip netns exec "$NS_GW" bash -c 'ss -lntu | grep -q ":7893"'; then
            return 0
        fi
        sleep 0.25
    done
    return 1
}

wait_for_gateway_settled() {
    local i out=""
    for i in $(seq 1 40); do
        if out="$(ip netns exec "$NS_GW" "$CANTO_BIN" --config "$WORKDIR/canto.toml" status 2>&1)"; then
            if grep -F -q "gateway: Running" <<<"$out" \
                && grep -F -q "cn_ip: enabled=true" <<<"$out" \
                && grep -E -q "gateway recovery:.*in_flight=false" <<<"$out"; then
                return 0
            fi
        fi
        sleep 0.25
    done
    printf '%s\n' "$out" >&2
    return 1
}

wait_for_log() {
    local needle="$1"
    local i
    for i in $(seq 1 40); do
        if grep -F -q "$needle" "$WORKDIR/canto.log"; then
            return 0
        fi
        sleep 0.5
    done
    return 1
}

wait_for_log_after() {
    local start_line="$1"
    local needle="$2"
    local i
    for i in $(seq 1 40); do
        if tail -n +"$((start_line + 1))" "$WORKDIR/canto.log" | grep -F -q "$needle"; then
            return 0
        fi
        sleep 0.5
    done
    return 1
}

nft_canto_present() {
    ip netns exec "$NS_GW" nft list table inet canto >/dev/null 2>&1
}

nft_singbox_present() {
    ip netns exec "$NS_GW" nft list table inet sing-box >/dev/null 2>&1
}

start_canto() {
    : >"$WORKDIR/canto.log"
    ip netns exec "$NS_GW" "$CANTO_BIN" --config "$WORKDIR/canto.toml" run \
        >"$WORKDIR/canto.log" 2>&1 &
    CANTO_PID=$!
    if ! wait_for_ready; then
        sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
        fail "canto/sing-box did not become ready"
    fi
}

stop_canto() {
    stop_pid "${CANTO_PID:-}"
    CANTO_PID=""
    sleep 0.2
}

start_source_http() {
    stop_pid "${SOURCE_HTTP_PID:-}"
    SOURCE_HTTP_PID=""
    ip netns exec "$NS_GW" python3 -m http.server "$SOURCE_HTTP_PORT" \
        --bind 127.0.0.1 --directory "$WORKDIR/http" \
        >"$WORKDIR/source-http.log" 2>&1 &
    SOURCE_HTTP_PID=$!
    local i
    for i in $(seq 1 20); do
        if ip netns exec "$NS_GW" curl -fsS -m 1 \
            "http://127.0.0.1:${SOURCE_HTTP_PORT}/source.json" >/dev/null 2>&1; then
            return 0
        fi
        sleep 0.1
    done
    sed -n '1,80p' "$WORKDIR/source-http.log" >&2 || true
    fail "source HTTP server did not start on :${SOURCE_HTTP_PORT}"
}

stop_source_http() {
    stop_pid "${SOURCE_HTTP_PID:-}"
    SOURCE_HTTP_PID=""
}

need_linux
install_deps
mkdir -p "$WORKDIR"
cleanup || true
trap cleanup EXIT
trap 'on_err "$?" "$LINENO" "$BASH_COMMAND"' ERR

CANTO_BIN="$(ensure_canto)"
[[ -x "$CANTO_BIN" ]] || fail "canto binary not executable: $CANTO_BIN"
if ! SING_BOX="$(ensure_sing_box)"; then
    fail "could not download sing-box; pass SING_BOX=/path/to/sing-box"
fi
[[ -x "$SING_BOX" ]] || fail "sing-box binary not executable: $SING_BOX"
log "canto=$CANTO_BIN"
log "sing-box=$SING_BOX"

setup_netns
write_file_source_config

ip netns exec "$NS_WAN" python3 -m http.server 80 --bind "$WAN_PROXY" >/tmp/canto-wan-http.log 2>&1 &
HTTP_PID=$!
ip netns exec "$NS_WAN" python3 -m http.server 8000 --bind "$WAN_PROXY" >/tmp/canto-wan-http-8000.log 2>&1 &
HTTP_8000_PID=$!
ip netns exec "$NS_WAN" python3 -m http.server 80 --bind "$WAN_CN" >/tmp/canto-wan-cn-http.log 2>&1 &
HTTP_CN_PID=$!
ip netns exec "$NS_WAN" python3 -m http.server 8000 --bind "$WAN_FAKEIP" >/tmp/canto-wan-fakeip-http.log 2>&1 &
HTTP_FAKEIP_8000_PID=$!
sleep 0.3

log "expect LAN curl to fail before masquerade"
if ip netns exec "$NS_LAN" curl -fsS -m 2 "http://${WAN_PROXY}/" >/dev/null 2>&1; then
    fail "LAN reached WAN before masquerade; topology is leaking"
fi
pass "LAN cannot reach WAN before masquerade"

setup_masquerade
if ip netns exec "$NS_LAN" curl -fsS -m 2 "http://${WAN_PROXY}/" >/dev/null 2>&1; then
    fail "LAN reached non-CN :80 via masquerade; hijack test would be inconclusive"
fi
if ! ip netns exec "$NS_LAN" curl -fsS -m 5 "http://${WAN_PROXY}:8000/" >/dev/null; then
    fail "LAN masquerade to WAN :8000 failed"
fi
pass "masquerade covers :8000 but not non-CN :80"

log "starting canto tproxy path in gateway netns"
start_canto
pass "canto tproxy ready in gw netns"

if ! nft_canto_present; then
    sed -n '1,120p' "$WORKDIR/canto.log" >&2 || true
    fail "tproxy path did not install inet canto"
fi
pass "tproxy path installed inet canto"

if ! ip netns exec "$NS_LAN" curl -fsS -m 5 "http://${WAN_PROXY}/" >/dev/null; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    echo '--- runtime config ---' >&2
    sed -n '1,220p' "$WORKDIR/run/config.json" >&2 || true
    ip netns exec "$NS_GW" nft list ruleset >&2 || true
    fail "LAN tproxy curl http://${WAN_PROXY}/ failed"
fi
pass "LAN client reaches non-CN :80 via hijack"

if ! ip netns exec "$NS_LAN" curl -fsS -m 5 "http://${WAN_PROXY}:8000/" >/dev/null; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "LAN curl http://${WAN_PROXY}:8000/ failed; expected kernel forward (sing-box would reject 8000)"
fi
pass "LAN :8000 forwards without entering sing-box"

if ! ip netns exec "$NS_LAN" curl -fsS -m 5 "http://${WAN_CN}/" >/dev/null; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "LAN curl http://${WAN_CN}/ failed; expected CN nft bypass (sing-box would reject CN IP)"
fi
pass "LAN CN :80 forwards without entering sing-box"

if ! ip netns exec "$NS_GW" curl -fsS -m 5 "http://${WAN_PROXY}/" >/dev/null; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "local tproxy curl from gw failed"
fi
pass "gateway process reaches WAN via tproxy output"

nft_canto="$(ip netns exec "$NS_GW" nft list table inet canto)"
if ! grep -q "set fakeip_ipv4" <<<"$nft_canto"; then
    fail "inet canto missing set fakeip_ipv4"
fi
if ! grep -q "set lan_ipv6" <<<"$nft_canto"; then
    fail "inet canto missing set lan_ipv6"
fi
if ! grep -q "chain dns_prerouting_redirect" <<<"$nft_canto"; then
    fail "inet canto missing chain dns_prerouting_redirect"
fi
nft_input_protect="$(ip netns exec "$NS_GW" nft list chain inet canto input_protect)"
if ! grep -q "9090" <<<"$nft_input_protect"; then
    fail "input_protect does not guard clash_api port 9090"
fi
ip_rules="$(ip netns exec "$NS_GW" ip rule show)"
if ! grep -q "^999:.*suppress_prefixlength 0" <<<"$ip_rules"; then
    printf '%s\n' "$ip_rules" >&2
    fail "ip rule missing suppress_prefixlength 0 rule at priority 999"
fi
if ! grep -q "^1000:" <<<"$ip_rules"; then
    printf '%s\n' "$ip_rules" >&2
    fail "ip rule missing fixed priority 1000"
fi
pass "nft sets, dns chains, clash_api protect, and ip rule pref 999/1000 present"

if ! query_dns_a "1.1.1.1" "canto-local.test" "192.168.100.42"; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "IPv4 DNS hijack + canto-hosts resolution failed"
fi
if ! query_dns_a "fd00:100::1" "canto-local.test" "192.168.100.42"; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "IPv6 DNS hijack + canto-hosts resolution failed"
fi
pass "IPv4 and IPv6 DNS hijacked and resolved via canto-hosts"

if ip netns exec "$NS_LAN" curl -fsS -m 3 "http://${WAN_FAKEIP}:8000/" >/dev/null 2>&1; then
    fail "LAN reached FakeIP :8000 via masquerade; expected capture into sing-box reject"
fi
pass "FakeIP non-common port :8000 captured into sing-box"

if ip netns exec "$NS_WAN" curl -fsS -m 3 "http://${WAN_GW}:7890/" >/dev/null 2>&1; then
    fail "WAN was able to connect to mixed port 7890"
fi
if ip netns exec "$NS_WAN" curl -fsS -m 3 "http://${WAN_GW}:9090/" >/dev/null 2>&1; then
    fail "WAN was able to connect to clash_api port 9090"
fi
pass "WAN cannot open mixed port or clash_api port"

if ! ip netns exec "$NS_LAN" curl -fsS -m 3 "http://${LAN_GW}:9090/" >/dev/null 2>&1; then
    sed -n '1,120p' "$WORKDIR/canto.log" >&2 || true
    fail "LAN could not reach clash_api port 9090"
fi
pass "LAN can access clash_api port 9090"

stop_canto
if nft_canto_present; then
    fail "nft table inet canto still present after SIGTERM"
fi
if nft_singbox_present; then
    fail "nft table inet sing-box still present after SIGTERM"
fi
ip_rules_after="$(ip netns exec "$NS_GW" ip rule show)"
if grep -q "^999:" <<<"$ip_rules_after"; then
    fail "canto ip rule pref 999 still present after SIGTERM"
fi
if grep -q "^1000:" <<<"$ip_rules_after"; then
    fail "canto ip rule pref 1000 still present after SIGTERM"
fi
pass "tproxy leftovers and ip rules removed after SIGTERM"

log "checking udp=true ruleset applies cleanly"
write_canto_toml true
start_canto
nft_udp="$(ip netns exec "$NS_GW" nft list table inet canto)"
if ! grep -q "meta l4proto { tcp, udp }" <<<"$nft_udp"; then
    printf '%s\n' "$nft_udp" >&2
    fail "udp=true did not emit tcp/udp tproxy rules"
fi
stop_canto
pass "udp=true ruleset applied and cleaned up"

log "checking URL source, refresh, and last-good cache"
write_url_source_config
start_source_http
start_canto
pass "canto listening from URL source"

if [[ ! -f "$WORKDIR/run/source-cache.json" ]]; then
    sed -n '1,120p' "$WORKDIR/canto.log" >&2 || true
    fail "last-good source cache was not written"
fi
if [[ ! -f "$WORKDIR/run/source-cache.meta.json" ]]; then
    sed -n '1,120p' "$WORKDIR/canto.log" >&2 || true
    fail "source cache metadata was not written"
fi
if [[ ! -S "$WORKDIR/run/canto.sock" ]]; then
    sed -n '1,120p' "$WORKDIR/canto.log" >&2 || true
    fail "control socket was not created"
fi
pass "last-good source cache, metadata, and control socket ready"

if ! wait_for_gateway_settled; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "canto status did not report settled live gateway state with cn_ip observability"
fi
refresh_out=""
if ! refresh_out="$(ip netns exec "$NS_GW" "$CANTO_BIN" --config "$WORKDIR/canto.toml" refresh 2>&1)"; then
    printf '%s\n' "$refresh_out" >&2
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "canto refresh command failed on unchanged source"
fi
if ! grep -F -q "source refresh skipped" <<<"$refresh_out"; then
    printf '%s\n' "$refresh_out" >&2
    fail "canto refresh on unchanged source did not skip restart"
fi
cn_refresh_unchanged=""
if ! cn_refresh_unchanged="$(ip netns exec "$NS_GW" "$CANTO_BIN" --config "$WORKDIR/canto.toml" refresh cn-ip 2>&1)"; then
    printf '%s\n' "$cn_refresh_unchanged" >&2
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "canto refresh cn-ip command failed on unchanged list"
fi
if ! grep -F -q "cn_ip refresh skipped" <<<"$cn_refresh_unchanged"; then
    printf '%s\n' "$cn_refresh_unchanged" >&2
    fail "canto refresh cn-ip on unchanged list did not skip nft/write"
fi
pass "canto status (live) and canto refresh (source & cn-ip unchanged) verified"

# python3 -m http.server emits 1-second resolution Last-Modified without ETag;
# advance past the current second so If-Modified-Since observes the rewrite.
sleep 1.1
source_json warn "198.19.0.0/16" "9091" >"$WORKDIR/http/source.json"
if ! wait_for_log "Source refresh applied; restarting sing-box"; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "URL refresh did not restart sing-box"
fi
if ! nft_canto_present; then
    fail "refresh removed inet canto"
fi
if ! wait_for_ready; then
    fail "sing-box did not become ready after refresh restart"
fi
nft_refreshed="$(ip netns exec "$NS_GW" nft list table inet canto)"
if ! grep -q "198.19.0.0/16" <<<"$nft_refreshed"; then
    printf '%s\n' "$nft_refreshed" >&2
    fail "URL refresh did not update fakeip_ipv4 to 198.19.0.0/16"
fi
if ! grep -q "9091" <<<"$nft_refreshed"; then
    printf '%s\n' "$nft_refreshed" >&2
    fail "URL refresh did not update input_protect for clash_api port 9091"
fi
if ip netns exec "$NS_WAN" curl -fsS -m 3 "http://${WAN_GW}:9091/" >/dev/null 2>&1; then
    fail "WAN was able to connect to refreshed clash_api port 9091"
fi
pass "refresh restarts sing-box and atomically refreshes fakeip/clash_api nft rules"

sb_pid_before="$(pgrep -P "$CANTO_PID" | head -n1 || true)"
[[ -n "$sb_pid_before" ]] || fail "could not determine sing-box child PID before cn-ip refresh"
sleep 1.1
printf '%s\n9.9.9.30/32\n' "${WAN_CN}/32" >"$WORKDIR/http/cn_ip.txt"
cn_refresh_applied=""
if ! cn_refresh_applied="$(ip netns exec "$NS_GW" "$CANTO_BIN" --config "$WORKDIR/canto.toml" refresh cn-ip 2>&1)"; then
    printf '%s\n' "$cn_refresh_applied" >&2
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "canto refresh cn-ip command failed on updated list"
fi
if ! grep -F -q "cn_ip refresh applied" <<<"$cn_refresh_applied"; then
    printf '%s\n' "$cn_refresh_applied" >&2
    fail "canto refresh cn-ip did not apply updated list"
fi
cnip_set="$(ip netns exec "$NS_GW" nft list set inet canto cnip)"
if ! grep -q "9.9.9.30" <<<"$cnip_set"; then
    printf '%s\n' "$cnip_set" >&2
    fail "canto refresh cn-ip did not update @cnip with 9.9.9.30"
fi
sb_pid_after_cn="$(pgrep -P "$CANTO_PID" | head -n1 || true)"
[[ "$sb_pid_before" == "$sb_pid_after_cn" ]] || fail "canto refresh cn-ip unexpectedly restarted sing-box ($sb_pid_before -> $sb_pid_after_cn)"
pass "canto refresh cn-ip applied @cnip without restarting sing-box"

sb_pid_before="$(pgrep -P "$CANTO_PID" | head -n1 || true)"
[[ -n "$sb_pid_before" ]] || fail "could not determine sing-box child PID before SIGHUP"
printf '%s\n9.9.9.20/32\n' "${WAN_CN}/32" >"$WORKDIR/run/cn_ip.txt"
kill -HUP "$CANTO_PID"
cnip_refreshed=0
cnip_set=""
for _ in $(seq 1 20); do
    cnip_set="$(ip netns exec "$NS_GW" nft list set inet canto cnip)"
    if grep -q "9.9.9.20" <<<"$cnip_set"; then
        cnip_refreshed=1
        break
    fi
    sleep 0.25
done
if [[ "$cnip_refreshed" -ne 1 ]]; then
    printf '%s\n' "$cnip_set" >&2
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "SIGHUP did not refresh @cnip with 9.9.9.20"
fi
sb_pid_after="$(pgrep -P "$CANTO_PID" | head -n1 || true)"
[[ "$sb_pid_before" == "$sb_pid_after" ]] || fail "SIGHUP unexpectedly restarted sing-box ($sb_pid_before -> $sb_pid_after)"
sighup_observed=0
status_after_hup=""
for _ in $(seq 1 20); do
    status_after_hup="$(ip netns exec "$NS_GW" "$CANTO_BIN" --config "$WORKDIR/canto.toml" status 2>&1)"
    if grep -F -q "last_trigger=sighup" <<<"$status_after_hup"; then
        sighup_observed=1
        break
    fi
    sleep 0.1
done
if [[ "$sighup_observed" -ne 1 ]]; then
    printf '%s\n' "$status_after_hup" >&2
    fail "canto status did not record last_trigger=sighup"
fi
pass "SIGHUP refreshed @cnip without restarting sing-box"

fail_log_line="$(wc -l < "$WORKDIR/canto.log")"
stop_source_http
if ! wait_for_log_after "$fail_log_line" "Source refresh fetch failed"; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "stopped source HTTP did not trigger a new failed refresh attempt"
fi
if ! wait_for_log_after "$fail_log_line" "Source refresh kept the current configuration"; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "failed URL refresh did not keep the current process"
fi
if ! wait_for_ready; then
    fail "sing-box stopped after failed refresh"
fi
pass "failed refresh keeps sing-box"

stop_canto
if nft_canto_present; then
    fail "nft table inet canto still present after URL-run stop"
fi

start_canto
pass "canto started from last-good cache while URL was down"
stop_canto

log "checking dynamic network topology refresh (Netlink IPv6 PD rotation, route repair, table rebuild)"
source_json info >"$WORKDIR/source.json"
write_cn_ip
cat >"$WORKDIR/canto.toml" <<EOF
[canto]
work_dir = "$WORKDIR/run"

[web]
enabled = false
EOF
cat >"$WORKDIR/run/gateway.json" <<EOF
{
  "enabled": true,
  "singbox": {
    "binary": "$SING_BOX",
    "source": "$WORKDIR/source.json",
    "config_path": "$WORKDIR/run/config.json",
    "hosts_paths": ["$WORKDIR/test.hosts"]
  },
  "network": {
    "enabled": true,
    "tproxy_port": 7893,
    "dns_port": 1053,
    "mixed_port": 7890,
    "fwmark": 424081,
    "routing_mark": 424080,
    "udp": false
  }
}
EOF
ip netns exec "$NS_GW" bash -c "
    ip link add br-lan type bridge
    ip link set br-lan up
    ip link set br-lan type bridge nf_call_iptables 0 2>/dev/null || true
    ip link set veth-lan-gw master br-lan
    ip addr flush dev veth-lan-gw
    ip -6 addr flush dev veth-lan-gw scope global 2>/dev/null || true
    ip addr add ${LAN_GW}/24 dev br-lan
    ip -6 addr add fd00:100::1/64 dev br-lan nodad
    ip -6 addr add 2408:8266:1111::1/64 dev br-lan nodad
"
ip netns exec "$NS_LAN" bash -c "
    ip -6 addr add 2408:8266:1111::2/64 dev veth-lan nodad
"
start_canto
if ! wait_for_gateway_settled; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "canto status did not settle before dynamic network refresh checks"
fi
status_net="$(ip netns exec "$NS_GW" "$CANTO_BIN" --config "$WORKDIR/canto.toml" status 2>&1)"
if ! grep -F -q "watcher_active=true" <<<"$status_net"; then
    printf '%s\n' "$status_net" >&2
    fail "Netlink watcher did not report watcher_active=true on Linux"
fi
lan_v6_initial="$(ip netns exec "$NS_GW" nft list set inet canto lan_ipv6)"
if ! grep -q "2408:8266:1111::/64" <<<"$lan_v6_initial"; then
    printf '%s\n' "$lan_v6_initial" >&2
    fail "initial auto-detected @lan_ipv6 missing 2408:8266:1111::/64"
fi
sb_pid_dyn="$(pgrep -P "$CANTO_PID" | head -n1 || true)"
[[ -n "$sb_pid_dyn" ]] || fail "could not determine sing-box PID for dynamic network checks"

# (4) No-op refresh returns unchanged with unchanged sing-box PID
net_noop_out="$(ip netns exec "$NS_GW" "$CANTO_BIN" --config "$WORKDIR/canto.toml" refresh network 2>&1)"
if ! grep -F -q "network refresh unchanged" <<<"$net_noop_out" \
    || ! grep -F -q "updated_nft=false" <<<"$net_noop_out" \
    || ! grep -F -q "policy_route_repaired=false" <<<"$net_noop_out"; then
    printf '%s\n' "$net_noop_out" >&2
    fail "no-op canto refresh network did not report unchanged"
fi
[[ "$sb_pid_dyn" == "$(pgrep -P "$CANTO_PID" | head -n1 || true)" ]] \
    || fail "no-op canto refresh network restarted sing-box"
pass "no-op canto refresh network returned unchanged without restarting sing-box"

# (1) Dynamic global unicast IPv6 PD prefix rotation via Netlink
ip netns exec "$NS_GW" bash -c "
    ip -6 addr del 2408:8266:1111::1/64 dev br-lan
    ip -6 addr add 2408:8266:2222::1/64 dev br-lan nodad
"
ip netns exec "$NS_LAN" bash -c "
    ip -6 addr del 2408:8266:1111::2/64 dev veth-lan
    ip -6 addr add 2408:8266:2222::2/64 dev veth-lan nodad
"
pd_rotated=0
lan_v6_after=""
for _ in $(seq 1 40); do
    lan_v6_after="$(ip netns exec "$NS_GW" nft list set inet canto lan_ipv6 2>/dev/null || true)"
    if grep -q "2408:8266:2222::/64" <<<"$lan_v6_after" \
        && ! grep -q "2408:8266:1111::/64" <<<"$lan_v6_after"; then
        pd_rotated=1
        break
    fi
    sleep 0.5
done
if [[ "$pd_rotated" -ne 1 ]]; then
    printf '%s\n' "$lan_v6_after" >&2
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "Netlink watcher did not rotate @lan_ipv6 from 2408:8266:1111::/64 to 2408:8266:2222::/64"
fi
if ! query_dns_a "2408:8266:2222::1" "canto-local.test" "192.168.100.42"; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "IPv6 :53 DNS from rotated prefix 2408:8266:2222::/64 was not hijacked"
fi
[[ "$sb_pid_dyn" == "$(pgrep -P "$CANTO_PID" | head -n1 || true)" ]] \
    || fail "Netlink IPv6 PD rotation restarted sing-box"
pass "Netlink watcher rotated @lan_ipv6 and hijacked DNS on new prefix without restarting sing-box"

# (2) Delete table 167 policy rule/route and repair via canto refresh network
ip netns exec "$NS_GW" ip -4 rule del pref 1000
ip netns exec "$NS_GW" ip -4 route del local default dev lo table 167
net_route_out="$(ip netns exec "$NS_GW" "$CANTO_BIN" --config "$WORKDIR/canto.toml" refresh network 2>&1)"
if ! grep -F -q "network refresh applied" <<<"$net_route_out" \
    || ! grep -F -q "policy_route_repaired=true" <<<"$net_route_out"; then
    printf '%s\n' "$net_route_out" >&2
    fail "canto refresh network did not repair deleted table 167 policy rule/route"
fi
if ! ip netns exec "$NS_GW" ip -4 rule show | grep -q "^1000:.*lookup 167"; then
    fail "table 167 pref 1000 rule still missing after repair"
fi
if ! ip netns exec "$NS_GW" ip -4 route show table 167 | grep -q "^local default dev lo"; then
    fail "table 167 local default dev lo route still missing after repair"
fi
[[ "$sb_pid_dyn" == "$(pgrep -P "$CANTO_PID" | head -n1 || true)" ]] \
    || fail "policy route repair restarted sing-box"
pass "canto refresh network repaired table 167 policy rule/route without restarting sing-box"

# (3) Delete table inet canto externally and rebuild via canto refresh network
ip netns exec "$NS_GW" nft delete table inet canto
if nft_canto_present; then
    fail "failed to delete table inet canto for rebuild test"
fi
net_rebuild_out="$(ip netns exec "$NS_GW" "$CANTO_BIN" --config "$WORKDIR/canto.toml" refresh network 2>&1)"
if ! grep -F -q "network refresh applied" <<<"$net_rebuild_out" \
    || ! grep -F -q "updated_nft=true" <<<"$net_rebuild_out"; then
    printf '%s\n' "$net_rebuild_out" >&2
    fail "canto refresh network did not rebuild deleted table inet canto"
fi
if ! nft_canto_present; then
    fail "table inet canto still missing after rebuild"
fi
lan_v6_rebuilt="$(ip netns exec "$NS_GW" nft list set inet canto lan_ipv6)"
if ! grep -q "2408:8266:2222::/64" <<<"$lan_v6_rebuilt"; then
    printf '%s\n' "$lan_v6_rebuilt" >&2
    fail "rebuilt @lan_ipv6 missing 2408:8266:2222::/64"
fi
[[ "$sb_pid_dyn" == "$(pgrep -P "$CANTO_PID" | head -n1 || true)" ]] \
    || fail "table inet canto rebuild restarted sing-box"
pass "canto refresh network rebuilt deleted table inet canto without restarting sing-box"

stop_canto

log "checking IPv6 tproxy capture, FakeIPv6, CN IPv6 bypass, LAN/reserved bypass, and Netlink IPv6 route repair"
ip netns exec "$NS_GW" bash -c "
    ip -6 addr add ${WAN_V6_GW}/64 dev veth-wan-gw nodad
    ip -6 route replace default via ${WAN_V6_HOST} dev veth-wan-gw
    ip -6 route replace ${WAN_V6_FAKEIP}/128 via ${WAN_V6_HOST} dev veth-wan-gw
    sysctl -qw net.ipv6.conf.all.forwarding=1
"
ip netns exec "$NS_WAN" bash -c "
    ip -6 addr add ${WAN_V6_HOST}/64 dev veth-wan nodad
    ip -6 addr add ${WAN_V6_PROXY}/128 dev veth-wan nodad
    ip -6 addr add ${WAN_V6_CN}/128 dev veth-wan nodad
    ip -6 addr add ${WAN_V6_FAKEIP}/128 dev veth-wan nodad
"
ip netns exec "$NS_LAN" bash -c "
    ip -6 route replace default via 2408:8266:2222::1 dev veth-lan
"
ip netns exec "$NS_GW" nft -f - <<NFT
table inet masq {
    chain postrouting {
        type nat hook postrouting priority srcnat; policy accept;
        ip saddr 192.168.100.0/24 tcp dport 8000 oifname "veth-wan-gw" masquerade
        ip saddr 192.168.100.0/24 ip daddr ${WAN_CN} oifname "veth-wan-gw" masquerade
        ip6 saddr { fd00:100::/64, 2408:8266:2222::/64 } tcp dport 8000 oifname "veth-wan-gw" masquerade
        ip6 saddr { fd00:100::/64, 2408:8266:2222::/64 } ip6 daddr ${WAN_V6_CN} oifname "veth-wan-gw" masquerade
    }
}
NFT

ip netns exec "$NS_WAN" python3 -m http.server 80 --bind "$WAN_V6_PROXY" >/tmp/canto-wan-v6-http.log 2>&1 &
HTTP_V6_PROXY_PID=$!
ip netns exec "$NS_WAN" python3 -m http.server 8000 --bind "$WAN_V6_PROXY" >/tmp/canto-wan-v6-http-8000.log 2>&1 &
HTTP_V6_PROXY_8000_PID=$!
ip netns exec "$NS_WAN" python3 -m http.server 80 --bind "$WAN_V6_CN" >/tmp/canto-wan-v6-cn-http.log 2>&1 &
HTTP_V6_CN_PID=$!
ip netns exec "$NS_WAN" python3 -m http.server 8000 --bind "$WAN_V6_FAKEIP" >/tmp/canto-wan-v6-fakeip-http.log 2>&1 &
HTTP_V6_FAKEIP_8000_PID=$!
ip netns exec "$NS_GW" python3 -m http.server 80 --bind "2408:8266:2222::1" >/tmp/canto-lan-v6-gua-http.log 2>&1 &
HTTP_V6_LAN_GUA_PID=$!
ip netns exec "$NS_GW" python3 -m http.server 80 --bind "fd00:100::1" >/tmp/canto-lan-v6-ula-http.log 2>&1 &
HTTP_V6_LAN_ULA_PID=$!
sleep 0.3

if ip netns exec "$NS_LAN" curl -6 -fsS -m 2 "http://[${WAN_V6_PROXY}]/" >/dev/null 2>&1; then
    fail "LAN reached non-CN IPv6 :80 before canto started; IPv6 tproxy test would be inconclusive"
fi
if ! ip netns exec "$NS_LAN" curl -6 -fsS -m 5 "http://[${WAN_V6_FAKEIP}]:8000/" >/dev/null; then
    fail "LAN could not reach FakeIPv6 :8000 via masquerade before canto started"
fi
pass "IPv6 baseline verified (non-CN :80 unrouted without proxy; :8000 masqueraded)"

cat >"$WORKDIR/source.json" <<JSON
{
  "log": { "level": "info", "timestamp": true },
  "dns": {
    "servers": [
      { "tag": "dns_direct", "type": "udp", "server": "223.5.5.5" },
      { "tag": "dns_fakeip", "type": "fakeip", "inet4_range": "198.18.0.0/16", "inet6_range": "fc00::/64" }
    ],
    "rules": [
      { "query_type": ["A", "AAAA"], "server": "dns_fakeip" }
    ],
    "final": "dns_direct"
  },
  "outbounds": [{ "type": "direct", "tag": "direct" }],
  "route": {
    "final": "direct",
    "default_domain_resolver": "dns_direct",
    "rules": [
      { "action": "sniff" },
      { "ip_cidr": ["${WAN_CN}/32", "${WAN_V6_CN}/128", "2408:8266:2222::1/128", "fd00:100::1/128"], "action": "reject" },
      { "port": 8000, "action": "reject" }
    ]
  }
}
JSON
write_cn_ip
printf '%s\n' "${WAN_V6_CN}/128" >"$WORKDIR/run/cn_ipv6.txt"
cat >"$WORKDIR/run/gateway.json" <<EOF
{
  "enabled": true,
  "singbox": {
    "binary": "$SING_BOX",
    "source": "$WORKDIR/source.json",
    "config_path": "$WORKDIR/run/config.json",
    "hosts_paths": ["$WORKDIR/test.hosts"]
  },
  "network": {
    "enabled": true,
    "ipv6": "tproxy",
    "tproxy_port": 7893,
    "dns_port": 1053,
    "mixed_port": 7890,
    "fwmark": 424081,
    "routing_mark": 424080,
    "udp": false
  }
}
EOF

start_canto
if ! wait_for_gateway_settled; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "canto status did not settle for IPv6 tproxy"
fi

nft_v6_tproxy="$(ip netns exec "$NS_GW" nft list table inet canto)"
for needle in "set reserved_ipv6" "set fakeip_ipv6" "set cnip_ipv6" "tproxy ip6 to :7893"; do
    if ! grep -F -q "$needle" <<<"$nft_v6_tproxy"; then
        printf '%s\n' "$nft_v6_tproxy" >&2
        fail "IPv6 tproxy ruleset missing '$needle'"
    fi
done
if ! ip netns exec "$NS_GW" ip -6 rule show | grep -q "^1000:.*lookup 167"; then
    fail "IPv6 tproxy missing ip -6 rule pref 1000 lookup 167"
fi
if ! ip netns exec "$NS_GW" ip -6 route show table 167 | grep -Eq "^local (default|::/0) dev lo"; then
    fail "IPv6 tproxy missing ip -6 route local default dev lo table 167"
fi
pass "IPv6 tproxy nft sets and IPv6 table 167 policy routing installed"

if ! ip netns exec "$NS_LAN" curl -6 -fsS -m 5 "http://[${WAN_V6_PROXY}]/" >/dev/null; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "LAN IPv6 tproxy curl to [${WAN_V6_PROXY}]:80 failed"
fi
if ! ip netns exec "$NS_GW" curl -6 -fsS -m 5 "http://[${WAN_V6_PROXY}]/" >/dev/null; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "Local IPv6 tproxy output curl to [${WAN_V6_PROXY}]:80 failed"
fi
if ip netns exec "$NS_LAN" curl -6 -fsS -m 3 "http://[${WAN_V6_FAKEIP}]:8000/" >/dev/null 2>&1; then
    fail "FakeIPv6 :8000 was not captured into sing-box reject"
fi
if ! ip netns exec "$NS_LAN" curl -6 -fsS -m 5 "http://[${WAN_V6_CN}]/" >/dev/null; then
    fail "LAN CN IPv6 :80 failed; expected @cnip_ipv6 bypass (sing-box rejects ${WAN_V6_CN})"
fi
if ! ip netns exec "$NS_LAN" curl -6 -fsS -m 5 "http://[2408:8266:2222::1]/" >/dev/null; then
    fail "LAN GUA IPv6 destination failed; expected @lan_ipv6 bypass"
fi
if ! ip netns exec "$NS_LAN" curl -6 -fsS -m 5 "http://[fd00:100::1]/" >/dev/null; then
    fail "LAN ULA reserved IPv6 destination failed; expected @reserved_ipv6 bypass"
fi
pass "IPv6 tproxy LAN/local capture, FakeIPv6 capture, CN IPv6 bypass, and LAN/reserved bypass verified"

sb_pid_v6="$(pgrep -P "$CANTO_PID" | head -n1 || true)"
[[ -n "$sb_pid_v6" ]] || fail "could not determine sing-box PID for IPv6 Netlink repair test"
ip netns exec "$NS_GW" ip -6 rule del pref 1000
ip netns exec "$NS_GW" ip -6 route del local default dev lo table 167 2>/dev/null || true
v6_repaired=0
for _ in $(seq 1 40); do
    if ip netns exec "$NS_GW" ip -6 rule show | grep -q "^1000:.*lookup 167" \
        && ip netns exec "$NS_GW" ip -6 route show table 167 | grep -Eq "^local (default|::/0) dev lo"; then
        v6_repaired=1
        break
    fi
    sleep 0.5
done
if [[ "$v6_repaired" -ne 1 ]]; then
    ip netns exec "$NS_GW" ip -6 rule show >&2 || true
    ip netns exec "$NS_GW" ip -6 route show table 167 >&2 || true
    fail "Netlink watcher did not automatically repair deleted IPv6 table 167 rule/route"
fi
[[ "$sb_pid_v6" == "$(pgrep -P "$CANTO_PID" | head -n1 || true)" ]] \
    || fail "Netlink IPv6 policy route repair restarted sing-box"
pass "Netlink watcher automatically repaired IPv6 table 167 policy routing without restarting sing-box"

stop_canto
if ip netns exec "$NS_GW" ip -6 rule show | grep -q "^1000:.*lookup 167"; then
    fail "IPv6 table 167 pref 1000 rule lingered after stop"
fi
if ip netns exec "$NS_GW" ip -6 route show table 167 | grep -Eq "local (default|::/0)"; then
    fail "IPv6 table 167 local route lingered after stop"
fi
pass "IPv6 tproxy policy rules and routes cleaned up on stop"

log "checking IPv6 block leak-prevention policy"
# Add masquerade for WAN_V6_PROXY :80 so LAN would leak to WAN if ipv6_block_forward failed.
ip netns exec "$NS_GW" nft -f - <<NFT
table inet masq {
    chain postrouting {
        type nat hook postrouting priority srcnat; policy accept;
        ip6 saddr { fd00:100::/64, 2408:8266:2222::/64 } oifname "veth-wan-gw" masquerade
    }
}
NFT
if ! ip netns exec "$NS_LAN" curl -6 -fsS -m 5 "http://[${WAN_V6_PROXY}]/" >/dev/null; then
    fail "LAN IPv6 masquerade baseline failed before block test"
fi
cat >"$WORKDIR/run/gateway.json" <<EOF
{
  "enabled": true,
  "singbox": {
    "binary": "$SING_BOX",
    "source": "$WORKDIR/source.json",
    "config_path": "$WORKDIR/run/config.json",
    "hosts_paths": ["$WORKDIR/test.hosts"]
  },
  "network": {
    "enabled": true,
    "ipv6": "block",
    "tproxy_port": 7893,
    "dns_port": 1053,
    "mixed_port": 7890,
    "fwmark": 424081,
    "routing_mark": 424080,
    "udp": false
  }
}
EOF
start_canto
if ! wait_for_gateway_settled; then
    sed -n '1,160p' "$WORKDIR/canto.log" >&2 || true
    fail "canto status did not settle for IPv6 block"
fi
nft_v6_block="$(ip netns exec "$NS_GW" nft list table inet canto)"
for needle in "chain ipv6_block_forward" "chain ipv6_block_output" "set cnip_ipv6"; do
    if ! grep -F -q "$needle" <<<"$nft_v6_block"; then
        printf '%s\n' "$nft_v6_block" >&2
        fail "IPv6 block ruleset missing '$needle'"
    fi
done
if ip netns exec "$NS_GW" ip -6 rule show | grep -q "^1000:.*lookup 167"; then
    fail "IPv6 block policy should not install IPv6 table 167 policy rules"
fi
if ip netns exec "$NS_LAN" curl -6 -fsS -m 3 "http://[${WAN_V6_PROXY}]/" >/dev/null 2>&1; then
    fail "IPv6 block failed to reject LAN public IPv6 :80"
fi
if ip netns exec "$NS_LAN" curl -6 -fsS -m 3 "http://[${WAN_V6_PROXY}]:8000/" >/dev/null 2>&1; then
    fail "IPv6 block failed to reject LAN public IPv6 non-common port :8000"
fi
if ip netns exec "$NS_GW" curl -6 -fsS -m 3 "http://[${WAN_V6_PROXY}]/" >/dev/null 2>&1; then
    fail "IPv6 block failed to reject local output public IPv6 :80"
fi
if ip netns exec "$NS_LAN" curl -6 -fsS -m 3 "http://[${WAN_V6_FAKEIP}]:8000/" >/dev/null 2>&1; then
    fail "IPv6 block failed to reject FakeIPv6 :8000"
fi
if ! ip netns exec "$NS_LAN" curl -6 -fsS -m 5 "http://[${WAN_V6_CN}]/" >/dev/null; then
    fail "IPv6 block unexpectedly blocked CN IPv6 :80"
fi
if ! ip netns exec "$NS_LAN" curl -6 -fsS -m 5 "http://[2408:8266:2222::1]/" >/dev/null; then
    fail "IPv6 block unexpectedly blocked LAN GUA IPv6"
fi
if ! ip netns exec "$NS_LAN" curl -6 -fsS -m 5 "http://[fd00:100::1]/" >/dev/null; then
    fail "IPv6 block unexpectedly blocked LAN ULA IPv6"
fi
if ! query_dns_a "2408:8266:2222::1" "canto-local.test" "192.168.100.42"; then
    fail "IPv6 block broke IPv6 DNS hijacking"
fi
pass "IPv6 block rejected non-CN/FakeIPv6 and allowed CN/LAN/DNS IPv6 without IPv6 table 167 rules"

stop_canto
log "all netns checks passed"

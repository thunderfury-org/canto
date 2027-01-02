#!/usr/bin/env bash
# IPv6 tproxy and block E2E checks sourced by scripts/netns-check.sh.

run_ipv6_netns_checks() {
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
}

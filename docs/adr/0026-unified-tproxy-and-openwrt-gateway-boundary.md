---
status: accepted
---

# 统一 tproxy 捕获与 OpenWrt 网关协同边界

修正 [ADR 0007](0007-openwrt-needs-shellcrash-parity.md)、[ADR 0010](0010-gateway-owns-nft.md) 与 [ADR 0011](0011-tproxy-only-cn-ip-file.md)，并与 [ADR 0006](0006-no-shellcrash-uninstaller.md) 和 [ADR 0018](0018-studio-compiles-for-sing-box-1-14.md) 对齐：锁定面向生产 OpenWrt 替换 ShellCrash 时的统一捕获路径、防火墙隔离边界及 sing-box 1.14+ 覆盖契约。

## 背景

实机核查生产 OpenWrt（ImmortalWrt 24.10 x86_64，内核 6.6）后发现现网 ShellCrash 实际运行 `redir_mod=Mix`（TCP 走 `redirect`，UDP 走 `utun`），并依赖以下能力：LAN / 本机 / Docker 流量与 DNS 劫持（含 `dnsmasq` 防环）、FakeIP 跨端口捕获、本地 `/etc/hosts` 解析、`clash_api` 局域网监听与 WAN 防护、定期更新 `cn_ip.txt`，以及与 Tailscale 策略路由和 `fw4`（`flow_offloading`、`fullcone`、`synflood_protect`）共存。

## 决定

1. **全场景统一 `tproxy`（正式放弃 `redirect` 入站与 `Mix`）**：
   - 无论仅 TCP 还是 TCP+UDP，网关捕获一律走 `table inet canto` + `tproxy` 与固定优先级（默认 `pref 1000`）的策略路由表 `167`，不再规划或实现 `redirect` 入站，也不恢复 TUN。
   - 相比 ShellCrash `Mix`，统一 `tproxy` 免除 `utun` 虚拟网卡与 `fw4 forward` 动态放行依赖，UDP 无需绕行用户态 L3→L4 协议栈，且 Docker 容器的 UDP 流量可与 LAN / 本机一致被捕获。
   - `COMMON_PORTS` 精确对齐现网 ShellCrash 常用端口集合：`80, 143, 194, 443, 465, 587, 853, 993, 995, 5222, 8080, 8443`。

2. **运行时严守 `table inet canto` 隔离 + OpenWrt `fw4` 声明式协同**：
   - 延续 [ADR 0006](0006-no-shellcrash-uninstaller.md)，canto 运行时绝不动态改写 `table inet fw4`，也不卸载 ShellCrash。`fw4` 的 `flow_offloading` 与 `fullcone` 仅作用于未被劫持的直连转发流量，可保持开启。
   - 对于 `fw4` 开启 `synflood_protect` 导致透明代理 TCP SYN 经过 `fw4 input` 被限速的风险，由 `canto status` 与启动自检主动探测告警，并在交付资产中提供静态 `/usr/share/nftables.d/chain-pre/input/90-canto.nft`（按 canto `fwmark` 跳过 `syn_flood`，不受 `fw4 reload` 冲刷，同时保留 WAN 侧防护）。
   - `nft` 规则提交与刷新改为单次 `nft -f -` 原子替换（`add table` + `delete table` + 重建），避免规则空窗。sysctl 仅确保 `ip_forward = 1`，并仅在 `rp_filter == 1` 时放宽为 `2`（不将 OpenWrt 的 `0` 收紧为 `2`），不全局开启 `all/route_localnet = 1`。
   - **兼容 `src_valid_mark = 1`（Tailscale / WireGuard 默认开启）**：开启 `src_valid_mark = 1` 时，Linux `fib_validate_source()` 会携带 `fwmark` 反向校验 LAN / Docker 源地址；若 `fwmark` 直接查表 `167`（`local default dev lo`），转发包会被误判为 martian 源丢弃。因此 canto 在 `pref (rule_priority - 1)` 配套下发 `fwmark <mark> lookup main suppress_prefixlength 0`，在不关闭 `src_valid_mark` 的前提下让源地址回源校验命中 `main` 路由表，目的地址仍跳过默认路由落入表 `167`。
   - **探测 `br_netfilter` 冲突但不静默篡改全局 sysctl**：实机验证发现 OpenWrt 的 `dockerd` 安装 `/etc/sysctl.d/12-br-netfilter-ip.conf` 全局开启 `net.bridge.bridge-nf-call-iptables = 1`，导致网桥 `tproxy` 在 L2 提前挂载 `skb->sk` 后被 L3 `ip_rcv_core()` 的 `skb_orphan()` 清空。canto 在启动自检与 `status` 中按当前 `lan`/`docker` 意图探测全局与单网桥 `nf_call_iptables` 并给出可操作告警，而不静默改写宿主全局 Docker sysctl。

3. **网关对齐 sing-box 1.14+ 与覆盖/nft 联动边界**：
   - 与 [ADR 0018](0018-studio-compiles-for-sing-box-1-14.md) 一致，网关覆盖与集成校验统一面向 sing-box 1.14+；`mixed-in`、`tproxy-in`、`dns-in` 统一监听 `::`，并在 nft 中覆盖 IPv4/IPv6 LAN `:53` 劫持（含探测/配置的公网 IPv6 前缀）与 `dnsmasq` 等指定 GID 放行，避免 DNS 泄漏与循环。
   - **宿主专属信息留在网关覆盖**：当源配置包含 `dns` 且未声明 `type: "hosts"` 时，默认注入 `canto-hosts`（使用 sing-box 1.14 `preferred_by`，读取 `/etc/hosts` 并支持开关与路径配置）；支持可选 `[singbox].clash_api_listen` 覆盖监听地址。
   - **分流语义留在配置模板**：`action: "sniff"` 不由网关静默注入，仅在缺失时打印警告提醒。
   - **运行时 nft 联动**：自动从最终运行时配置提取 FakeIP IPv4 网段（在 nft 中跳过 `@cnip` 与端口限制强制捕获）与 `clash_api` 端口（加入 `input_protect` 拒绝 WAN 访问）；源配置刷新在落盘与重启前先原子更新 `table inet canto`（失败则保留旧配置与旧规则），`cn_ip.txt` 周期刷新同样先原子更新 `table inet canto` 再写盘，并支持 `SIGHUP` 触发即时刷新。

## 备选方案

- **按意图拆为 `redirect`（仅 TCP）+ `tproxy`（含 UDP）**：虽在 [ADR 0010](0010-gateway-owns-nft.md) 中提出过，但会引入两套捕获链与入站切换复杂度，且现网实际开启了 UDP，单路径 `tproxy` 故障面更小。
- **对齐 ShellCrash `Mix`（TCP `redirect` + UDP `tun`）**：重新引入 `utun` 网卡、推翻 [ADR 0011](0011-tproxy-only-cn-ip-file.md)，且每次 `fw4 reload` 均需动态维护 `fw4` 规则，维护成本高。
- **运行时自动向 `table inet fw4` 插入规则**：容易与 `fw4 reload` 冲突或因异常退出遗留脏规则，违背 [ADR 0006](0006-no-shellcrash-uninstaller.md) 的表级隔离原则。
- **将 `/etc/hosts` 规则写进 Web Studio 配置模板**：会将跨平台模板耦合到网关本地文件路径，不如在网关覆盖阶段按宿主环境注入干净。

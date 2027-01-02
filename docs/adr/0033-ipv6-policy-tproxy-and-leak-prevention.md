---
status: accepted
---

# 三态 IPv6 策略（直通 / `tproxy` 捕获 / `block` 防泄漏）、`cn_ipv6.txt` 治理与 IPv6 转发诊断契约

扩展 [ADR 0008](0008-intent-first-network-configuration.md)、[ADR 0011](0011-tproxy-only-cn-ip-file.md)、[ADR 0026](0026-unified-tproxy-and-openwrt-gateway-boundary.md)、[ADR 0028](0028-cn-ip-list-refresh-and-source-governance.md) 与 [ADR 0032](0032-dynamic-network-topology-netlink-refresh.md)：为**网关**确立可控的三态**IPv6 策略**、IPv6 `table 167` 策略路由、FakeIP `inet6_range` 捕获、**大陆 IP 列表** IPv6（`cn_ipv6.txt`）治理以及不静默篡改宿主机 IPv6 转发 sysctl 的诊断边界（Issue [#104](https://github.com/thunderfury-org/canto/issues/104)）。

## 背景

此前 canto 仅在 `dns_prerouting` / `dns_output` 中覆盖了 IPv6 `:53` DNS 防泄漏，`tproxy_prerouting`、`tproxy_output` 与 `tproxy_mark_out` 链首均直接 `meta nfproto ipv6 return`，策略路由与 Netlink 规则监听也仅覆盖 IPv4。在双栈网络环境下：

1. 若上游节点支持 IPv6，用户希望将 LAN / Docker / 本机的 IPv6 数据流量透明送入 `tproxy-in`（已监听 `::`），并正确处理 FakeIPv6（`inet6_range`）、LAN 公网 PD 前缀互访绕过、保留地址绕过与大陆 IPv6 绕过。
2. 若上游节点不支持 IPv6，开启 IPv6 `tproxy` 会导致连接失败或超时，而直接放通又会使非大陆 IPv6（如 DoH 或 IPv6 字面量直连）静默泄漏。

## 决定

1. **三态 IPv6 策略（`Ipv6Policy`）与向后兼容配置模型**：
   - 在 `NetworkSettings` 新增 `ipv6: Ipv6Policy`（`passthrough` / `tproxy` / `block`，默认 `passthrough`）、`cn_ipv6_urls: Vec<String>`（HTTP(S) URL 校验与去重）及 `docker_ipv6_cidrs: Vec<String>`（IPv6 CIDR 校验）；`work_dir/gateway.json` 沿用 `snake_case`，HTTP `/api/gateway/*` 使用 `camelCase`（`ipv6`、`cnIpv6Urls`、`dockerIpv6Cidrs`），缺省字段向后兼容。
   - 统一使用 **IPv6 策略** 术语（避免使用领域术语表禁用的「模式 / 代理模式」）。
   - `network.ipv6`、`network.cn_ipv6_urls`、`network.docker_ipv6_cidrs` 全部归类为 `Tier1NetworkOnly`：在线在三种 IPv6 策略间切换走原子 `nft -f -` 与按需增删 IPv6 策略路由，**不重启 `sing-box`**。

2. **nftables 三态编排（单事务 `table inet canto`）**：
   - **`passthrough`（默认）**：与既有规则完全等价——`tproxy_*` 链首保留 `meta nfproto ipv6 return`，不生成 IPv6 保留集/拦截链，零读取/拉取 `cn_ipv6.txt`，保留 IPv6 DNS 劫持与 `input_protect`。
   - **`tproxy`**：生成 `reserved_ipv6`（涵盖 `::/128`、`::1/128`、`::ffff:0:0/96`、`64:ff9b::/96`、`100::/64`、`2001:db8::/32`、`fc00::/7`、`fe80::/10`、`ff00::/8`）、按需 `docker_ipv6` / `fakeip_ipv6` / `cnip_ipv6`；在 `tproxy_prerouting_capture_ipv6` 与 `tproxy_output` 中按 `:53 return` → `@fakeip_ipv6` 强制捕获（优先于 `@reserved_ipv6`、`@lan_ipv6`、`@cnip_ipv6` 与 `@proxy_ports`）→ `@reserved_ipv6 return` → `@lan_ipv6 return`（避免代理 LAN 公网 PD 前缀设备互访）→ `@cnip_ipv6 return` → 协议/端口过滤 `tproxy ip6 to :tproxy_port`；`tproxy_mark_out` 显式区分 `meta nfproto ipv4 ... tproxy ip to` 与 `meta nfproto ipv6 ... tproxy ip6 to`。
   - **`block`（防泄漏拦截）**：不安装 IPv6 `table 167` 策略路由，保留 IPv6 DNS 劫持与 `tproxy_*` 链首跳过 IPv6；新增 `ipv6_block_forward`（`lan` / `docker` 来源）与 `ipv6_block_output`（`local == true`），放行 `routing_mark`、`fwmark`、`bypass_marks`（output）、`ipv6-icmp` 与 `:53` TCP/UDP，在 `@reserved_ipv6` 之前对 `@fakeip_ipv6` 执行 `meta l4proto { tcp, udp } reject`（避免 ULA FakeIPv6 卡超时），随后放行 `@reserved_ipv6`、`@lan_ipv6` 与（`bypass_cn == true` 时的）`@cnip_ipv6`，对剩余全部端口 TCP/UDP 公网 IPv6 执行 `reject`（不受 `tcp`/`udp`/`ports` 配置收窄），使客户端 Happy Eyeballs 毫秒级回落 IPv4。
   - **Docker IPv6 来源规则**：`docker == true` 且非空 `docker_ipv6_cidrs` 时生成 `@docker_ipv6`；仅当 `docker_cidrs` 与 `docker_ipv6_cidrs` 均为空时对 Docker IPv6 沿用 `iifname "docker0"`，`input_protect` 与 `dns_prerouting` 同步对齐。

3. **IPv6 `table 167` 策略路由与 Netlink 自检**：
   - 仅当 `ipv6 == tproxy` 时安装 IPv6 `table 167` 策略路由（`ip -6 rule add fwmark <mark> pref <rule_priority - 1> lookup main suppress_prefixlength 0`、`pref <rule_priority> table 167` 与 `ip -6 route replace local default dev lo table 167`）。
   - 切离 `tproxy`、停机、`NetworkGuard::drop` 或 `canto clean-network` 均同步清理 IPv6 `table 167` 规则与路由，杜绝残留。
   - `NetlinkWatcher` 订阅组增加 `RTNLGRP_IPV6_RULE`（位掩码 `1 << 18`），只读自检 `check_policy_routing` 仅在 `ipv6 == tproxy` 时校验并修复 IPv6 规则与 `table 167` 本地路由。

4. **大陆 IPv6 列表（`cn_ipv6.txt`）惰性治理与统一控制面入口**：
   - 与 [ADR 0028](0028-cn-ip-list-refresh-and-source-governance.md) 对称落盘 `work_dir/cn_ipv6.txt` 与 `work_dir/cn_ipv6.meta.json`，内置有序三源回退（`testingcf.jsdelivr.net` → `fastly.jsdelivr.net` → `raw.githubusercontent.com` 的 `china_ipv6_list.txt`）；显式配置 `cn_ipv6_urls` 时不静默回退内置源。
   - 按 128-bit 区间解析、归零非规范主机位并告警、合并重叠/相邻区间并按 RFC 5952 格式化，严格拒绝 `::/0`（含多段合并覆盖 `0..=u128::MAX`）与超过 `2 MiB` 的输入，支持 HTTP 条件请求与无变化零写盘。
   - **惰性激活**：仅当 `network.enabled == true && bypass_cn == true && ipv6 != passthrough` 时加载与刷新 `cn_ipv6.txt`；`passthrough` 下零网络与磁盘开销。
   - 复用既有 `canto refresh cn-ip [--force]`、`POST /api/gateway/refresh/cn-ip`、`canto config update-cn-ip [--force]` 与 `SIGHUP`，在 `cn_ipv6` 激活态下同批处理 v4/v6 并经单次 `nft -f -` 原子提交；单方失败保留该方旧列表且不回滚另一方成功更新，整体返回失败状态码提示运维关注；在 `CnIpObservabilitySnapshot` / DTO 新增 `#[serde(default)] ipv6` 子观测块独立展示 IPv6 状态。

5. **不静默修改宿主机 IPv6 `forwarding` 与扩展 `br_netfilter` 诊断**：
   - `prepare_kernel_tproxy()` **不**自动写入 `net.ipv6.conf.all.forwarding=1`，因为 Linux 在 WAN 接口默认 `accept_ra=1` 时开启全局 IPv6 转发会丢弃 SLAAC 默认路由。
   - 在 `ipv6 != passthrough && (lan || docker)` 时，由启动自检与 `GatewayDiagnosticsSnapshot` 只读检查 `/proc/sys/net/ipv6/conf/all/forwarding`，为 `0` 时输出含可复制修复命令及 `accept_ra=2` 提示的 `DiagnosticWarning`。
   - 在 `ipv6 == tproxy && (lan || docker)` 时，扩展 `br_netfilter` 诊断同步检查 `/proc/sys/net/bridge/bridge-nf-call-ip6tables` 与单网桥 `nf_call_ip6tables` 冲突。

## 备选方案

- **在源配置覆盖阶段注入 DNS AAAA 过滤实现 IPv6 防泄漏**：会篡改用户源配置 DNS 语义、破坏大陆 IPv6 正常访问且无法拦住 DoH 与 IPv6 字面量直连；防火墙层 `reject` 在不改写源配置的前提下同时保留大陆/LAN IPv6 并使 Happy Eyeballs 毫秒级回落。
- **独立新增 `canto refresh cn-ipv6` 子命令与独立周期字段**：增加控制面入口、调度器与 UI 复杂度，且运维难以原子同步双栈大陆列表；统一归口 `refresh cn-ip` 并在快照中保留独立 `ipv6` 观测子块更清晰。
- **启动时自动设置 `net.ipv6.conf.all.forwarding=1`**：在非 OpenWrt Linux 宿主上极易意外打断基于 SLAAC 的 WAN IPv6 连通性；只读诊断告警 + 可复制修复命令更安全。

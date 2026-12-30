---
status: accepted
---

# 动态网络拓扑与 IPv6 PD 前缀变更时的 Netlink 监听与自检刷新契约

扩展 [ADR 0026](0026-unified-tproxy-and-openwrt-gateway-boundary.md)、[ADR 0027](0027-gateway-control-socket-and-source-refresh.md) 与 [ADR 0028](0028-cn-ip-list-refresh-and-source-governance.md)：确立**网关**运行期对 LAN IPv4 / IPv6 PD 前缀、`table 167` 策略路由与 `table inet canto` 的自动监听、只读自检与按需原子**刷新**契约（Issue [#102](https://github.com/thunderfury-org/canto/issues/102)）。

## 背景

此前 `@lan_ipv4` 与 `@lan_ipv6` 仅在 `NetworkGuard::start` 和配置 `reconfigure` 时一次性探测。国内家宽 OpenWrt PPPoE 断线重拨会轮换公网 IPv6 PD 前缀，导致：

1. `@lan_ipv6` 残留旧前缀且缺失新前缀，LAN 客户端的 IPv6 `:53` DNS 查询绕过 `dns_prerouting`（DNS 泄漏），同时 `input_protect` 拦断新前缀访问 `mixed_port`、`clash_api` 与受保护的控制台端口。
2. `GatewayDiagnosticsSnapshot` 每次查询都会实时重探宿主路由，而 `NetworkGuard` 仍执行启动期缓存集合，掩盖了真实拓扑漂移。
3. `table 167` 策略路由缺少只读健康检查，`table inet canto` 被外部意外删除时也缺少轻量自愈入口。

## 决定

1. **进程内 Linux Netlink 监听为主触发，OpenWrt hotplug 为互补兜底**：
   - Linux 下只要网络捕获处于激活态，自动启动进程内 `AF_NETLINK`（`NETLINK_ROUTE`）监听（订阅 `RTMGRP_IPV4_IFADDR | RTMGRP_IPV6_IFADDR | RTMGRP_IPV4_ROUTE | RTMGRP_IPV6_ROUTE | RTMGRP_IPV4_RULE`），零新增 `gateway.json` 调参字段；非 Linux 目标编译为空实现（`watcher_active = false`）。
   - 采用内置 **`2s` trailing debounce + `10s` max-wait** 合并 PPPoE 重拨期间的突发事件；socket 绑定失败时优雅降级（告警一次并置 `watcher_active = false`，不阻断网关运行）；遇到 `ENOBUFS` 缓冲区溢出时仍调度一次防抖对账。
   - 保留 `deploy/openwrt/95-canto.hotplug`（安装到 `/etc/hotplug.d/iface/95-canto`），监听 `ifup` / `ifupdate` / `ifdown`（跳过 `loopback`），在控制 socket 存在时后台异步触发 `canto refresh network` 并立即 `exit 0`，绝不阻塞 `netifd`。

2. **自触发事件抑制与防反馈环**：
   - 在执行策略路由修复、`table inet canto` 重建或 Tier-1/Tier-2 网络重配后，清空待处理突发事件、非阻塞排空 socket 缓冲，并进入 **`2s` 冷却抑制窗口**，避免修复 `ip rule` / `ip route` 自身触发 Netlink 死循环。

3. **只读自检、严格错误传播与单事务原子刷新**：
   - LAN IPv4 / IPv6 CIDR 重探尊重显式 `lan_cidrs` / `lan_ipv6_cidrs` 配置；比较前统一做 RFC 5952 规范化、排序与去重，路由表顺序变化不触发无效重写。
   - 实时刷新严格区分 `ip -4 route` / `ip -6 route` 执行失败（传播错误并保留现有 `@lan_ipv4`/`@lan_ipv6`）与成功的空公网 IPv6 探测结果（合法回落至基线 `fe80::/10, fc00::/7`）。
   - 对 `table 167` 策略路由执行只读校验（核验 `pref (rule_priority - 1)` `lookup main suppress_prefixlength 0`、`pref rule_priority` `lookup 167` 完整 fwmark 匹配以及 `table 167` 的 `local default dev lo` / `local 0.0.0.0/0 dev lo`），并对 `table inet canto` 执行只读存在性校验；仅在漂移、表缺失或 `--force` 时才幂等修复或通过单事务 `nft -f -` 原子替换。
   - 无变化时返回 `unchanged`，零 `nft` / `ip` 写入、零写盘、不重启 `sing-box`；刷新失败保留现有规则与 `sing-box` 进程，绝不切换生命周期至 `Error`。

4. **控制面并发、状态契约与观测噪声控制**：
   - 在 `GatewayControlHandle` 新增独立 `network_inflight` 单飞槽位（与 `source` / `cn_ip` 相同的非 force 合并与 force 等待语义）并纳入 `any_inflight()`，与生命周期操作严格互斥。
   - 非运行态优先返回 `409 Conflict`；运行态未启用流量捕获返回不可用错误（HTTP `400` / CLI 非零）；外部 `ip`/`nft` 探测与变更经 `tokio::task::spawn_blocking` 执行，不阻塞异步信号取消路径。
   - 新增 `RefreshTrigger::Netlink`、`canto refresh network [--force]`、`POST /api/gateway/refresh/network` 以及向后兼容（`#[serde(default)]`）的 `network` 观测块；`canto status` 与**网关控制台**诊断面板展示实时探测与 `applied_lan_*` 的拓扑漂移提示。
   - `LogRingBuffer` 对常规 Netlink 触发的 `unchanged` 结果保持静默（仅写 `debug` 日志），仅记录 `applied`、`failed` 与 `manual` 刷新。

5. **既有边界保持不变**：
   - `SIGHUP` 继续专用于从磁盘重载 `cn_ip.txt`（[ADR 0027](0027-gateway-control-socket-and-source-refresh.md) / [ADR 0028](0028-cn-ip-list-refresh-and-source-governance.md)），不复用为网络拓扑刷新。
   - 运行期不修改 OpenWrt `table inet fw4` 或宿主机 sysctl（[ADR 0026](0026-unified-tproxy-and-openwrt-gateway-boundary.md)）。
   - 不改为局部 `flush set` / `add element`，继续统一采用单事务全表 `nft -f -` 原子替换。

## 备选方案

- **仅依赖 OpenWrt `/etc/hotplug.d/iface/` 脚本**：无法覆盖非 OpenWrt Linux 或宿主机侧动态增删前缀/策略路由场景，且无法自动检测外部意外删表或路由漂移。
- **固定周期轮询 `ip route` / `ip rule`**：持续产生子进程开销或延迟过长；Netlink 事件驱动在常态下零轮询开销。
- **将防抖间隔或开关暴露到 `gateway.json`**：增加用户心智负担与配置漂移面；内置保守常数已覆盖主流 PPPoE 与虚拟化场景。

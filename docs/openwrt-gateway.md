# OpenWrt 生产网关切换与回滚指南

本文面向已运行 `fw4`（nftables）的 OpenWrt / ImmortalWrt 网关，按 [ADR 0026](adr/0026-unified-tproxy-and-openwrt-gateway-boundary.md) 与 [ADR 0006](adr/0006-no-shellcrash-uninstaller.md) 的统一 `tproxy` 方案替换 ShellCrash。

canto **不**自动卸载 ShellCrash，也**不**在运行时动态改写 `table inet fw4`。**sing-box 二进制**现已按 [ADR 0029](adr/0029-sing-box-binary-download-verification-and-safe-update.md) 支持官方 GitHub Release 强制 SHA256 校验下载、离线安装、两阶段在线安全**二进制更新**与健康窗口自动回滚（默认 `keep_backup = false` 以节省 OpenWrt 闪存）。

## 1. 前置准备

1. **构建 musl 静态二进制**（按网关架构选择其一）：
   - `x86_64`：`cargo build --release --target x86_64-unknown-linux-musl`
   - `aarch64`：`cross build --release --target aarch64-unknown-linux-musl`
   - `armv7`：`cross build --release --target armv7-unknown-linux-musleabihf`
2. **准备 sing-box 1.14+ 二进制**：可自行准备（如 `/usr/bin/sing-box`），或配置 `[singbox.update]` 后使用 `canto --config /etc/canto/canto.toml singbox install` 离线校验安装（默认裸名 `"sing-box"` 托管在 `work_dir/bin/sing-box`，显式路径原地原子托管，Linux 自动优先选择 `-musl` 全静态变体）。确认 `sing-box version` 可执行。
3. **确认内核与基础依赖**：
   - `nft_tproxy`、`nf_tproxy_ipv4`、`nft_redir` 可用。OpenWrt 的 `flow_offloading` 与 `fullcone` 仅作用于未被劫持的直连转发流量，可保持开启。
   - 已安装 `ip-tiny` 或 `ip-full`（支持 `ip rule add ... suppress_prefixlength 0`），以及 `ca-bundle`（用于 HTTPS 拉取源配置与 `cn_ip.txt`）。
4. **关闭 `br_netfilter` 冲突（安装 `dockerd` 的 OpenWrt 必看）**：
   - OpenWrt 的 `dockerd` 包会安装 `/etc/sysctl.d/12-br-netfilter-ip.conf`，将 `net.bridge.bridge-nf-call-iptables` 与 `bridge-nf-call-ip6tables` 全局设为 `1`。
   - 该开关会让网桥（`br-lan`，以及 `docker = true` 时的 `docker0`）在 L2 阶段提前执行 `tproxy`（绑定 `skb->sk` 并打标），上送 L3 `ip_rcv_core()` 时却被 `skb_orphan()` 清空 `skb->sk` 且不会重跑 `tproxy`，导致 LAN/Docker 流量超时，若本机同时监听 `:80`/`:443` 还会出现 `Ip:OutNoRoutes` 与 `TcpExt:ListenDrops` 1:1 同步增长。
   - 在 `/etc/sysctl.conf` 追加以下配置（覆盖 `12-br-netfilter-ip.conf`）并执行 `sysctl -p` 立即生效：
     ```ini
     net.bridge.bridge-nf-call-iptables = 0
     net.bridge.bridge-nf-call-ip6tables = 0
     ```
   - 仅当 `docker = false` 且确有 `docker0` 同网桥 L2 容器隔离需求时，才单独执行 `ip link set docker0 type bridge nf_call_iptables 1`，避免全局波及 `br-lan`。
5. **确认配置模板**：Web Studio 源配置建议包含 `action: "sniff"` 规则（缺失时 canto 启动与 `status` 会打印告警）。`/etc/hosts` 本地解析与可选 `clash_api_listen` 由 canto 覆盖注入，无需写进跨平台配置模板。

## 2. 安装文件

将以下文件上传至网关（保留 ShellCrash 目录不动，方便秒级回滚）：

```sh
install -m 0755 canto /usr/bin/canto
mkdir -p /etc/canto/run
install -m 0600 deploy/openwrt/canto.toml.example /etc/canto/canto.toml
install -m 0755 deploy/openwrt/canto.init /etc/init.d/canto
install -m 0644 deploy/openwrt/90-canto.nft /usr/share/nftables.d/chain-pre/input/90-canto.nft
```

按实际环境编辑 `/etc/canto/canto.toml`：
- 将 `[singbox].source` 改为你的 Web Studio `/sub/:token` 或本地 JSON 路径。
- 如修改过 `[network].fwmark`，同步修改 `/usr/share/nftables.d/chain-pre/input/90-canto.nft` 中的十六进制标记值。
- 若使用自定义 Docker 网桥（非 `docker0`），在 `docker_cidrs` 中填写网桥 CIDR（不要通配 `br-*`，以免误伤 `br-lan`）。
- 若未来切到 `ports = "all"` 且希望 Tailscale 流量绕过代理，在 `bypass_marks` 中加入 `["0x80000/0xff0000"]`。

加载静态 `fw4` 片段并做预检：

```sh
fw4 reload
canto --config /etc/canto/canto.toml config check
canto --config /etc/canto/canto.toml status
```

`status` 会报告 `hosts` 覆盖、FakeIP 网段、`clash_api` 端口保护、自动识别的 `dnsmasq` GID、LAN IPv6 前缀、`fw4 syn_flood` 检查结果、`br_netfilter`（`bridge-nf-call-iptables`）冲突检查及 `sniff` 规则提醒。

## 3. 切换（先停 ShellCrash，再启 canto）

```sh
# 1. 停止并禁用 ShellCrash（保留配置以便回滚）
/etc/init.d/shellcrash stop
/etc/init.d/shellcrash disable

# 2. 确认无残留 ShellCrash 表与策略路由
nft list table inet shellcrash 2>/dev/null && echo "WARNING: shellcrash table still exists"
ip rule show

# 3. 启用并启动 canto
/etc/init.d/canto enable
/etc/init.d/canto start
```

## 4. 验收检查

```sh
nft list table inet canto | head -n 40
ip rule show                    # 应看到 999: from all fwmark 0x67891 lookup main suppress_prefixlength 0 与 1000: from all fwmark 0x67891 lookup 167
ip route show table 167         # 应看到 local default dev lo
canto --config /etc/canto/canto.toml status
```

功能检查：
- 局域网设备与本机访问海外站点走代理（含 FakeIP 非常用端口与 UDP）。
- 大陆 IP（`@cnip`）与非 FakeIP 非常用端口直连放行。
- `/etc/hosts` 中定义的域名解析正常，`.lan` 域名无 DNS 环路。
- LAN IPv6 DNS 请求被劫持至 `:1053`，WAN 无法访问 `7890/7893/1053` 与 `clash_api` 端口。
- 需要手动触发源配置刷新时可执行（URL 与本地文件源均支持，并发自动/手动刷新单飞合并）：
  ```sh
  canto --config /etc/canto/canto.toml refresh
  # 跳过 If-None-Match / If-Modified-Since 强制全量拉取：
  canto --config /etc/canto/canto.toml refresh source --force
  ```
  `canto --config /etc/canto/canto.toml status` 在网关运行中直接读取 `work_dir/canto.sock` 的内存运行态（不会重复请求上游）；低频缓存元数据 `work_dir/source-cache.meta.json` 仅在缓存内容或校验头变化时写入闪存，`304`/无变化/失败重试零写盘。
- 需要在线刷新 `cn_ip.txt`（多源回退、CIDR 规范化合并、条件请求、无变化零写盘，不重启 `sing-box`）时可执行：
  ```sh
  canto --config /etc/canto/canto.toml refresh cn-ip
  # 跳过 If-None-Match / If-Modified-Since 强制拉取（集合未变仍跳过 nft 与写盘）：
  canto --config /etc/canto/canto.toml refresh cn-ip --force
  ```
- 需要离线更新 `cn_ip.txt` 时可执行（不影响运行中网关，可配合 `SIGHUP` 从磁盘重载且保留 `cn_ip.meta.json` 条件请求头）：
  ```sh
  canto --config /etc/canto/canto.toml config update-cn-ip
  # 强制忽略条件请求头：
  canto --config /etc/canto/canto.toml config update-cn-ip --force
  killall -HUP canto   # 通知运行中的 canto 立即原子更新 @cnip（零写盘，不重启 sing-box）
  ```
  自定义来源可在 `[network].cn_ip_urls` 配置多个 `http://` / `https://` 地址（留空走内置三源有序回退）；`canto status` 在线展示 `cn_ip` 运行态与刷新观测，离线展示 `cn_ip.txt` 条数与 `cn_ip.meta.json`。
- 需要检查、安装、在线安全更新或回滚 **sing-box 二进制**时可执行（在线与离线命令硬分离，禁止静默降级；下载全链路强制校验 GitHub API `assets[].digest` SHA256，默认追踪 `"1.14"` 稳定系列）：
  ```sh
  canto --config /etc/canto/canto.toml singbox check                 # 纯只读检查，零写盘
  canto --config /etc/canto/canto.toml singbox install               # 仅网关未运行时离线安装
  canto --config /etc/canto/canto.toml singbox update                # 经 canto.sock 在线两阶段更新（不拆 nft，10s 健康窗口自动回滚）
  canto --config /etc/canto/canto.toml singbox rollback [--offline]  # 存在 <binary>.prev 时回滚
  ```
  `keep_backup = false`（默认）会在健康窗口通过后自动删除 `<binary>.prev` 以节约 OpenWrt 闪存空间；若需随时手动回滚可设为 `true`。`canto status` 在线经 UDS 读取运行态、离线读 `work_dir/sing-box.meta.json`，均不发 GitHub API 请求。
- `deploy/openwrt/canto.init` 已配置 `term_timeout 10` 并在 `service_stopped()` 等待旧实例完全退出后再执行 `clean-network`，避免 `restart` 时误删新实例规则，同时保留强杀后的兜底清理。

## 5. 一键回滚到 ShellCrash

```sh
/etc/init.d/canto stop
/etc/init.d/canto disable
canto --config /etc/canto/canto.toml clean-network
/etc/init.d/shellcrash enable
/etc/init.d/shellcrash start
```

如需一并移除静态 `fw4` 片段：

```sh
rm -f /usr/share/nftables.d/chain-pre/input/90-canto.nft
fw4 reload
```

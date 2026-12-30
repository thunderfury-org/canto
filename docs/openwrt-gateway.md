# OpenWrt 生产网关部署、切换与回滚指南

本文面向已运行 `fw4`（nftables）的 OpenWrt / ImmortalWrt 网关，按 [ADR 0026](adr/0026-unified-tproxy-and-openwrt-gateway-boundary.md)、[ADR 0029](adr/0029-sing-box-binary-download-verification-and-safe-update.md) 与 [ADR 0030](adr/0030-gateway-console-and-managed-config.md) 的统一 `tproxy` 与 **Web-first 网关控制台**方案替换 ShellCrash。

canto **不**自动卸载 ShellCrash，也**不**在运行时动态改写 `table inet fw4`。静态**引导配置** `/etc/canto/canto.toml` 与托管**网关配置** `/etc/canto/run/gateway.json` 彻底分离：旧格式 `canto.toml` 中的 `[singbox]` / `[network]` 节不再兼容。

## 1. 前置准备

1. **构建 musl 静态二进制**（按网关架构选择其一）：
   - `x86_64`：`cargo build --release --target x86_64-unknown-linux-musl`
   - `aarch64`：`cross build --release --target aarch64-unknown-linux-musl`
   - `armv7`：`cross build --release --target armv7-unknown-linux-musleabihf`
2. **确认内核与基础依赖**：
   - `nft_tproxy`、`nf_tproxy_ipv4`、`nft_redir` 可用。OpenWrt 的 `flow_offloading` 与 `fullcone` 仅作用于未被劫持的直连转发流量，可保持开启。
   - 已安装 `ip-tiny` 或 `ip-full`（支持 `ip rule add ... suppress_prefixlength 0`），以及 `ca-bundle`（用于 HTTPS 拉取**源配置**、**大陆 IP 列表**与 **sing-box 二进制**）。
3. **关闭 `br_netfilter` 冲突（安装 `dockerd` 的 OpenWrt 必看）**：
   - OpenWrt 的 `dockerd` 包会安装 `/etc/sysctl.d/12-br-netfilter-ip.conf`，将 `net.bridge.bridge-nf-call-iptables` 与 `bridge-nf-call-ip6tables` 全局设为 `1`。
   - 该开关会让网桥（`br-lan`，以及 `docker = true` 时的 `docker0`）在 L2 阶段提前执行 `tproxy`，上送 L3 `ip_rcv_core()` 时却被 `skb_orphan()` 清空 `skb->sk` 且不会重跑 `tproxy`，导致 LAN/Docker 流量超时。
   - 在 `/etc/sysctl.conf` 追加以下配置（覆盖 `12-br-netfilter-ip.conf`）并执行 `sysctl -p` 立即生效：
     ```ini
     net.bridge.bridge-nf-call-iptables = 0
     net.bridge.bridge-nf-call-ip6tables = 0
     ```
   - 仅当 `docker = false` 且确有 `docker0` 同网桥 L2 容器隔离需求时，才单独执行 `ip link set docker0 type bridge nf_call_iptables 1`，避免全局波及 `br-lan`。
4. **sing-box 1.14+ 二进制**：可在下一步的**网关控制台**五步页面初始化向导中直接下载校验安装（默认托管在 `work_dir/bin/sing-box`，Linux 自动优先 `-musl` 全静态变体），也可自行预装至 `/usr/bin/sing-box`。

## 2. 安装引导配置并启动网关控制台

将以下文件上传至网关（保留 ShellCrash 目录不动，方便秒级回滚）：

```sh
install -m 0755 canto /usr/bin/canto
mkdir -p /etc/canto/run
install -m 0600 deploy/openwrt/canto.toml.example /etc/canto/canto.toml
install -m 0755 deploy/openwrt/canto.init /etc/init.d/canto
install -m 0644 deploy/openwrt/90-canto.nft /usr/share/nftables.d/chain-pre/input/90-canto.nft
install -m 0755 deploy/openwrt/95-canto.hotplug /etc/hotplug.d/iface/95-canto
fw4 reload
```

`deploy/openwrt/canto.toml.example` 已是纯**引导配置**（`web.enabled = true`、`studio = false`、`gateway = true`、`wan_access = false`），无需预先手工填写 `source` 或 `[network]`。

启用并启动服务（此时尚无 `gateway.json`，进程以 `uninitialized` 状态在线等待初始化，不会接管流量）：

```sh
/etc/init.d/canto enable
/etc/init.d/canto start
```

> 零配置文件临时试跑也可直接执行：`canto run --gateway-web`。

## 3. Web-first 首次设密与五步初始化向导

从局域网设备打开浏览器访问 `http://<网关 LAN IP>:5800`：

1. **私网首次设密**：首次访问自动进入「初始化管理员密码」界面（长度至少 8 位，以加盐哈希写入 `/etc/canto/run/auth.json`，权限 `0600`）。该接口仅放行 loopback、RFC1918 IPv4 与 ULA / 链路本地 IPv6，公网请求会被拒绝（`403`）。
2. **五步页面初始化向导**（`uninitialized` 态自动呈现，后续也可在概览页随时点击「初始化向导」重新核验）：
   - **Step 1 环境预检**：检查 `nft` / `ip` 可用性、探测到的 LAN CIDR、`dnsmasq` GID，以及 `fw4 syn_flood` / `br_netfilter` 告警并提供一键复制修复命令（canto 不会自动篡改宿主机 `fw4` 或 sysctl 规则）。
   - **Step 2 准备 sing-box 二进制**：查看本地探测版本（要求 `>= 1.14.0`），可按需配置版本频道、镜像前缀与 GitHub API 反代，并一键在待机态完成强制 SHA256 下载校验安装。
   - **Step 3 配置源地址与预检**：填入本地 JSON 路径或 HTTP(S) URL（例如 Web Studio 的 `/sub/:token`；混合模式可直接下拉选用本机已发布**订阅**），点击「测试拉取并校验」确认覆盖与 `sing-box check` 通过。
   - **Step 4 配置劫持意图与网络参数**：设置是否启用透明代理捕获、`lan` / `local` / `docker`、`tcp` / `udp`、端口范围、`bypass_cn`、`hosts_enabled`、可选 `clash_api_listen` 与 `clash_api_ui_url` 外链，并点击「预览 nftables 规则」做只读核验。
   - **Step 5 一键启动网关**：切换前先停止并禁用 ShellCrash（见第 4 节），然后点击「保存配置并启动网关」。系统将原子写入 `/etc/canto/run/gateway.json`、接管网络并观察健康窗口；启动失败会停留在 Step 5 显示精准原因供修改重试。

后续日常调整参数、在线改密与查看只读**引导配置**状态，均在 `网关配置` 页面完成；运行态变更会通过**确认弹窗**提示影响面，并在 Tier-2 切换失败时自动回滚至变更前可用配置。

## 4. 切换 ShellCrash 时序（启动前执行）

在向导 Step 5 点击「保存配置并启动网关」之前，执行以下停机命令：

```sh
# 1. 停止并禁用 ShellCrash（保留配置以便回滚）
/etc/init.d/shellcrash stop
/etc/init.d/shellcrash disable

# 2. 确认无残留 ShellCrash 表与策略路由
nft list table inet shellcrash 2>/dev/null && echo "WARNING: shellcrash table still exists"
ip rule show
```

如在「网关配置 -> 高级配置」中修改过 `fwmark`，同步修改 `/usr/share/nftables.d/chain-pre/input/90-canto.nft` 中的十六进制标记值并执行 `fw4 reload`。

## 5. 验收检查与 CLI 运维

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
- LAN IPv6 DNS 请求被劫持至 `:1053`，WAN 无法访问 `7890/7893/1053`、`clash_api` 端口以及默认受保护的控制台端口 `:5800`（`wan_access = false`）。
- 在**网关控制台**「日志」页可实时查看 `canto` 与 `sing_box` 内存日志流（纯内存环形缓冲，零闪存磨损）。

除页面按钮外，仍可通过 CLI 执行自动化/离线运维（统一读取 `/etc/canto/run/gateway.json`）：

```sh
# 源配置、大陆 IP 列表与网络拓扑/策略路由自检刷新
canto --config /etc/canto/canto.toml refresh source [--force]
canto --config /etc/canto/canto.toml refresh cn-ip [--force]
canto --config /etc/canto/canto.toml refresh network [--force]

# 离线更新 cn_ip.txt + SIGHUP 零写盘重载
canto --config /etc/canto/canto.toml config update-cn-ip [--force]
killall -HUP canto

# sing-box 二进制检查 / 离线安装 / 在线两阶段更新 / 回滚
canto --config /etc/canto/canto.toml singbox check
canto --config /etc/canto/canto.toml singbox install
canto --config /etc/canto/canto.toml singbox update
canto --config /etc/canto/canto.toml singbox rollback [--offline]
```

`deploy/openwrt/canto.init` 已配置 `term_timeout 10` 并在 `service_stopped()` 等待旧实例完全退出后再执行 `clean-network`，避免 `restart` 时误删新实例规则，同时保留强杀后的兜底清理。

`deploy/openwrt/95-canto.hotplug`（安装至 `/etc/hotplug.d/iface/95-canto`）作为进程内 Linux Netlink 监听的互补兜底：在 `ifup` / `ifupdate` / `ifdown`（跳过 `loopback`）且控制 socket 存在时异步后台触发 `canto refresh network`，并立即以 `0` 退出，绝不阻塞 `netifd`。如将 `work_dir` 改为非默认路径，同步调整脚本中的 `SOCK` 变量。

## 6. 一键回滚到 ShellCrash

```sh
/etc/init.d/canto stop
/etc/init.d/canto disable
canto --config /etc/canto/canto.toml clean-network
/etc/init.d/shellcrash enable
/etc/init.d/shellcrash start
```

如需一并移除静态 `fw4` 片段：

```sh
rm -f /usr/share/nftables.d/chain-pre/input/90-canto.nft /etc/hotplug.d/iface/95-canto
fw4 reload
```

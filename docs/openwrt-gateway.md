# OpenWrt 生产网关切换与回滚指南

本文面向已运行 `fw4`（nftables）的 OpenWrt / ImmortalWrt 网关，按 [ADR 0026](adr/0026-unified-tproxy-and-openwrt-gateway-boundary.md) 与 [ADR 0006](adr/0006-no-shellcrash-uninstaller.md) 的统一 `tproxy` 方案替换 ShellCrash。

canto **不**自动卸载 ShellCrash，**不**下载 sing-box，也**不**在运行时动态改写 `table inet fw4`。

## 1. 前置准备

1. **构建 musl 静态二进制**（按网关架构选择其一）：
   - `x86_64`：`cargo build --release --target x86_64-unknown-linux-musl`
   - `aarch64`：`cross build --release --target aarch64-unknown-linux-musl`
   - `armv7`：`cross build --release --target armv7-unknown-linux-musleabihf`
2. **准备 sing-box 1.14+** 二进制（如 `/usr/bin/sing-box`），确认 `sing-box version` 可执行。
3. **确认内核能力**：`nft_tproxy`、`nf_tproxy_ipv4`、`nft_redir` 可用。OpenWrt 的 `flow_offloading` 与 `fullcone` 仅作用于未被劫持的直连转发流量，可保持开启。
4. **确认配置模板**：Web Studio 源配置建议包含 `action: "sniff"` 规则（缺失时 canto 启动与 `status` 会打印告警）。`/etc/hosts` 本地解析与可选 `clash_api_listen` 由 canto 覆盖注入，无需写进跨平台配置模板。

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

`status` 会报告 `hosts` 覆盖、FakeIP 网段、`clash_api` 端口保护、自动识别的 `dnsmasq` GID、LAN IPv6 前缀、`fw4 syn_flood` 检查结果及 `sniff` 规则提醒。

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
- 需要手动更新 `cn_ip.txt` 时可执行：
  ```sh
  canto --config /etc/canto/canto.toml config update-cnip
  killall -HUP canto   # 通知运行中的 canto 立即原子更新 @cnip（不重启 sing-box）
  ```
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

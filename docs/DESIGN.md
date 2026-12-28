# canto 系统架构与设计文档

本文档描述 canto **当前落地**的系统设计。捕获路径统一为 canto 持有的 `tproxy` nft（LAN / Docker prerouting + 本机 output），见 [ADR 0011](adr/0011-tproxy-only-cn-ip-file.md) 与 [ADR 0026](adr/0026-unified-tproxy-and-openwrt-gateway-boundary.md)。第 8 节是尚未做的，以及上家里 OpenWrt 的门槛。

透明入站选型见 [INBOUND.md](INBOUND.md)。已正式放弃 `redirect` 入站；仅 TCP 时 nft 只劫持 TCP，打开 UDP 时同时劫持 TCP 与 UDP，入站统一为 `tproxy-in`。

---

## 1. 背景与设计目标

### 1.1 现状痛点
在 Linux 路由器与嵌入式网关设备上，传统透明代理解决方案（如基于大量 Shell 脚本构建的工具）通常面临以下挑战：
* **执行环境碎片化**：不同固件与发行版中的 Shell 环境以及工具链行为不一致，边缘工况下容易出现脚本异常。
* **网络状态残留与断网风险**：脚本异常崩溃或被非正常终止时，残留的防火墙规则与策略路由往往未被清理。
* **缺乏强类型配置校验**：纯文本替换或拼接 JSON 极易生成非法配置，缺少前置语法检查。
* **进程管理与状态观测困难**：通过 PID 文件或轮询 `pidof` 进行进程监督的方式脆弱。

### 1.2 canto 设计目标
canto 采用 Rust 开发，定位为专注于 **sing-box（1.14+）** 的无依赖单二进制透明网关编排工具：
* **单静态二进制交付**：全静态链接（musl libc），无 glibc 或系统脚本解释器依赖。
* **数据面与控制面分离**：数据面复用 sing-box；canto 作为控制面，负责网络编排、运行时覆盖和进程监督。
* **原子化网络编排与 RAII 兜底**：使用 Linux 原生 `nftables` 与策略路由；`NetworkGuard` 在 SIGINT/SIGTERM 或进程退出时撤销规则。SIGKILL / OOM 无法走 Drop，需配合 systemd `ExecStop=canto clean-network`。残留的 `inet sing-box` 和名为 `canto` 的 tun 也会清掉。
* **源配置加载与启动覆盖**：启动必须提供完整 sing-box JSON（本地文件或 HTTP(S) URL，包括 Web Studio 的 `/sub/:token`）；canto 整段替换 `inbounds`，写入 `route.default_mark`，并关闭 `auto_detect_interface`，保证入站与 nftables 端口/防环标记对齐。URL 在运行中定时刷新：失败或覆盖结果未变则保持当前进程与 nftables；源配置有变则覆盖、check 并重启 sing-box。
* **可选 Web Studio**：`[web].enabled` 打开后内嵌配置生产端，管理模板、节点源与 Profile，经 Token 保护的 HTTP 订阅端点分发完整 JSON。

网关本身不做节点订阅 URI 转换。模板合并与 `{regex}` 标签展开只发生在 Web Studio。当前不做 TUI、设备过滤或 IPv6 劫持。上 OpenWrt 还缺的能力见第 8 节，不要把「当前不做」读成「永远不做」。

---

## 2. 总体架构与模块划分

项目采用单 crate 内部分包架构，代码组织于 `src/` 目录下：

```
canto
├── src/main.rs          # 程序主入口、CLI 分发与全局追踪日志配置
├── src/lib.rs           # 库级接口导出
├── src/cli/             # 基于 clap 的命令行参数与子命令模型
│   ├── mod.rs
│   └── args.rs
├── src/config/          # 配置管理与运行时覆盖
│   ├── mod.rs
│   ├── settings.rs      # canto.toml 序列化与反序列化
│   ├── source.rs        # 源地址（文件 / URL）、条件请求、缓存与元数据
│   ├── runtime.rs       # 运行时配置引擎（覆盖、校验、原子切换）
│   └── overlay.rs       # inbound / default_mark / hijack-dns 覆盖
├── src/singbox/         # sing-box 二进制下载、强制 SHA256 校验、安全解压与版本管理
│   ├── mod.rs           # 路径所有权、版本探测告警与 sing-box.meta.json
│   ├── version.rs       # SemVer 与 VersionSpec 契约（>= 1.14.0）
│   ├── platform.rs      # Linux -musl 优先 / 纯 Go 回退与 macOS 目标匹配
│   ├── archive.rs       # 白名单 Tar 安全解压与 RAII 临时文件清理
│   ├── github.rs        # GitHub Releases API 查询、流式下载与强制 SHA256 校验
│   └── ops.rs           # check / install / bootstrap / rollback 离线与预检流程
├── src/control/         # 网关本机控制面（UDS NDJSON、退避调度、单飞句柄）
│   ├── mod.rs
│   ├── protocol.rs      # 控制请求/响应与观测快照协议
│   ├── schedule.rs      # 周期刷新与封顶指数退避状态机
│   ├── singbox.rs       # sing-box 二进制更新单飞槽、Phase 1 预检与观测状态
│   ├── state.rs         # GatewayControlHandle 与单飞合并
│   └── uds.rs           # work_dir/canto.sock 服务与客户端
├── src/time.rs          # 共享 UTC RFC3339 时间格式化与解析
├── src/network/         # 透明代理网络编排
│   ├── mod.rs
│   ├── cnip.rs          # cn_ip.txt 规范化合并、多源回退、条件刷新与元数据
│   ├── host.rs          # sysctl 安全放宽、gid 探测与 fw4 syn_flood / br_netfilter 检查
│   ├── lan.rs           # LAN IPv4 / IPv6 CIDR 探测
│   ├── nftables.rs      # nftables ruleset 模板生成与单事务原子执行
│   ├── route.rs         # Linux 策略路由（pref 999 suppress_prefixlength 0 + pref 1000 table 167）
│   └── guard.rs         # RAII NetworkGuard 异常安全清理器与原子刷新
├── src/supervisor/      # 子进程监督
│   ├── mod.rs
│   ├── process.rs       # sing-box 启动、存活监督、日志分流与信号处理
│   └── switch.rs        # 二进制更新两阶段切换、10s 健康窗口与自动回滚
├── src/web/             # 可选 Web Studio（Axum + 嵌入式 Svelte）
│   ├── server.rs        # HTTP 服务绑定与优雅退出
│   ├── studio/          # 模板 / 节点源 / Profile / 标签展开
│   └── static_files.rs  # rust-embed 前端资源
└── src/error.rs         # 基于 thiserror 的统一强类型错误枚举
```

### 2.1 职责边界与协作流程
1. **启动阶段**：CLI 读取 `canto.toml` 并叠加 `CANTO_*` 环境变量覆盖。`[network].enabled` 默认为 `false`，`--no-network` / `network.enabled = false` 跳过网络接管；作为网关使用时需显式设置 `network.enabled = true`，启用时一律 tproxy：策略路由 + `table inet canto`。
2. **配置准备**：读取必填的 `[singbox].source`（本地文件或 HTTP(S) URL）。若 `[singbox.update].auto_download = true` 且目标 **sing-box 二进制**缺失，在准备源配置与加载 nftables 前先按强制 SHA256 校验完成引导下载（已有二进制绝不静默升级）。`run`、`config generate`、无 `--config` 的 `config check`、以及 `status` 走同一条拉取路径。覆盖 inbound 和 `auto_detect_interface`，写出 `config_path`，再调用 `sing-box check`。`bypass_cn` 时再读或下载 `cn_ip.txt`。
3. **网络接管**：check 通过后装策略路由和 `table inet canto`。
4. **进程托管**：`ProcessSupervisor` 异步拉起 sing-box，消费 stdout/stderr。源地址是 URL 且 `refresh_interval_secs > 0` 时，按间隔刷新：失败则保持当前进程与 nft；成功则覆盖、check、重启 sing-box，**不拆** nft。
5. **退出与恢复**：SIGINT/SIGTERM 或子进程退出时，先停止 sing-box，再由 `NetworkGuard` Drop 删除 `inet canto` 表和策略路由。刷新重启不会走到这一步。
6. **Web Studio（可选）**：`[web].enabled = true` 时与监督器并发。`[network].enabled = false` 且 Web 开启则为纯服务端：不拉源配置、不启动 sing-box、不装 nft。

### 2.2 Web Studio 生产端

见 [ADR 0012](adr/0012-web-studio-producer-coexistence.md)、[ADR 0015](adr/0015-modular-template-directory-and-canto-prefix.md) 与 [ADR 0016](adr/0016-web-studio-ui-patterns-and-visual-hierarchy.md)。状态落在 `work_dir/studio/`（`templates/<id>/` 模块化目录、`sources.json`、`profiles.json`）。管理 API `/api/*` 需要 `admin_token`；公开 `GET /sub/:token` 返回编译后的完整 sing-box JSON，可作为网关 `[singbox].source`。

网关消费该 URL 时走既有覆盖与刷新：失败保留 last-good 与当前 nft；覆盖后的 JSON 与当前 `config_path` 相同则不重启 sing-box。

---

## 3. 透明代理与网络编排设计

默认捕获是 canto 持有的 `table inet canto`：LAN prerouting tproxy，本机 output 打标后再 tproxy。仅 TCP 时 nft 只匹配 TCP；打开 UDP 时加上 UDP。`bypass_cn` 在 nft 里 `ip daddr @cnip return`，CIDR 来自规范化合并后的 `work_dir/cn_ip.txt`（配套低频元数据 `work_dir/cn_ip.meta.json`，见 [ADR 0028](adr/0028-cn-ip-list-refresh-and-source-governance.md)）。

### 3.1 核心数据链路

局域网劫持和本机回流拆成两条 prerouting 链，避免已打标回流包和 WAN 进站走进局域网规则。

```
LAN 客户端
      │
      ▼
tproxy_prerouting (mangle - 10)
      │
      ├─► IPv6 / 已打标 ──► RETURN
      ├─► 来源不在 lan_ipv4 ──► RETURN      # 不劫持 WAN 进站
      ├─► 目的是保留地址 / DNS 53 ──► RETURN
      └─► 其它 TCP/UDP ──► tproxy :tproxy_port 并打标

本机进程 outbound
      │
      ▼
tproxy_output
      │
      ├─► 已打标 / 保留地址 / DNS ──► RETURN
      └─► 其它 TCP/UDP ──► 仅打标
                              │
                              ▼
                        策略路由 table 167
                        local default dev lo
                              │
                              ▼
                  tproxy_mark_out (mangle)
                  已打标 TCP/UDP ──► tproxy :tproxy_port
```

DNS：
* prerouting NAT：同时劫持 LAN（IPv4 `@lan_ipv4` 与 IPv6 `@lan_ipv6`，含自动探测或配置的公网 IPv6 前缀）与可选 Docker（`docker0` 或 `@docker_ipv4`）来源的 53 端口 redirect 到 `dns_port`
* output NAT：本机 IPv4/IPv6 53 端口 redirect 到 `dns_port`
* 已打标流量（`routing_mark`、`fwmark`）及 `dns_bypass_gids`（Linux 自动识别 `dnsmasq` 组）放行，避免劫持 sing-box 上游 DNS 或与本机 `dnsmasq` 形成环路

FakeIP 与保护端口：
* 自动从运行时配置 `dns.servers`（`type == "fakeip"`）提取 `inet4_range` 写入 `@fakeip_ipv4`；命中 FakeIP 目的地址的流量在 `@reserved_ipv4`、`@cnip` 与端口过滤前强制捕获
* `input_protect` 允许 `lo`、LAN（IPv4 + IPv6）与 Docker 访问，拒绝非允许来源访问 `mixed_port`、`tproxy_port`、`dns_port` 以及检测到的 `clash_api` 端口

`input_protect` 拒绝非允许来源访问上述端口。禁止在 tproxy 链写无条件 `iif "lo" return`，否则本机回流无法 tproxy。

`lan_ipv4` 来自 `[network].lan_cidrs`（留空时自动探测 Linux `scope link`，跳过 wan/docker/tun 等接口，失败回退 RFC1918）；`lan_ipv6` 始终包含 `fe80::/10` 与 `fc00::/7` 基线，留空 `lan_ipv6_cidrs` 时叠加自动探测到的直连 LAN 公网 IPv6 前缀（过滤 `via` 网关路由），填写时校验并叠加至基线。`docker = true` 时留空 `docker_cidrs` 默认匹配 `iifname "docker0"`，填写后按 `@docker_ipv4` 源 CIDR 匹配（避免误伤 `br-lan`）。

### 3.2 nftables 专属表设计
* 所有规则集中在 `table inet canto`，运行时严禁修改 OpenWrt `table inet fw4`。
* 生效与刷新通过单次 `nft -f -`（`add table` + `delete table` + 重建）原子提交，消除空窗；清理时 `nft delete table inet canto`。
* interval 集合（`lan_ipv4`、`lan_ipv6`、`docker_ipv4`、`fakeip_ipv4`、`cnip`）均启用 `auto-merge`。
* 启动时若 `ip_forward=0` 则写成 `1`；`rp_filter` 仅在当前值为 `1` 时放宽到 `2`（不收紧 OpenWrt 的 `0`），不全局开启 `all/route_localnet = 1`；尝试 `modprobe nft_tproxy`。
* OpenWrt `fw4` 若启用 `synflood_protect`，由 `canto status` 与启动自检告警，并配合静态 `/usr/share/nftables.d/chain-pre/input/90-canto.nft` 声明式跳过 `syn_flood`。
* `canto status` 与启动自检会探测 `net.bridge.bridge-nf-call-iptables=1`（及单网桥 `nf_call_iptables=1`）对网桥 `tproxy` 的 `skb_orphan()` 冲突并告警，不静默篡改全局 Docker 网桥 sysctl。

### 3.3 策略路由与防回环
* `ip rule add fwmark <fwmark> pref <rule_priority - 1> lookup main suppress_prefixlength 0`（默认优先级 `999`）：在 OpenWrt / Linux 开启 `net.ipv4.conf.all.src_valid_mark = 1`（Tailscale / WireGuard 常见设置）时，确保 `fib_validate_source()` 反向校验 LAN / Docker 源地址能命中 `main` 表而非表 `167`，避免被误判为 martian 丢包，同时目的地址跳过默认路由继续落入表 `167`。
* `ip rule add fwmark <fwmark> pref <rule_priority> table 167`（默认优先级 `1000`，早于 Tailscale 的 `5210..5270`；`rule_priority` 需在 `2..=32765`）
* `ip route add local default dev lo table 167`（表号写死，避开 Clash/ShellCrash 常用的 100，以及内核保留的 253-255）
* nft 给劫持流量盖 `fwmark`；sing-box `route.default_mark` 使用另一套 `routing_mark`；支持可选 `[network].bypass_marks` 在 `tproxy_output` 按 `mark[/mask]` 放行特定本机进程。

### 3.4 RAII 异常安全保证
`NetworkGuard` 实现 `Drop`：进程退出或栈展开时删除 nftables 表并拆除策略路由。正常停机路径先向 sing-box 发送 SIGTERM，再 Drop。

---

## 4. 配置流水线与启动覆盖

用户必须提供一份完整的官方 sing-box JSON。网关不处理 `{My-}` 这类节点过滤；Web Studio 在分发前做 `{regex}` 标签展开。dns / outbounds / endpoints / experimental 原样保留，源里的 `tun-in` 被整段替换掉。

### 4.1 源配置

`[singbox].source` 为必填源地址：本地文件路径或 `http://` / `https://` URL（包括 Studio 的 `/sub/:token`）。URL 使用系统 CA，不配自定义 Header，默认沿用 `reqwest` 拉取通道。上次成功的源配置原子缓存在 `work_dir/source-cache.json`，低频条件请求元数据（`source_url`、`etag`、`last_modified`、`cached_at`、`last_applied_at`）仅在内容更新或校验头变化时原子写入 `work_dir/source-cache.meta.json`；启动时拉不到且没有缓存则拒绝接管网络。纯服务端模式不读源地址。

`config_path` 是运行时输出路径。`canto run`、`canto config generate`、以及未指定 `--config` 的 `canto config check` 都会重新取得源配置并覆盖；`status` 在网关运行中通过 `work_dir/canto.sock` 直接读取运行态与刷新状态（不重复请求上游），在网关离线时展示缓存元数据并保留源地址可用性预检。`run` 在 URL 源上按 `refresh_interval_secs` 刷新（`0` 关闭），支持 HTTP `ETag`/`If-None-Match` 与 `Last-Modified`/`If-Modified-Since` 条件请求；周期失败或 `refresh_interval_secs > 0` 的启动缓存降级启用内置封顶指数退避（`5m → 15m → 1h → 4h`，单步不超过 `refresh_interval_secs`）。拉取或 check 失败、HTTP `304` 以及覆盖结果与当前运行时配置相同，都保持当前 sing-box，不拆 nft。`canto refresh [source] [--force]` 经 `canto.sock` 同步触发即时刷新（URL 与本地文件源均支持，并发触发单飞合并）；`SIGHUP` 仍专职从磁盘刷新 `cn_ip.txt` 且不重启 sing-box。

加载失败直接拒绝启动：
* 未配置 `source`
* 本地文件不存在、不可读或不是 JSON object
* URL 拉不到且没有上次成功的源配置缓存

即使 `source` 与 `config_path` 指向同一路径，也必须先完整读入内存，覆盖后再写回。

### 4.2 启动覆盖规则

覆盖发生在内存中的 JSON 对象上，顺序固定：

1. 整段替换 `inbounds`。
2. 写入 `route.default_mark = network.routing_mark`；没有 `route` 对象时先创建。
3. 强制 `route.auto_detect_interface = false`。
4. 若 `route.rules` 中还没有针对 `dns-in` 的 `hijack-dns` 规则，则插入到规则数组头部；若缺少 `action: "sniff"` 规则则仅打印告警，不篡改分流规则。
5. 当 `[singbox].hosts_enabled` 为 `true`、存在 `dns` 对象且尚未定义 `type: "hosts"` 服务器时，追加 `tag: "canto-hosts"` 的 `hosts` DNS 服务器（默认读取 `["/etc/hosts"]`），并在 `dns.rules` 头部插入 `{ "preferred_by": ["canto-hosts"], "server": "canto-hosts" }`。
6. 若配置了 `[singbox].clash_api_listen`，校验并覆盖 `experimental.clash_api.external_controller`。

默认 inbound tag 固定为 `mixed-in`、`tproxy-in`、`dns-in`。桌面源配置里的 `tun-in` 被整段替换。

**默认 inbound**
* `mixed`：`tag = mixed-in`，`listen = ::`，`listen_port = mixed_port`
* `tproxy`：`tag = tproxy-in`，`listen = ::`，`listen_port = tproxy_port`
* `direct`：`tag = dns-in`，`listen = ::`，`listen_port = dns_port`

补齐的 DNS 劫持规则：

```json
{
  "inbound": ["dns-in"],
  "action": "hijack-dns"
}
```

判定“已存在”的条件：某条 `route.rules` 同时满足 `action == "hijack-dns"`，且 `inbound` 包含 `"dns-in"`。

`canto config generate`：加载 `source` → 覆盖 → 写出 `config_path`。

### 4.3 语法预检
在接管网络之前调用 `sing-box check -c <config_path>`。失败则拒绝启动，不修改防火墙。

---

## 5. 进程监督与生命周期管理

### 5.1 异步管道分流
canto 用 `tokio::process::Command` 启动 sing-box：
* stdout → `tracing::info!(target: "sing_box", ...)`
* stderr → `tracing::warn!(target: "sing_box", ...)`

### 5.2 信号处理与优雅停机
主循环等待子进程退出、SIGINT、SIGTERM、SIGHUP、URL 源与 `cn_ip.txt` 的动态刷新 deadline，以及通过 `work_dir/canto.sock` 触发的 **sing-box 二进制**更新/回滚指令（见 [ADR 0029](adr/0029-sing-box-binary-download-verification-and-safe-update.md)）。在线**二进制更新**采用两阶段执行：Phase 1 异步完成 Release 查询、流式下载（上限 `128 MiB`）、强制 SHA256 校验、白名单 Tar 解压（上限 `256 MiB`）与 `<staging> version`/`check` 预检；Phase 2 在主监督循环串行完成备份、原子替换、重启 `sing-box`（不拆 nftables）与 `10s` 健康观察窗口，窗口内异常退出或启动失败自动还原 `<binary>.prev` 并恢复 last-good。收到 SIGINT/SIGTERM 后（包括刷新拉取或预检期间）取消在途任务并先向 sing-box 发送 SIGTERM，超时再 SIGKILL，随后 `NetworkGuard` Drop。URL 源刷新先原子更新 nft（如有 FakeIP / `clash_api` 变化）再落盘并重启 sing-box；`cn_ip.txt` 刷新（周期或 `canto refresh cn-ip [--force]`）支持有序多源回退、CIDR 规范化合并、HTTP 条件请求与无变化零写盘，先原子更新 nft 再原子写盘，`SIGHUP` 从磁盘重新读取 `cn_ip.txt` 并原子更新 nft 且零写盘，均不重启 sing-box；任一失败均保留旧文件与现有运行状态。OpenWrt 上的 `procd` 交付见 `deploy/openwrt/` 与 [openwrt-gateway.md](openwrt-gateway.md)。

---

## 6. 配置规范（canto.toml）

```toml
[canto]
work_dir = "./run"

[singbox]
binary = "sing-box"
source = ".data/config-with-tailscale.json"
config_path = "./run/config.json"
refresh_interval_secs = 86400
hosts_enabled = true
hosts_paths = ["/etc/hosts"]
# clash_api_listen = "0.0.0.0:9090"

[singbox.update]
version = "1.14"          # "1.14" | "latest" | 精确版本（硬性要求 >= 1.14.0）
auto_download = false     # true 时仅启动缺失引导下载，不静默升级已有二进制
keep_backup = false       # false 时健康窗口通过后清理 <binary>.prev
# target = "linux-amd64-musl"  # 留空自动探测（Linux 优先 -musl 全静态变体）
# download_mirrors = []        # 有序镜像前缀，全败后兜底一次官方直连
# api_base_url = "https://api.github.com"

[network]
enabled = true
lan = true
local = true
docker = false
tcp = true
udp = false
ports = "common"
bypass_cn = true
mixed_port = 7890
tproxy_port = 7893
dns_port = 1053
lan_cidrs = []           # 空则自动探测 LAN 接口
lan_ipv6_cidrs = []      # 空则 fe80::/10 + fc00::/7 + 自动探测公网 IPv6 前缀
docker_cidrs = []        # 空则按 iifname "docker0" 匹配
bypass_marks = []        # 如 ["0x80000/0xff0000"]
dns_bypass_gids = []     # Linux 自动识别 dnsmasq 组，可额外补充 GID
# cn_ip_urls = []         # 空则内置三源有序回退（仅允许 http:// / https://）
cn_ip_refresh_interval_secs = 604800
rule_priority = 1000
# bypass_cn 时使用 work_dir/cn_ip.txt；缺失则下载

[web]
enabled = false
listen = "0.0.0.0:5800"
admin_token = ""
# public_url = "http://127.0.0.1:5800"
# 网关可将 [singbox].source 指到 {public_url}/sub/:token
```

---

## 7. 部署与交叉编译规范

### 7.1 静态编译构建
* **x86_64**：`cargo build --release --target x86_64-unknown-linux-musl`
* **aarch64**：`cross build --release --target aarch64-unknown-linux-musl`
* **armv7**：`cross build --release --target armv7-unknown-linux-musleabihf`
* **mipsle**：`cross build --release --target mipsel-unknown-linux-musl`

### 7.2 Systemd 服务单元示范

```ini
[Unit]
Description=canto sing-box transparent proxy orchestrator
After=network.target network-online.target
Wants=network-online.target

[Service]
Type=simple
ExecStart=/usr/local/bin/canto run
ExecStop=/usr/local/bin/canto clean-network
Restart=on-failure
RestartSec=5s
LimitNOFILE=65535
AmbientCapabilities=CAP_NET_ADMIN CAP_NET_BIND_SERVICE

[Install]
WantedBy=multi-user.target
```

macOS 开发机只生成并校验规则，不执行 `nft` / `ip`。

### 7.3 Web Studio 部署

纯服务端（`[network].enabled = false` 且 `[web].enabled = true`）不需要 `CAP_NET_ADMIN`，`ExecStop` 也不走 `clean-network`：

```ini
[Unit]
Description=canto Web Studio
After=network.target

[Service]
Type=simple
ExecStart=/usr/local/bin/canto run
Restart=on-failure
RestartSec=5s

[Install]
WantedBy=multi-user.target
```

Svelte 前端在编译期嵌入二进制。发布前执行 `cd web && npm run build`，或依赖 `build.rs` 在缺少 `web/dist` 时尝试构建。

混合模式（网关 + Studio 同进程）把 `[singbox].source` 指到本机或另一台 Studio 的 `/sub/:token` 即可。

---

## 8. 未来演进路线（Roadmap）

已完成：本地或 HTTP(S) 源配置、inbound 覆盖、#8 范围/端口/仅 TCP、URL 刷新保活（覆盖未变则不重启）、SIGINT/SIGTERM 清残留、统一 `tproxy` nft（放弃 `redirect` 入站）、`cn_ip.txt` 大陆绕过与周期/手动（`SIGHUP`）原子更新、FakeIP 跨端口捕获、IPv6 LAN DNS 防泄漏与 `dnsmasq` GID 放行、网关 `canto-hosts` 与可选 `clash_api` 覆盖及 WAN 防护、单事务 `nft -f -` 原子刷新、Tailscale `rule_priority`（含 `src_valid_mark=1` 兼容）、`fw4` `syn_flood` 与 `br_netfilter` 冲突探测、OpenWrt `procd` 与静态 `90-canto.nft` 交付资产、Web Studio 生产端与网关消费 `/sub/:token`。`scripts/netns-check.sh` 在 CI 里按 sing-box 1.14 覆盖劫持、bypass、FakeIP、IPv4/IPv6 DNS、`canto-hosts`、本机 output、`clash_api` 防护、`SIGHUP`、回滚、URL 源、缓存和刷新。

下面只列还没做的。愿景仍在 GitHub #3；下一刀开工前单独开 issue，不要在 #3 里续写。

家里那台正在用的 OpenWrt 生产切换仍需先通过本地单测与 `netns` 验证，再按 [openwrt-gateway.md](openwrt-gateway.md) 手工停 ShellCrash 并切换。

### 8.1 上路由器前（阻塞生产）

[#8](https://github.com/thunderfury-org/canto/issues/8) 的意图开关仍在。统一捕获为 tproxy nft（ADR 0011 / 0026），`redirect` 入站已正式放弃。

* **劫持范围与端口**（[#8](https://github.com/thunderfury-org/canto/issues/8)，已完成）：局域网、本机、docker（含可选 `docker_cidrs`）可独立开关；端口可选常用（对齐 ShellCrash）/ 全部 / 自定义；支持仅 TCP 或 TCP+UDP。
* **网关捕获**（ADR 0011 / 0026，已完成）：统一 canto nft + tproxy；TUN 与 `redirect` 均不保留。
* **大陆 IP 绕过**（ADR 0011 / 0026，已完成）：nft `ip daddr @cnip return`，CIDR 来自 `work_dir/cn_ip.txt`（缺失则下载，支持周期原子刷新与 `canto config update-cn-ip`）。
* **nft_tproxy**：现在只尝试 modprobe，内建失败不阻断，真正缺能力时仍在 `nft -f` 时报错。
* **集成测试**：网关回归目前是 `scripts/netns-check.sh`。再加第二、第三类网关场景时，把断言迁到 `tests/netns_gateway.rs`，脚本只留搭拓扑。

### 8.2 网关语义（不挡当前路由器）

* **IPv6 劫持**：现网不代理 IPv6 流量；canto tproxy 链首 return（DNS 已覆盖 IPv6 防泄漏）。要做另开 issue。
* **设备过滤**：MAC/IP 黑白名单。另开 issue。
* **WAN 防护**：`input_protect` 已挡 mixed/tproxy/dns 与检测到的 `clash_api` 端口；`fw4` `synflood_protect` 由静态 `90-canto.nft` 协同。

### 8.3 配置与节点

* **HTTP(S) 拉源配置**：已支持，含 Studio `/sub/:token`。自定义 Header 与自签证书仍不做。网关不把节点订阅 URI 转成源配置。
* **订阅/provider**：网关不处理 `{My-}`。Web Studio 在 Profile 编译时做 `{regex}` 标签展开。Clash YAML 节点源见 [#24](https://github.com/thunderfury-org/canto/issues/24)。
* **覆盖 `experimental.clash_api`**：已支持 `[singbox].clash_api_listen` 覆盖监听地址并自动保护端口；未配置时保留源配置原样。
* **tun 模式**：已删除。legacy `mode` / `bypass_cn_ips` 仍忽略。

### 8.4 运行与交付

* **测试 Linux 网关**（[#12](https://github.com/thunderfury-org/canto/issues/12)）：见 [linux-test-gateway.md](linux-test-gateway.md)。
* **OpenWrt 真机交付**（[#7](https://github.com/thunderfury-org/canto/issues/7)）：已提供 `deploy/openwrt/`（`procd`、`90-canto.nft`、`canto.toml.example`）与 [openwrt-gateway.md](openwrt-gateway.md)；先停 ShellCrash 再接管，canto 仍不自动卸载 ShellCrash。
* **安装与自启**：已提供 systemd 示例与 OpenWrt `procd` 脚本；暂无自动安装脚本、OpenRC 或交叉编译发布流水线。
* **sing-box 二进制与面板**：已按 [ADR 0029](adr/0029-sing-box-binary-download-verification-and-safe-update.md) 支持 **sing-box 二进制**下载、强制 SHA256 校验、离线安装、两阶段在线安全**二进制更新**与 `10s` 健康窗口自动回滚（`canto singbox {check, install, update, rollback}`）；不自动下载或安装第三方 Dashboard 面板，也不做后台定时自动升级。
* **TUI / 交互菜单**：不替代 `crash` 选单。可视化编辑走 Web Studio，不做 SSH 舰队。
* **daemon**：当前不实现；用 systemd 或 procd 托管 `canto run`。

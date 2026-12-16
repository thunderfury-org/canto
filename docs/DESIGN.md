# canto 系统架构与设计文档

本文档描述 canto **当前落地**的系统设计。默认捕获是 canto 持有的 tproxy nft（LAN prerouting + 本机 output），见 [ADR 0011](adr/0011-tproxy-only-cn-ip-file.md)。第 8 节是尚未做的，以及上家里 OpenWrt 的门槛。

透明入站选型见 [INBOUND.md](INBOUND.md)。redirect inbound 尚未落地；仅 TCP 时 nft 只劫持 TCP，入站仍是 `tproxy-in`。

---

## 1. 背景与设计目标

### 1.1 现状痛点
在 Linux 路由器与嵌入式网关设备上，传统透明代理解决方案（如基于大量 Shell 脚本构建的工具）通常面临以下挑战：
* **执行环境碎片化**：不同固件与发行版中的 Shell 环境以及工具链行为不一致，边缘工况下容易出现脚本异常。
* **网络状态残留与断网风险**：脚本异常崩溃或被非正常终止时，残留的防火墙规则与策略路由往往未被清理。
* **缺乏强类型配置校验**：纯文本替换或拼接 JSON 极易生成非法配置，缺少前置语法检查。
* **进程管理与状态观测困难**：通过 PID 文件或轮询 `pidof` 进行进程监督的方式脆弱。

### 1.2 canto 设计目标
canto 采用 Rust 开发，定位为专注于 **sing-box（1.13+）** 的无依赖单二进制透明网关编排工具：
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
│   ├── source.rs        # 源地址（文件 / URL）、缓存、刷新
│   └── overlay.rs       # inbound / default_mark / hijack-dns 覆盖
├── src/network/         # 透明代理网络编排
│   ├── mod.rs
│   ├── cnip.rs          # cn_ip.txt 解析与下载
│   ├── lan.rs           # LAN CIDR 探测
│   ├── nftables.rs      # nftables ruleset 模板生成与执行
│   ├── route.rs         # Linux 策略路由 (ip rule / ip route)
│   └── guard.rs         # RAII NetworkGuard 异常安全清理器
├── src/supervisor/      # 子进程监督
│   ├── mod.rs
│   └── process.rs       # sing-box 启动、存活监督、日志分流与信号处理
├── src/web/             # 可选 Web Studio（Axum + 嵌入式 Svelte）
│   ├── server.rs        # HTTP 服务绑定与优雅退出
│   ├── studio/          # 模板 / 节点源 / Profile / 标签展开
│   └── static_files.rs  # rust-embed 前端资源
└── src/error.rs         # 基于 thiserror 的统一强类型错误枚举
```

### 2.1 职责边界与协作流程
1. **启动阶段**：CLI 读取 `canto.toml` 并叠加 `CANTO_*` 环境变量覆盖。`[network].enabled` 默认为 `false`，`--no-network` / `network.enabled = false` 跳过网络接管；作为网关使用时需显式设置 `network.enabled = true`，启用时一律 tproxy：策略路由 + `table inet canto`。
2. **配置准备**：读取必填的 `[singbox].source`（本地文件或 HTTP(S) URL）。`run`、`config generate`、无 `--config` 的 `config check`、以及 `status` 走同一条拉取路径。覆盖 inbound 和 `auto_detect_interface`，写出 `config_path`，再调用 `sing-box check`。`bypass_cn` 时再读或下载 `cn_ip.txt`。
3. **网络接管**：check 通过后装策略路由和 `table inet canto`。
4. **进程托管**：`ProcessSupervisor` 异步拉起 sing-box，消费 stdout/stderr。源地址是 URL 且 `refresh_interval_secs > 0` 时，按间隔刷新：失败则保持当前进程与 nft；成功则覆盖、check、重启 sing-box，**不拆** nft。
5. **退出与恢复**：SIGINT/SIGTERM 或子进程退出时，先停止 sing-box，再由 `NetworkGuard` Drop 删除 `inet canto` 表和策略路由。刷新重启不会走到这一步。
6. **Web Studio（可选）**：`[web].enabled = true` 时与监督器并发。`[network].enabled = false` 且 Web 开启则为纯服务端：不拉源配置、不启动 sing-box、不装 nft。

### 2.2 Web Studio 生产端

见 [ADR 0012](adr/0012-web-studio-producer-coexistence.md)、[ADR 0015](adr/0015-modular-template-directory-and-canto-prefix.md) 与 [ADR 0016](adr/0016-web-studio-ui-patterns-and-visual-hierarchy.md)。状态落在 `work_dir/studio/`（`templates/<id>/` 模块化目录、`sources.json`、`profiles.json`）。管理 API `/api/*` 需要 `admin_token`；公开 `GET /sub/:token` 返回编译后的完整 sing-box JSON，可作为网关 `[singbox].source`。

网关消费该 URL 时走既有覆盖与刷新：失败保留 last-good 与当前 nft；覆盖后的 JSON 与当前 `config_path` 相同则不重启 sing-box。

---

## 3. 透明代理与网络编排设计

默认捕获是 canto 持有的 `table inet canto`：LAN prerouting tproxy，本机 output 打标后再 tproxy。仅 TCP 时 nft 只匹配 TCP；打开 UDP 时加上 UDP。`bypass_cn` 在 nft 里 `ip daddr @cnip return`，CIDR 来自 `work_dir/cn_ip.txt`。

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
* prerouting NAT：仅 `lan_ipv4` 来源的 53 端口 redirect 到 `dns_port`
* output NAT：本机 53 端口 redirect 到 `dns_port`
* 已打标流量放行，避免劫持 sing-box 自己的上游 DNS

`input_protect` 拒绝非 `lan_ipv4` 来源访问 mixed/tproxy/dns 端口。禁止在 tproxy 链写无条件 `iif "lo" return`，否则本机回流无法 tproxy。

`lan_ipv4` 来自 `[network].lan_cidrs`。留空时 Linux 探测 `ip -4 route show scope link`（跳过 wan/docker/tun 等接口）；探测失败或非 Linux 回退 RFC1918。跳过 docker 是故意的：当前不把 `docker0` 一类接口当局域网来源。#8 要求 docker 可单独打开。

### 3.2 nftables 专属表设计
* 所有规则集中在 `table inet canto`。
* 生效时 `nft -f -` 一次提交；清理时 `nft delete table inet canto`。
* 保留地址放在 `set reserved_ipv4`，用于**目的地址**绕过。
* 局域网来源放在 `set lan_ipv4`。
* `bypass_cn` 时大陆 IPv4 放在 `set cnip`，在 tproxy/打标之前 `return`。
* 启动时若 `ip_forward=0` 则写成 `1`；尝试 `modprobe nft_tproxy`，内建内核允许失败。

### 3.3 策略路由与防回环
* `ip rule add fwmark <fwmark> table 167`
* `ip route add local default dev lo table 167`（表号写死，避开 Clash/ShellCrash 常用的 100，以及内核保留的 253-255）
* nft 给劫持流量盖 `fwmark`；sing-box `route.default_mark` 使用另一套 `routing_mark`。`ip rule` 只认 `fwmark`，代理出站走 main 表从 WAN 出去。

### 3.4 RAII 异常安全保证
`NetworkGuard` 实现 `Drop`：进程退出或栈展开时删除 nftables 表并拆除策略路由。正常停机路径先向 sing-box 发送 SIGTERM，再 Drop。

---

## 4. 配置流水线与启动覆盖

用户必须提供一份完整的官方 sing-box JSON。网关不处理 `{My-}` 这类节点过滤；Web Studio 在分发前做 `{regex}` 标签展开。dns / outbounds / endpoints / experimental 原样保留，源里的 `tun-in` 被整段替换掉。

### 4.1 源配置

`[singbox].source` 为必填源地址：本地文件路径或 `http://` / `https://` URL（包括 Studio 的 `/sub/:token`）。URL 使用系统 CA，不配自定义 Header。上次成功的源配置缓存在 `work_dir/source-cache.json`；启动时拉不到且没有缓存则拒绝接管网络。纯服务端模式不读源地址。

`config_path` 是运行时输出路径。`canto run`、`canto config generate`、以及未指定 `--config` 的 `canto config check` 都会重新取得源配置并覆盖；`status` 用同一路径探测源配置是否可用。`run` 在 URL 源上还会按 `refresh_interval_secs` 刷新（`0` 关闭）：拉取或 check 失败、以及覆盖结果与当前运行时配置相同，都保持当前 sing-box，不拆 nft。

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
4. 若 `route.rules` 中还没有针对 `dns-in` 的 `hijack-dns` 规则，则插入到规则数组头部。

默认 inbound tag 固定为 `mixed-in`、`tproxy-in`、`dns-in`。桌面源配置里的 `tun-in` 被整段替换。

**默认 inbound**
* `mixed`：`tag = mixed-in`，`listen = 0.0.0.0`，`listen_port = mixed_port`
* `tproxy`：`tag = tproxy-in`，`listen = ::`，`listen_port = tproxy_port`
* `direct`：`tag = dns-in`，`listen_port = dns_port`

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
主循环等待子进程退出、SIGINT、SIGTERM，以及 URL 源的刷新定时器。收到信号后先向 sing-box 发送 SIGTERM，超时再 SIGKILL，随后 `NetworkGuard` Drop。刷新成功只重启 sing-box，不 Drop 网络规则。当前不实现 daemon，用 systemd 托管 `canto run`；OpenWrt 上的 procd 见 §8.4。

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

已完成：本地或 HTTP(S) 源配置、inbound 覆盖、#8 范围/端口/仅 TCP、URL 刷新保活（覆盖未变则不重启）、SIGINT/SIGTERM 清残留、默认 tproxy nft、`cn_ip.txt` 大陆绕过、Web Studio 生产端与网关消费 `/sub/:token`。`scripts/netns-check.sh` 在 CI 里覆盖劫持、bypass、本机 output、回滚、URL 源、缓存和刷新。

下面只列还没做的。愿景仍在 GitHub #3；下一刀开工前单独开 issue，不要在 #3 里续写。

家里那台正在用的 OpenWrt 仍不是下一台验收机（ADR 0003）：只有一台生产路由器，出问题会断网。下一刀是测试 Linux（[#12](https://github.com/thunderfury-org/canto/issues/12)），[#7](https://github.com/thunderfury-org/canto/issues/7) 再往后。[#13](https://github.com/thunderfury-org/canto/issues/13) 的 tproxy 切片已落地；redirect inbound 仍未做。

### 8.1 上路由器前（阻塞生产）

[#8](https://github.com/thunderfury-org/canto/issues/8) 的意图开关仍在。默认捕获已是 tproxy nft（ADR 0011）。家里的 OpenWrt 见 [#7](https://github.com/thunderfury-org/canto/issues/7)，不拿它当第一台。

* **劫持范围与端口**（[#8](https://github.com/thunderfury-org/canto/issues/8)，已完成）：局域网、本机、docker 可独立开关；端口可选常用 / 全部 / 自定义；可只劫持 TCP。
* **网关捕获撤回**（[#13](https://github.com/thunderfury-org/canto/issues/13) tproxy 切片，ADR 0011）：默认 canto nft + tproxy；TUN 已删除。redirect inbound 仍未做。
* **大陆 IP 绕过**（ADR 0011）：nft `ip daddr @cnip return`，CIDR 来自 `work_dir/cn_ip.txt`（缺失则下载 ShellCrash 的 `china_ip_list.txt`）。不解析源配置 `cnip`。
* **nft_tproxy**：现在只尝试 modprobe，内建失败不阻断，真正缺能力时仍在 `nft -f` 时报错。
* **集成测试**：网关回归目前是 `scripts/netns-check.sh`。再加第二、第三类网关场景时，把断言迁到 `tests/netns_gateway.rs`，脚本只留搭拓扑。

### 8.2 网关语义（不挡当前路由器）

* **IPv6 劫持**：现网不代理 IPv6；canto 链首 return。要做另开 issue。
* **UDP 劫持**：现网不劫持 UDP。#8 要求能关掉；默认打开全部 UDP 不是生产目标。
* **设备过滤**：MAC/IP 黑白名单。另开 issue。
* **WAN 防护**：`input_protect` 已挡 mixed/tproxy/dns；仍缺 Clash API、自定义放行端口、fw4 协同。

### 8.3 配置与节点

* **HTTP(S) 拉源配置**：已支持，含 Studio `/sub/:token`。自定义 Header 与自签证书仍不做。网关不把节点订阅 URI 转成源配置。
* **订阅/provider**：网关不处理 `{My-}`。Web Studio 在 Profile 编译时做 `{regex}` 标签展开。Clash YAML 节点源见 [#24](https://github.com/thunderfury-org/canto/issues/24)。
* **覆盖 `experimental.clash_api`**：源配置里有就保留；以后做改写时再加监听地址配置。当前不查延迟/流量。
* **tun 模式**：已删除。legacy `mode` / `bypass_cn_ips` 仍忽略。

### 8.4 运行与交付

* **测试 Linux 网关**（[#12](https://github.com/thunderfury-org/canto/issues/12)）：现网 OpenWrt 继续跑 ShellCrash；测试机挂在 LAN 后面，只切指定设备。必须能证明 LAN prerouting **和** 本机 output。见 [linux-test-gateway.md](linux-test-gateway.md)。
* **OpenWrt 真机交付**（[#7](https://github.com/thunderfury-org/canto/issues/7)）：排在 #12 之后。netns/CI 和测试 Linux 都不能代替家里那台路由器。要 musl 包、procd/自启、fw4 协同；先停 ShellCrash 再接管。canto 仍不自动卸载 ShellCrash。
* **安装与自启**：现在只有文档里的 systemd 示例。没有安装脚本、procd/OpenRC、交叉编译发布。
* **内核与面板**：不下载 sing-box，不安装 Dashboard。
* **TUI / 交互菜单**：不替代 `crash` 选单。可视化编辑走 Web Studio，不做 SSH 舰队。
* **daemon**：当前不实现；用 systemd 或 procd 托管 `canto run`。

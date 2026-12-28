---
status: accepted
---

# 网关控制台、引导配置与网关配置分离及页面初始化契约

扩展并修订 [ADR 0012](0012-web-studio-producer-coexistence.md)、[ADR 0023](0023-web-studio-docker-image.md)、[ADR 0026](0026-unified-tproxy-and-openwrt-gateway-boundary.md)–[0029](0029-sing-box-binary-download-verification-and-safe-update.md) 与 [docs/DESIGN.md](../DESIGN.md) 第 8.4 节：为**网关**消费端确立内置 **网关控制台**（Gateway Console）、**引导配置**与**网关配置**彻底分离、私网首次设密、四态生命周期与五步页面初始化向导、内存实时日志及网络安全边界（Epic [#90](https://github.com/thunderfury-org/canto/issues/90)：[#94](https://github.com/thunderfury-org/canto/issues/94)–[#97](https://github.com/thunderfury-org/canto/issues/97)）。

## 背景

`#87`–`#89` 已经交付了 `work_dir/canto.sock`、`GatewayControlHandle`、**源配置**与**大陆 IP 列表**条件**刷新**以及 **sing-box 二进制**安全**二进制更新**底座，但**网关**运维仍完全依赖 SSH 与手工编辑 `canto.toml`：

1. 此前 `[web]` 仅作为 **Web Studio** 配置生产端存在，且只要 `[web].enabled = true` 就会无条件加载 `work_dir/studio/` 并挂载 `/api/templates`、`/api/sources`、`/api/profiles`、`/sub/{token}`，无法在纯**网关**设备上轻装独立启用运维界面。
2. 新设备装机必须手工编写 `canto.toml` 并预先配置 **sing-box 二进制**与**源地址**；一旦配置出错或启动失败，`canto run` 会直接崩溃退出，导致页面无法访问排查。
3. 在线编辑若直接改写 `canto.toml`，会与手写注释、只读 `/etc`、环境变量覆盖以及启动引导职责产生耦合；同时需要厘清**网关控制台**与外部第三方 `clash_api` Dashboard 面板的边界，避免重复建设。

## 决定

1. **同端口共用 `[web]` 服务与嵌入式前端 + 独立能力面开关**：
   - 继续复用单个 `[web]` Axum 服务与同一套嵌入式 Svelte 5 前端构建产物（避免维护第二套端口与前端构建），在 `[web]` 下新增独立布尔开关：`studio`（默认 `true`，兼容既有 VPS / 混合部署）、`gateway`（默认 `false`）与 `wan_access`（默认 `false`）。
   - 当 `web.enabled = true` 且 `studio = false && gateway = false` 时校验报错；当 `studio = false` 时不初始化 `work_dir/studio/` 且不挂载 **Web Studio** 管理路由与 `/sub/{token}`；当 `gateway = false` 时全部 `/api/gateway/*` 路由返回 `404`。
   - 预认证 `GET /api/auth/capabilities` 与已认证 `GET /api/status` 返回 `studioEnabled`、`gatewayEnabled`、`setupRequired`、`passwordEnvLocked`、`wanAccess`（`camelCase`），前端据此呈现三态自适应导航：纯 **Web Studio** 保持现状；纯**网关**顶栏为 `概览` | `网关配置` | `日志` 且不请求 Studio API；混合模式顶栏为 `网关`（内含 `概览` / `配置` / `日志` 二级条）| `仪表盘` | `节点源` | `配置模板` | `订阅`。

2. **引导配置与网关配置彻底分离（不兼容旧 `canto.toml` 网关节）**：
   - **`canto.toml`（引导配置）**：仅保留 `[canto]`（`work_dir`）与 `[web]` 引导层字段，彻底移除 `[singbox]` 与 `[network]` 节以及 `CANTO_SINGBOX_*` / `CANTO_NETWORK_ENABLED` 环境变量（保留引导层 `CANTO_WORK_DIR`、`CANTO_WEB_*`、`CANTO_ADMIN_TOKEN` 并新增 `CANTO_WEB_STUDIO`、`CANTO_WEB_GATEWAY`、`CANTO_WEB_WAN_ACCESS`）；反序列化遇残留 `[singbox]` 或 `[network]` 直接报错并提示迁移。
   - **`work_dir/gateway.json`（网关配置）**：独立托管全部**网关**运行参数（`enabled` 启停总开关、`singbox`、`network`、可选 `clash_api_ui_url`）。所有需要网关参数的 CLI 命令（`run`、`status`、`clean-network`、`config *`、`singbox *`）与 `scripts/netns-check.sh` 统一以 `work_dir/gateway.json` 为唯一权威来源；纯 **Web Studio** 模式不加载也不依赖 `gateway.json`；`canto run` 新增 `--gateway-web` 快捷启动参数以支持零配置文件开箱进入初始化向导。

3. **凭据持久化（`work_dir/auth.json`）与私网限定首次设密**：
   - 页面设置的管理员**密码**持久化于 `work_dir/auth.json`（权限 `0600`），仅存储加盐 SHA-256 哈希与随机 `session_secret`（零明文落盘，复用已有 `sha2` 与 `getrandom`）；改密同时轮换 `session_secret` 使旧 Cookie 立即失效。
   - **密码**解析优先级固定为：`CANTO_ADMIN_TOKEN`（最高，UI 标只读锁定）> `work_dir/auth.json` > `canto.toml` 的 `[web].admin_token`。
   - 仅当 `web.gateway = true` 且三级来源均未配置**密码**时，允许来自 loopback、RFC1918 IPv4 或 ULA/链路本地 IPv6 的客户端通过 `POST /api/auth/setup` 完成首次设密（长度 `>= 8`）；公网来源返回 `403`，纯 **Web Studio** 模式仍维持空**密码**拒绝登录。

4. **网关四态生命周期、启停持久化与五步页面初始化向导**：
   - 引入 `GatewayLifecycleState`（`uninitialized` / `stopped` / `running` / `error`）：启用**网关控制台**时，缺少 `gateway.json`、缺少 **sing-box 二进制**、**源地址**不可用或启动失败均**不退出进程**，而是拆清残留网络规则并保持 `canto.sock` 与 Web 服务在线供排查恢复。
   - 页面「启停网关」总开关持久化至 `work_dir/gateway.json` 的 `enabled`：停止时拆除 `sing-box` 与 `NetworkGuard` 并在重启后保持停止；启动时经预检、网络接管、拉起 `sing-box` 与短时健康窗口通过后才写入 `enabled = true`。
   - 未初始化态自动展示五步初始化向导：**环境预检**（仅探测与提示 `fw4 syn_flood` / `br_netfilter`，严守 [ADR 0026](0026-unified-tproxy-and-openwrt-gateway-boundary.md) 不越权篡改宿主机规则）→ **准备 sing-box 二进制**（待机/未初始化态复用强制 SHA256 下载校验直接安装，不尝试重启不存在的子进程）→ **配置源地址与预检**（混合模式支持一键选用本机**订阅**）→ **配置劫持意图与网络参数**（含只读 nft 规则预览）→ **一键启动网关**。

5. **在线配置编辑分层、最小化热生效与自动回滚**：
   - 在线**网关配置**编辑严格遵循 [ADR 0016](0016-web-studio-ui-patterns-and-visual-hierarchy.md) 与 [ADR 0020](0020-confirm-modal-and-drawer-discard-guard.md) 草稿与显式保存契约，按常用区（默认展开）、高级区（默认折叠）、安全与引导信息区（在线改密 + 只读**引导配置**）分层组织，危险或影响现网操作统一经 **确认弹窗 (Confirm Modal)** 确认。
   - 提交变更时先做全量校验（涉及**源配置**、**覆盖**或端口变更先在 staging 路径拉取**覆盖**并执行 `sing-box check`，失败零写盘不动现网），再按最小影响面生效：仅改调度/更新参数只更新内存调度器；改**劫持意图**/网络参数原子更新策略路由与 `table inet canto` 并在失败时回滚；改**源配置**/**覆盖**/端口原子切换配置并重启 `sing-box`，在短时健康窗口内异常退出则回滚至变更前 last-good 配置与旧规则。

6. **观测、结构化诊断、手动重启与零写盘内存日志 SSE**：
   - 将既有 `canto status` 诊断下沉为 CLI 与 HTTP 共享的结构化快照（`GatewayDiagnosticsSnapshot`），并与 `#87`–`#89` 的非空 `source`、`cn_ip`、`sing_box` 观测快照一并暴露于 `GET /api/gateway/status`。
   - 控制面新增 `RestartSingBox`（仅重启 `sing-box` 子进程、不拆 nftables，与**刷新**及**二进制更新**互斥并返回 `409 Conflict`）。
   - 进程内维护固定容量环形日志缓冲（默认 `500` 条，纯内存零写盘，保护 OpenWrt 闪存），收录 `sing_box` 子进程输出与 `canto` 网关关键事件，经 `GET /api/gateway/logs` 与 SSE `GET /api/gateway/logs/stream`（重放 + 实时推送 + 心跳）提供给前端，客户端断开或组件卸载时干净释放。

7. **与外部 `clash_api` 面板的职责边界**：
   - 修订 [docs/DESIGN.md](../DESIGN.md) 第 8.4 节语义：canto 提供面向自身控制面的**网关控制台**，但**不**内置、下载或反向代理第三方 Dashboard 面板，也**不**实现代理节点测速、策略组切换或实时连接明细；仅只读展示探测到的 `clash_api` 端口保护状态及可选配置的 `clash_api_ui_url` 外链入口。

8. **网络与浏览器安全边界**：
   - 在网关网络接管生效、Web 服务启用且 `[web].wan_access = false` 时，默认将 `[web].listen` TCP 端口纳入 `table inet canto` 的 `input_protect`（放行 `lo`、LAN IPv4/IPv6 与 Docker，拦截 WAN）；混合部署确需公网暴露时须显式设置 `wan_access = true`。
   - 收紧默认 HTTP CORS，移除全局 `allow_origin(Any)` 跨域写放行；对基于 Cookie 鉴权的写请求实施同源校验（`Origin` / `Sec-Fetch-Site`），保留 `Authorization: Bearer` 编程调用兼容。

## 备选方案

- **由网关控制台直接原子改写 `canto.toml`**：会与手写注释、只读 `/etc` 挂载、引导层环境变量及启动/运行职责纠缠；彻底拆分为静态**引导配置**与托管**网关配置**边界更清晰。
- **保留旧 `canto.toml` `[singbox]`/`[network]` 兼容回退**：引入两份配置源优先级歧义与脑裂风险；用户明确要求彻底分离、不做旧格式兼容。
- **拆分独立 `[gateway_web]` 端口与第二份前端构建产物**：实测嵌入式前端构建产物仅约 `768 KiB`（gzip 后约 `209 KiB`），拆双端口与双 SPA 会显著增加部署复杂度与混合模式体验割裂。
- **一期不做在线编辑，仅做观测与运维触发**：无法满足 OpenWrt/Linux 网关零 SSH 初始化与以页面为主要配置手段的目标。
- **在页面内反向代理 `clash_api` 面板**：需额外处理 `clash_api` secret、WebSocket 代理与高流量连接明细，违背控制面/数据面分离并重复造轮子。
- **允许任意来源无密码初始化，或改用 WebSocket/落盘日志文件**：公网无密码初始化存在接管风险（因此限定私网来源）；有界内存环形缓冲 + SSE 零新增依赖且零闪存磨损，足以覆盖单向日志流需求。

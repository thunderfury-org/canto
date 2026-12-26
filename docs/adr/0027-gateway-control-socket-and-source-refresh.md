---
status: accepted
---

# 网关 UDS 控制通道与源配置刷新契约

扩展 [ADR 0004](0004-refresh-keeps-last-good.md) 与 [ADR 0026](0026-unified-tproxy-and-openwrt-gateway-boundary.md)：为**网关**消费端确立本机控制通道、**源配置**自动/手动**刷新**边界、HTTP 条件请求、失败退避以及闪存友好的状态观测契约。

## 背景

此前 URL **源地址**仅支持固定周期自动**刷新**，缺少按需同步触发入口、状态观测与失败退避；`canto status` 每次离线或在线执行都会直接请求**源地址**；而 OpenWrt 默认将 `work_dir` 置于持久闪存（`/etc/canto/run`），若每次跳过或失败都落盘状态会持续损耗闪存。同时，`SIGHUP` 已承担「从磁盘**刷新** `cn_ip.txt` 且不重启 `sing-box`」的现网契约，后续 `#88`（大陆 IP 绕过列表）、`#89`（`sing-box` 更新）与 `#90`（网关管理页面）也需要复用同一套进程内控制内核。

## 决定

1. **本机 UDS 控制通道与 `SIGHUP` 分工**：
   - 在网关监督模式（常规网关、混合模式、`--no-network` 纯代理模式；纯服务端模式不创建）下，于 `work_dir/canto.sock`（权限 `0600`）提供轻量 NDJSON-over-Unix-Domain-Socket 控制通道，进程内抽象 `GatewayControlHandle` 供 CLI 与后续 `#88`/`#89`/`#90` 共享。
   - 启动前探测既有 socket：若存在存活实例则拒绝启动防止冲突；若为崩溃残留 stale socket 则自动清理并重绑；优雅退出时移除 socket。
   - 保持 `SIGHUP` 专职「从磁盘**刷新** `cn_ip.txt` 且不重启 `sing-box`」，不新增 `SIGUSR1`。

2. **顶层 `canto refresh` 同步触发与单飞合并**：
   - 新增顶层 `canto refresh [source] [--force]`（为 `#88` 预留 `cn-ip` 目标），与离线静态命令族 `canto config *` 区分。
   - 网关未运行时不降级改写磁盘，直接返回非零退出码并提示启动 `canto run` 或使用 `canto config generate`。
   - `applied`（已应用并重启 `sing-box`）、`not_modified`（`304`）、`unchanged`（**覆盖**后 JSON 无变化）均返回退出码 `0` 并明确区分输出；失败时保留当前运行态并返回非零退出码。
   - 并发触发（含与自动**刷新**重叠）采用单飞合并等待；`--force` 跳过条件请求头，但仍按**覆盖**后 JSON 是否有变化决定是否重启 `sing-box`。

3. **本地文件源地址、条件请求与生效边界**：
   - 本地文件**源地址**仅支持 `canto refresh` 手动触发**刷新**（复用同一套**覆盖**、校验、按需更新 nft 与原子替换重启管线），不做 `inotify` 或轮询监听。
   - URL **源地址**启用 HTTP `ETag`/`If-None-Match` 与 `Last-Modified`/`If-Modified-Since` 条件请求（对接 Web Studio `/sub/{token}` 的 `304`）：运行期 `304` 直接跳过解析校验与重启；启动期 `304` 复用 `source-cache.json` 但仍按当前 `canto.toml` 重新**覆盖**与校验。
   - JSON 比对维持精确 `serde_json::Value` 语义（对象键序无关、数组顺序敏感），不做猜测性数组重排。
   - 本期维持 `reqwest::Client::default()` 默认拉取通道，不新增通道配置；维持 [ADR 0004](0004-refresh-keeps-last-good.md) 校验通过后重启 `sing-box` 子进程的托管方式。

4. **内置封顶退避重试**：
   - 周期自动**刷新**失败与 `refresh_interval_secs > 0` 时的启动缓存降级，统一启用内置退避阶梯 `5m → 15m → 1h → 4h`（单步封顶不超过 `refresh_interval_secs`），不新增调参配置。
   - `refresh_interval_secs == 0` 时启动缓存降级也不启用后台追拉；手动**刷新**失败仅更新观测状态而不把后台周期切入退避；任一次自动或手动**刷新**成功即清零退避计数并重置下一轮正常周期。

5. **内存运行态 + 低频闪存元数据分层与 `canto status`**：
   - 完整运行态（PID、启动来源、最近尝试/成功/应用时间、结果与原因、连续失败次数、调度模式、下次计划时间）驻留内存，经 UDS 实时查询。
   - `work_dir/source-cache.meta.json`（仅 URL 源）仅在缓存内容更新或 `ETag`/`Last-Modified` 变化时原子写入；`304`、无变化与失败重试期间零闪存写入。
   - `canto status`（不新增 `--json`）：网关运行中直接经 UDS 读取运行态且不再重复请求上游**源地址**；网关未运行时标明未运行、展示缓存元数据（如有）并保留既有**源地址**可用性预检。

6. **与 `#90` 的交付边界**：
   - `#87` 止步于**运行时配置引擎**、进程内控制句柄、UDS 与 CLI；网关 Web 管理页面及 `/api/gateway/*` 端点留待 `#90` 单独设计并直接复用 `GatewayControlHandle`。

## 备选方案

- **仅增加 `SIGUSR1` 触发源配置刷新**：无同步结果与错误回传，且后续 `#88`/`#90` 仍需补控制通道。
- **让 `SIGHUP` 同时刷新 `cn_ip.txt` 与源配置**：破坏现网「`SIGHUP` 不重启 `sing-box`」的稳定契约。
- **每次刷新尝试都将完整状态落盘到 `work_dir`**：持续损耗 OpenWrt 闪存寿命。
- **新增 `SO_MARK` 强直连拉取通道或本地文件监听**：在 `local = true` + FakeIP 场景下仅绕过 TCP 会因 FakeIP 失败（需连带旁路 DNS）；本地监听易因半写盘误重启且引入额外依赖。

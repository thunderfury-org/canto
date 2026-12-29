---
status: accepted
---

# 网关控制台模式自动退避恢复、冷启动延迟与运行态观测契约

扩展 [ADR 0027](0027-gateway-control-socket-and-source-refresh.md) 与 [ADR 0030](0030-gateway-console-and-managed-config.md)：为**网关**消费端确立 **网关控制台** 模式下的无人值守自动退避恢复、可选开机冷启动延迟及内存态恢复观测契约（Issue [#101](https://github.com/thunderfury-org/canto/issues/101)）。

## 背景

[ADR 0030](0030-gateway-console-and-managed-config.md) 引入**网关控制台**后，在推荐的 OpenWrt / Linux 生产部署（`[web].gateway = true`）中，启动失败或运行失败不再退出 `canto` 主进程，以便保持 `canto.sock` 与页面在线排查。但这同时引入了两处生产高可用缺口：

1. **运行中崩溃无法自愈**：`sing-box` 进程异常退出（或因运行期运维切换失败回落）时，`GatewayRuntime` 拆除 `NetworkGuard` 并永久停留在待机态；由于 `canto` 主进程保持存活，外部 `procd`（`respawn`）或 `systemd`（`Restart=on-failure`）不会触发重启。
2. **冷启动竞态无法自动恢复**：宿主机开机初期 WAN / PPPoE / DNS / NTP 尚未就绪时，`enabled = true` 的首启立即失败并永久滞留 `Error` 待机态，缺少可选冷启动延迟与自动重试机制。

## 决定

1. **统一「期望运行」自动恢复不变量**：
   - 在**网关控制台**模式（`web_gateway_mode = true`）下，只要 `work_dir/gateway.json` 合法通过 `validate_for_start()` 且 `enabled = true`，任何非人工停止导致的离场路径——包括冷启动失败、运行中 `sing-box` 非零退出、运行中 `sing-box` 意外以退出码 `0` 退出（非 `StopGateway`），以及运行期**刷新** / **二进制更新** / 手动 `RestartSingBox` / Tier-2 配置回滚双失败回落至 `Error`——均统一进入自动退避恢复，并始终保持 `canto.sock` 与**网关控制台**在线。
   - 仅在以下情况**禁止**自动拉起：人工执行 `StopGateway`（持久化 `enabled = false`）、未初始化（`Uninitialized`）、`gateway.json` 解析或结构错误、`validate_for_start()` 静态校验失败，以及原本 `enabled = false` 时人工启动失败。
   - 每次自动拉起（含冷启动延迟到期）前均重新读取并校验 `work_dir/gateway.json`：文件被删除转入 `Uninitialized`；被改为 `enabled = false` 转入 `Stopped`；损坏或未通过 `validate_for_start()` 则停止重试并留在 `Error`（`recovery.mode = idle`）；外部修正后则以最新配置直接恢复。开机即不通过 `validate_for_start()` 时直接进入 `Error`（`idle`），不空等冷启动延迟。

2. **独立内置退避阶梯、零闪存写入与稳定归零窗口**：
   - 进程恢复采用独立于**源配置**/**大陆 IP 列表** **刷新**调度器（`5m` 起步）的内置固定封顶阶梯：**`5s → 15s → 30s → 60s → 300s`**（5 分钟封顶），不暴露退避调参项；封顶后持续重试直至恢复或人工停止，重试期间零闪存写入。
   - 无论由自动恢复还是人工 `StartGateway` 成功进入 `Running`（通过启动健康窗口），均先清除 `recovery.mode` 与下次重试时间，但仅在 `sing-box` 连续稳定运行满 **`60s`** 后才将 `consecutive_failures` 归零，避免短时闪退循环将退避反复重置回 `5s`。

3. **冷启动延迟参数 `startup_delay_secs` 归属网关配置**：
   - 在 `work_dir/gateway.json` 顶层新增 `startup_delay_secs`（与 `enabled` 同级，默认 `0`，校验范围 `0–3600` 秒），在在线变更分级中归为 `Tier0Metadata`（保存不重启 `sing-box` 也不改动 nftables，仅在下次进程冷启动且 `enabled = true` 时生效）。
   - 该延迟同时覆盖**网关控制台**模式与非控制台 `canto run` 模式的冷启动（等待期间保持 `canto.sock`、Web 服务与 `SIGINT`/`SIGTERM` 响应）；非控制台模式在延迟到期后首启失败或后续崩溃仍维持既有行为（退出 `canto` 交由外部 `procd`/`systemd` 处理）。人工 `StartGateway` 与 `RestartSingBox` 不走冷启动延迟。
   - 在**网关控制台**配置页的「高级配置」区开放编辑，不加入五步初始化向导。

4. **保持四态 `GatewayLifecycleState` 不变 + 独立 `recovery` 观测结构**：
   - 维持 [ADR 0030](0030-gateway-console-and-managed-config.md) 四态生命周期（`uninitialized` / `stopped` / `running` / `error`），在 `GatewayStatusSnapshot`（加 `#[serde(default)]` 向后兼容）与 `GET /api/gateway/status` 中新增 `recovery` 观测块，包含 `mode`（`idle` / `startup_delay` / `backoff_retry`）、`startup_delay_secs`、`in_flight`、`consecutive_failures`、`last_attempt_at`、`next_attempt_at` 与 `last_trigger`（`startup_delay` / `boot_failure` / `child_exit` / `runtime_failure`）。
   - 冷启动延迟等待期对外表现为 `lifecycle = stopped` + `recovery.mode = startup_delay`；故障退避等待期表现为 `lifecycle = error` + `recovery.mode = backoff_retry`。`canto status` 与**网关控制台**概览页同步展示该恢复状态。

5. **待机并发互斥、信号响应与人工操作打断语义**：
   - 自动拉起执行 `start_from_config` 复用现有 `lifecycle_inflight` 互斥槽位，且等待计时与拉起执行均并发响应 `SIGINT`/`SIGTERM` 及时退出并清理残留网络规则。
   - `StopGateway` 在 `startup_delay` 与 `error + backoff_retry` 态下同样可用：取消待机计时、清零恢复状态与 `last_error`、落盘 `enabled = false` 并进入 `Stopped`（**网关控制台**概览页同步提供「停止网关」操作）。
   - `StartGateway` 立即抢占剩余倒计时执行启动；若失败且 `gateway.json` 原本 `enabled = true`，保留并推进退避。
   - 待机态 `ApplyGatewayConfig` 维持原有契约（取消自动恢复、写入 `enabled = false` 并保持 `Stopped`）；待机态 `InstallStandbySingBox` 成功后不取消既有 `backoff_retry` 计划。

## 备选方案

- **在 `sing-box` 崩溃时直接退出 `canto` 交由 `procd`/`systemd` 重启**：会连带中断**网关控制台**、内存日志 SSE 与同进程 **Web Studio** 服务，违背 [ADR 0030](0030-gateway-console-and-managed-config.md) 在线排障定位；保留 OpenWrt `procd` 的 `respawn` 仅作为 `canto` 主进程自身异常退出/OOM 的外层兜底。
- **将 `startup_delay_secs` 放入 `canto.toml`（引导配置）**：页面按 [ADR 0030](0030-gateway-console-and-managed-config.md) 不改写引导配置，无法满足 OpenWrt 零 SSH 在线调整的需求。
- **新增第五个 `GatewayLifecycleState` 枚举值（如 `recovering` / `starting`）**：破坏既有四态契约及前后端/CLI 状态分支；以独立 `recovery` 观测块承载子阶段更平滑且向后兼容。
- **复用 `RefreshSchedule` 的 `5m` 起步阶梯或设置最大重试次数上限**：`5m` 首步对开机 WAN 竞态和进程闪退恢复过慢；设置重试上限会在长时间断网/PPPoE 重拨后永久放弃，而 `300s` 封顶零写盘持续重试几乎无资源开销。

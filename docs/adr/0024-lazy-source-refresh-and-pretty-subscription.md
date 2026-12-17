---
status: accepted
---

# 订阅格式化输出与外部节点源按 TTL 惰性单飞刷新

扩展 [ADR 0012](0012-web-studio-producer-coexistence.md) 与 [ADR 0019](0019-non-destructive-node-source-pipeline.md)：为 Web Studio 对外分发的订阅端点（`GET /sub/{token}`）默认启用可读的格式化 JSON 输出，并为外部节点源（`SourceKind::Subscription`）引入基于 TTL 的按需惰性自动更新与并发安全契约。

## 背景

1. **订阅输出可读性不足**：此前 `ProfileCompiler::compile_template_content` 使用紧凑单行 JSON（`serde_json::to_vec`）输出且响应头缺少 `charset=utf-8`，使用方在浏览器或命令行直接检视 `/sub/{token}` 时难以阅读，中文节点名也容易因编码推断出现乱码。
2. **外部节点源缺乏自动更新**：Web Studio 仅提供手动触发的 `POST /api/sources/{id}/refresh`，而网关消费端的 `[singbox].refresh_interval_secs` 仅作用于 `singbox.source`（见 [ADR 0004](0004-refresh-keeps-last-good.md)），不会更新 Web Studio 中的外部节点源。
3. **惰性更新的并发与故障风险**：若改为在 `/sub/{token}` 请求路径上按 TTL 触发刷新，必须防止并发请求造成缓存击穿（thundering herd）、避免失败后 `lastUpdated` 未更新导致的连续穿透超时，并防止后台写回覆盖并发编辑的节点源过滤/重命名规则。

## 决定

1. **`GET /sub/{token}` 默认返回格式化 JSON**：
   - 编译输出改为 **2 空格缩进 + 末尾换行** 的 pretty-printed JSON（保留字段顺序），`ETag` 同步基于格式化后的字节流计算。
   - 响应头显式设置 `Content-Type: application/json; charset=utf-8`，保持内联直开（不强制附件下载），不新增 `?compact=1` 等格式切换参数。

2. **外部节点源采用基于 TTL 的按需惰性刷新（而非后台定时轮询）**：
   - 仅当外部使用方请求 `GET /sub/{token}` 时，检查该订阅绑定的所有 `SourceKind::Subscription` 节点源是否过期（`lastUpdated` 缺失或距今超过生效 TTL）。
   - 控制台内的 `GET /api/profiles/{id}/compiled` 与 `POST /api/templates/{id}/preview` 保持纯本地读取当前持久化节点，不在预览或模板编辑交互中隐式发起外部 HTTP 请求。

3. **并发合并、字段级回写与故障保护不变式**：
   - **按 `source_id` 单飞（Singleflight）并发等待**：同一外部节点源在途刷新期间，多个并发 `/sub/{token}` 请求共享同一次上游拉取任务并同步等待结果；若一个订阅绑定多个过期外部节点源，不同节点源之间并发拉取。
   - **Last-Good 保留与失败冷却期**：沿用 `mark_error` 保留既有 `nodes` 的语义；上游拉取或解析失败时，`/sub/{token}` 仍使用 last-good 节点继续编译返回 `200`。同时在内存中记录每个节点源的上次尝试时间，自动刷新失败后进入 **5 分钟冷却期**，冷却期内不再因 `/sub/{token}` 重复请求故障上游；Web Studio 手动点击「刷新」不受冷却期限制。
   - **字段级安全合并**：刷新完成后写回 `SourceStore` 时，不得用拉取前的整份 `NodeSource` 快照直接覆盖；必须基于存储中的最新实体仅更新刷新派生字段（`nodes`、`status`、`lastUpdated`、`lastError`、`nodeCount`），且若拉取期间该节点源已被删除或 `url` 已被用户修改，则丢弃过期的拉取结果。

4. **两级 TTL 配置与前端交互**：
   - **全局默认**：`[web]` 配置节（及环境变量）提供默认 TTL（默认 `3600` 秒 / 1 小时；`0` 表示全局默认关闭自动更新）。
   - **单节点源覆盖**：`NodeSource` 新增可选字段 `refreshIntervalSecs`（省略/`null` 表示继承全局默认，`0` 表示关闭该节点源自动更新，`> 0` 表示自定义秒数）。
   - **UI 定位**：新建节点源抽屉保持简洁默认继承全局；在节点源详情工作台为外部节点源提供常用档位选择（跟随全局默认 / 关闭 / 15 分钟 / 30 分钟 / 1 小时 / 6 小时 / 24 小时 / 自定义分钟）及生效状态展示。

## 备选方案

- **服务端后台定时轮询全部外部节点源**：会在无人使用或低频订阅场景下持续产生无意义的上游请求与磁盘持久化写入；若后续需要极低延迟，也可在此方案上平滑叠加后台预热。
- **Stale-While-Revalidate（先返回旧配置再后台异步刷新）**：下游网关若按天（如 `refresh_interval_secs = 86400`）拉取 `/sub/{token}`，节点更新会整整滞后一个周期，不符合使用方按需拉取获取最新节点的预期。
- **仅在 `canto.toml` 或仅在前端单源配置 TTL**：仅全局无法针对不同机场稳定性或按量计费源关闭/调频；仅单源则在无配置文件的容器部署下缺少统一默认值控制。

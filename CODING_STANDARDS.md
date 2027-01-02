# Coding & Review Standards

本文档收敛代码审阅（`code-review`）与开发需遵守的**判断型规范**；格式化、Clippy、Svelte 类型检查、文件行数棘轮（`scripts/check-file-lines.sh`，覆盖 Rust 与 Web 源码）、诊断状态断言检查（`scripts/check-test-assertions.sh`）与静态术语/架构扫描（`codingStandards.test.js`、`consoleSurface.test.js`）均由 CI、`pre-commit` 及测试直接守卫。

## Rust

- **命名与模块职责**：类型使用 `PascalCase`，函数/变量/模块使用 `snake_case`，常量与固定路由标记使用 `SCREAMING_SNAKE_CASE`。保持单文件职责内聚。
- **统一错误处理**：领域与接口错误统一收敛到 `src/error.rs` 中的 `CantoError`，通过 `?` 向上传播；仅在测试或有明确不变量证明且不可由调用方输入触发的路径外保持错误可传播。
- **网络状态异常安全**：任何对系统网络状态（nftables / 策略路由）的变更必须依托 `NetworkGuard` 实现 `Drop` 自动回滚，确保进程崩溃或收到中断信号时撤销残留规则；在线 `reconfigure` 仅操作受影响的地址族或 `fwmark`，任一步骤失败须先撤销本次新装规则与路由再返回 `Err`，保持未变更流量的在跑规则不受扰动；网络单测优先使用 mock 或规则生成断言，避免污染宿主网络。
- **异步取消路径防阻塞**：在可被 `SIGINT`/`SIGTERM` 或超时取消的 Tokio `async` 监督路径（尤其是 `src/supervisor/` 启动与切换）中，外部进程探测与校验须经 `tokio::process::Command` 或 `tokio::task::spawn_blocking`，避免在异步 worker 线程同步阻塞并阻塞信号响应。
- **测试组织**：单元测试放在同模块 `#[cfg(test)] mod tests`（当模块逼近 `scripts/check-file-lines.sh` 行数上限时，允许通过 `#[cfg(test)] #[path = "<module>_tests.rs"] mod tests;` 拆至同级文件并保持同模块私有可见性），命名采用 `test_<被测行为>`；HTTP/端到端集成测试按领域置于 `tests/{studio,gateway}_*_test.rs`（跨文件公共夹具置于同级 `*_common/`），避免真实墙钟短 TTL 竞态（使用可测时间边界或充裕缓存窗口）。

## Web Studio

- **技术栈与命名**：前端保持 JavaScript（`.js` / `.svelte`，Svelte 5 runes + Tailwind 4 + Vite）；标识符用 `camelCase`，组件文件用 `PascalCase`。前后端 JSON 字段对齐 `src/web/studio/model/` 与 `src/web/gateway/dto.rs` 的 `serde(rename_all = "camelCase")`，模板 `content` 保持原生 sing-box JSON 键名。
- **Pure Data Seam（领域计算与视图解耦）**：
  - `.svelte` 组件只负责 DOM 布局、交互状态与事件转发；配置转换、规范化、引用图谱、占位符展开、校验推导统一沉淀到 `web/src/data/*.js` 纯函数模块。既有大视图（如 `TemplateEditor.svelte`、`DnsEditor.svelte`）已逼近行数棘轮上限，新增区块优先拆分为聚焦子组件与纯数据模块。
  - 修改 `web/src/data/*.js` 的纯函数逻辑时，须在对应 `web/test/<module>.test.js` 同步覆盖新分支与往返边界（文件配对本身由 `codingStandards.test.js` 守卫）。
  - 跨页面状态与 `/api` 调用统一归口 `StudioStore`（`web/src/data/store.svelte.js`）与 `GatewayStore`（`web/src/data/gatewayStore.svelte.js`，负责 `/api/gateway/*` 与 `/api/auth/{capabilities,setup,password}`；`TemplateEditor.svelte` 既有 `/api/rulesets/*` 保持原位）；跨模板状态、草稿会话或派生子模板列表的批量改写也统一经由 `StudioStore` 方法与 `web/src/data/*.js` 提交，不在 `.svelte` 视图内直接修改其他模板对象字段。UI 组件测试使用 `web/test-ui/helpers.js` 的夹具同步 `templateSession` 基线、通过 `renderWithProviders` 挂载依赖 `Tooltip.Provider` 的子组件，并复用公共抽屉/弹窗交互辅助函数。
- **交互、布局与视觉层级**：完整设计决策见 [ADR 0016](docs/adr/0016-web-studio-ui-patterns-and-visual-hierarchy.md) 与 [ADR 0020](docs/adr/0020-confirm-modal-and-drawer-discard-guard.md)：
  - 按数据本质选型（深层配置用 Master-Row + Drawer、出站策略用紧凑表格、节点分组用 Accordion 正则调试、海量规则用宽幅 Modal）；顶层模板与节点源采用单列主行列表 + 全宽详情页下钻。
  - 编辑抽屉与表单使用本地 Draft 暂存，仅在用户确认或点击主保存时显式写回。
  - 破坏性操作统一使用 Confirm Modal 二次确认，存在被引用关系（如模板/节点源被订阅或派生模板引用）时在弹窗中明确列出受影响实体。
  - 全视口或抽屉仅保留一个实心 `btn-primary` 主操作；列表行内操作统一采用带边框 `btn-secondary`（删除用 `btn-secondary btn-danger`）配「图标 + 简明中文」标签。

## Commit & Pull Request

- 提交信息遵循 Conventional Commits（`feat:`、`fix:`、`refactor:`、`docs:`、`test:`、`chore:`），动词开头说明改动点。
- PR 须附带变更背景、改动摘要与本地全量检查结果；涉及防火墙或进程监督变更时附上异常退出恢复验证。

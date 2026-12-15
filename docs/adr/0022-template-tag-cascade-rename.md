---
status: accepted
---

# 配置模板 Tag 联动重命名与单一语义引用图谱

扩展 [ADR 0015](0015-modular-template-directory-and-canto-prefix.md)、[ADR 0016](0016-web-studio-ui-patterns-and-visual-hierarchy.md) 与 [ADR 0021](0021-studio-sing-box-1-14-strict-contract.md)：在 Web Studio 配置模板编辑器中支持四套 Tag 命名空间的原子联动重命名，保持原生 sing-box JSON 自然键持久化，不引入隐藏代理 ID。

## 背景

在配置模板中，节点分组、出站策略组、端点、DNS 服务器、入站与规则集之间存在密集的跨分区 Tag 引用，且后端 [model.rs](../../src/web/studio/model.rs) 与前端校验均强制执行全引用闭环。此前修改任意实体 Tag 后，用户必须手动切到多个分区逐一修补所有悬空引用，且行内输入框按 `oninput` 逐字写入模板草稿，无法安全表达“从旧 Tag 重命名为新 Tag”的原子意图。

## 决定

1. **保持自然键 Tag，不引入隐藏代理 ID**：
   - 模板磁盘持久化、REST API 与前端草稿均继续直接使用人类可读的原生 `tag` 字段，严格维护 [ADR 0015](0015-modular-template-directory-and-canto-prefix.md) 中原生 sing-box 模块（`dns.json`、`route.json`、`inbounds.json`、`endpoints.json`、`experimental.json`）1:1 对齐官方规范的约定。
   - 不新增后端专用 rename API，重命名完全在前端草稿纯函数层完成，随模板显式保存一并提交并经由现有严格校验。

2. **单一语义引用图谱（Single Source of Truth）**：
   - 在 `web/src/data/` 纯函数层维护统一的 sing-box 1.14 语义引用图谱，同时服务**联动重命名**与**删除影响提示**，绝不做全 JSON 盲目字符串替换。
   - 覆盖四套独立命名空间：
     - **出站类（全局互斥：`node_groups` ∪ `policy_groups` 含 `direct` ∪ `endpoints`）**：联动 `policy_groups[].outbounds[]` / `default`、`route.rules[].outbound` / `preferred_by`、`route.final`、`dns.servers[].detour`、`rule_sets[].http_client.detour`、`endpoints[].detour`、`experimental.clash_api.external_ui_download_detour`、`ntp.detour`、`services[].detour`。
     - **DNS 服务器（`dns.servers`）**：联动 `dns.final`、`dns.rules[].server`、`dns.servers[].domain_resolver`、`route.default_domain_resolver`、`route.rules[].server`、`ntp.domain_resolver`、`endpoints[].domain_resolver`、`services[].domain_resolver`。
     - **入站（`inbounds`）**：联动 `route.rules[].inbound` 与 `dns.rules[].inbound`。
     - **规则集（`rule_sets`）**：仅对 `local` / `inline` 规则集的单 Tag 启用联动，更新 `route.rules[].rule_set` 与 `dns.rules[].rule_set`；冲突检测覆盖全部规则集（含 `remote`）。
   - 所有规则字段均递归遍历 `type: "logical"` 子规则，并保留字段原有的字符串、字符串数组或 `{ server, ... }` 对象形态。

3. **原子提交与冲突保护不变式**：
   - **抽屉编辑（DNS 服务器、入站、端点）**：在点击抽屉“确定”时一次性提交旧 Tag → 新 Tag 并触发联动；将抽屉内 Tag 冲突升级为硬性阻断（禁用“确定”按钮），并补齐端点与节点分组/出站策略组的跨类冲突检查。
   - **行内编辑（节点分组、出站策略组含 `direct`、`local`/`inline` 规则集）**：输入过程中维护本地输入态并实时标红校验，支持 `Esc` 还原与中文 IME 组合态保护；仅在失焦（blur）或回车（Enter）时做 `trim()` 后原子提交。
   - **严禁同名合并与空值改写**：目标 Tag 为空或与同命名空间已有 Tag 冲突时，拒绝联动改写任何下游引用；行内提交失败时自动回退输入框至原 Tag 并给出明确错误提示。若异常旧数据中 `oldTag` 本身已重名（出现 `> 1` 次），仅修改当前项 `tag` 而不改写下游引用，以安全解除冲突。
   - 联动实际更新了 `count > 0` 处引用时，在模板页头状态区展示自动消失的轻量同步计数提示。

4. **明确不做联动的边界**：
   - 删除实体维持现有确认弹窗列出影响、确认后仅删除实体的行为，不自动删除或篡改下游规则。
   - `remote` 规则源的 `tag_prefix` 维持现有行为（仅影响后续新勾选的资产），不批量改写已有远程 Tag（避免破坏 `{tag}.srs` 远端路径）。
   - 节点分组 `{...}` 正则占位符与节点源重命名规则不参与模板 Tag 联动。

## 备选方案

- **引入持久化隐藏 Tag ID（引用处存代理 ID，展示与编译时翻译回 Tag）**：与 [ADR 0015](0015-modular-template-directory-and-canto-prefix.md) 原生 sing-box JSON 落盘契约冲突，引入存量模板迁移成本，破坏逻辑规则与高级模块的原生 JSON 编辑体验，且依然需要在后端编译、后端校验、前端删除影响查找与全站渲染等 6 处维护同样的引用字段清单。
- **仅在前端内存使用瞬态 ID（加载时 hydrate、保存/预览前 dehydrate）**：仍需侵入改造所有模板编辑器视图、数据模块与单元测试，且同样受阻于多处原生 JSON 文本框的双向转译，复杂度远高于单一纯函数引用图谱原地替换。
- **在行内输入框 `oninput` 上逐字实时联动**：删空重写或输入法组合态会瞬间破坏或误合并下游引用。

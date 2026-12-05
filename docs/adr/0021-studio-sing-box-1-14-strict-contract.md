---
status: accepted
---

# Web Studio 对齐 sing-box 1.14 严格契约与多源消歧

扩展并收口 [ADR 0015](0015-modular-template-directory-and-canto-prefix.md)、[ADR 0018](0018-studio-compiles-for-sing-box-1-14.md) 与 [ADR 0019](0019-non-destructive-node-source-pipeline.md)：清理残留兼容代码，明确模板保存时的 sing-box 1.14 严格校验边界、出站两层目标集合以及多节点源配置编译消歧规则。

## 决定

1. **彻底移除历史迁移与兼容路径**：
   - 模板不再接受或读取 `content.outbounds`、`route.rule_set`、`download_detour` 与 `policy_groups` 中的 `type: "block"`，前端同步移除 `migrateLegacyRuleSets`、旧字段自动清洗及死代码示例。
   - 模板禁止内置编译期产物字段（顶层 `http_clients` 与 `route.default_http_client`）。

2. **sing-box 1.14 严格校验与全引用闭环**：
   - 保存模板时硬性拦截 sing-box 1.14 已移除或废弃字段（`dns.independent_cache`、旧版顶层 `dns.fakeip`、旧版 `dns.servers[].address`、入站 `sniff` / `sniff_override_destination` / `domain_strategy`、`tun.inet4_address` / `inet6_address`、`experimental.cache_file.store_rdrc` / `rdrc_timeout`、`tls.acme`）。
   - 校验全模板引用闭环（含递归遍历 `type: "logical"` 规则）：`rule_sets[].http_client.detour`、`route.rules[].outbound`、`route.final`、`route.default_domain_resolver`、`dns.servers[].detour` / `domain_resolver`、`dns.rules[].server`、`dns.final` 均必须指向已定义目标；同时允许 `remote` 规则源的 `http_client` 留空，并在全留空时由界面给出非阻断提示。

3. **出站两层边界与显式 `direct`**：
   - `policy_groups` 支持 `selector` 与 `urltest` 策略组，且必须至少保留一个 `type: "direct"` 条目；不再隐式放行魔法字符串 `"直连"` / `"direct"`，也不在编译期凭空合成 `"direct"`。
   - `endpoints` 正式纳入合法出站与 Detour 目标集合（可用于 `policy_groups`、`route.rules`、`route.final`、`dns.servers[].detour` 与 `rule_sets[].http_client.detour`）。

4. **Rust `regex` 单一真源与跨源确定性消歧**：
   - 节点分组正则语法与预览校验以 Rust `regex` 引擎为唯一标准，禁止前瞻/后行断言与反向引用；编译展开前对 `{...}` 占位符执行首尾去空白。
   - 多节点源合并编译时延续 [ADR 0019](0019-non-destructive-node-source-pipeline.md) 的 `-2`、`-3` 后缀规则执行跨源重名消歧，并避开 `policy_groups`、`node_groups` 与 `endpoints` 已占用 tag，防止静默丢节点或产生组内自引用环路。

5. **核心 1.14 表单与长尾 JSON 兜底 + 在线编译预览**：
   - 高频配置（DNS 服务器/规则、路由动作/匹配、入站与 WireGuard/Tailscale 端点、本地/内联/自定义远程规则集）提供结构化 UI；`ntp`、`certificate`、`services` 与 `experimental` 高级子块收敛至「运行与高级」分区以 JSON 编辑卡片承接。
   - 提供模板草稿预览（`POST /api/templates/{id}/preview`，宿主机 `PATH` 存在 `sing-box` 时附带 `sing-box check` 结果）与已保存订阅编译查看（`GET /api/profiles/{id}/compiled`）。

## 备选方案

- **在编译阶段遇到跨源节点重名直接报错**：若上游机场临时出现重名节点会导致订阅直接不可拉取，可用性过差；选择确定性 `-2`/`-3` 消歧可保持单源与多源语义一致。
- **在编译期为缺失 `direct` 的模板自动合成 `"direct"`**：会与中文默认模板常用的 `"直连"` tag 冲突并掩盖悬空引用；强制模板显式保留至少一个 `type: "direct"` 条目更清晰。

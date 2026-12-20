---
status: accepted
---

# 配置模板单层继承与结构化变体

扩展 [ADR 0015](0015-modular-template-directory-and-canto-prefix.md)、[ADR 0021](0021-studio-sing-box-1-14-strict-contract.md) 与 [ADR 0022](0022-template-tag-cascade-rename.md)：为 Web Studio 引入「基础模板 + 派生模板」的单层继承机制与结构化模板变体（Template Overlay），解决同一套核心分流拓扑跨终端（如手机/Mac 客户端与 OpenWrt ShellCrash 路由器）重复维护、规则易漂移的问题。

## 背景

在多端使用场景中，不同终端共享绝大部分 `policy_groups`、`node_groups`、`rule_sets`、`route.rules`、`dns`、`experimental` 与 `log`，但存在少量不可消除的环境差异：
1. **入站与端点差异**：手机/Mac 客户端需要 `tun-in` 与 Tailscale 端点（`ts-ep`），而 OpenWrt 上的 ShellCrash（默认未启用 `disoverride=1`）自行托管 `inbounds`/`tun` 与 `add_route`，订阅侧需输出空 `inbounds` 与 `endpoints`。
2. **规则与 DNS 局部差异**：客户端常在 `route.rules` 头部前插数条特定规则（如按 `wifi_ssid` 直连、Tailscale 网段路由、`sniff`、`hijack-dns`），并在 `dns.servers` / `dns.rules` 中增加 `dns_local` 或调整 `dns_fakeip` 网段；这些差异在路由器端不能出现或网段不同。

此前只能维护两份相互独立的配置模板，任何公共规则调整都需手工同步修改两次，极易产生规则顺序或内容漂移。

## 决定

1. **单层继承边界与基础模板自身闭环**：
   - 仅支持**单层继承**（**基础模板 → 派生模板**，深度上限为 1；禁止派生模板再被继承），杜绝多层链式继承带来的排查复杂度。
   - **基础模板**本身必须是一份完整合法的 sing-box 1.14 配置模板（推荐按“公共最小内核”组织），保存时必须独立通过 `validate_template_content` 的全引用闭环校验；**派生模板**在与其基础模板合成完整配置后同样执行全引用闭环校验。
   - **订阅 (Profile)** 模型保持不变（`1 个模板 + N 个节点源`），存量订阅可通过修改 `templateId` 在保留原 `token` 的前提下无感切换至派生模板。

2. **结构化模板变体（Structured Overlay）**：
   - **整块模块继承 / 覆写**（`#81`）：`inbounds`、`endpoints`、`log`、`experimental`、`ntp`、`certificate`、`services` 等模块支持在「继承基础模板」与「本端独立覆写」之间切换。
   - **按 Tag 局部合并与标量覆写**（`#82`、`#83`）：`dns.servers` 等以 `tag` 索引的集合支持按 `tag` 覆写局部字段（如调整 `dns_fakeip` 的 `inet4_range`/`inet6_range`）、新增或屏蔽；支持覆写 `dns.strategy`、`dns.final`、`route.final` 等标量配置。
   - **规则列表增量操作**（`#82`、`#83`）：`route.rules` 与 `dns.rules` 支持前置插入（`prepend`）、后置追加（`append`）与屏蔽基础规则（`suppress`），确保基础模板增删共用规则时各派生模板自动同步。
   - **规范化规则对象匹配（Canonical Rule Match）**（`#82`、`#83`）：`suppress` 在变体中保存被屏蔽基础规则的完整 JSON 对象，按**键序无关的结构化等价**匹配。不依赖列表下标（避免基础规则插删时错位），也不向原生 `route.json`/`dns.json` 注入隐藏代理 ID，保持 [ADR 0015](0015-modular-template-directory-and-canto-prefix.md) 与 [ADR 0022](0022-template-tag-cascade-rename.md) 的原生 sing-box JSON 1:1 契约；若基础规则被修改或移除导致无法匹配，UI 显式提示失效屏蔽项而不静默误伤其他规则。

3. **跨模板引用完整性与生命周期保护**（`#84`）：
   - **删除保护**（`#84`）：仍有派生模板继承某份基础模板时，禁止删除该基础模板，并在错误与确认弹窗中列出受影响的派生模板。
   - **保存联动校验**（`#84`）：保存对基础模板的修改时，后端同时合成并校验其**全部直接派生模板**的 1.14 引用闭环；若基础模板删除或修改了仍被派生模板引用的 Tag，阻断保存并指出受影响的派生模板。校验覆盖出站类（`policy_groups` / `node_groups` / `endpoints`）、`dns.servers` 与 `rule_sets`；`route.rules[].inbound` / `dns.rules[].inbound` 不阻断派生模板将 `inbounds` 覆写为 `[]` 时仍继承的基础规则。
   - **Tag 联动重命名**（`#84`）：结合 [ADR 0022](0022-template-tag-cascade-rename.md)，在基础模板执行 Tag 联动重命名时同步覆盖或提示更新子派生模板中的引用。

4. **磁盘持久化与 Web Studio 交互**：
   - **目录与文件契约**：延续 [ADR 0015](0015-modular-template-directory-and-canto-prefix.md) 的 `work_dir/studio/templates/<id>/` 结构。普通/基础模板文件结构不变；派生模板在 `meta.json` 中记录可选 `baseTemplateId`，变体差异持久化为 `canto.overlay.json`。
   - **编辑器交互**：复用 [`TemplateEditor.svelte`](../../web/src/views/TemplateEditor.svelte) 全宽详情页，同一视图内展示「继承自基础模板（只读标记）+ 本端覆写/增量」，支持「从此模板派生」、「查看基础模板」与「脱离继承（物化为独立模板）」。
   - **OpenWrt / ShellCrash 边界**：延续 [ADR 0007](0007-openwrt-needs-shellcrash-parity.md) 的现实约束，OpenWrt 派生模板兼容 ShellCrash 默认托管模式（不强迫开启 `disoverride=1`），通过覆写输出 `inbounds: []`、`endpoints: []` 与不含客户端专属规则的 `route`/`dns`。

## 备选方案

- **仅在订阅（Profile）层挂载覆写规则**：在 Canto 术语体系中，订阅只负责绑定模板与节点源并分发 Token，将模板拓扑差异挂到订阅上会导致同终端模板无法跨节点源组合复用，并混淆模板与订阅的职责边界。
- **纯模块级整块替换（不支持规则列表增量与按 Tag 局部合并）**：两份模板在 `route.rules` 与 `dns` 上均有大量共用规则与仅 2~4 条差异；若仅支持整块替换，修改共用分流规则时仍需在各派生模板重复操作，无法真正消除重复维护。
- **通用 JSON Patch (RFC 6902)**：基于数组下标的路径（如 `/route/rules/0`）在基础模板调整规则顺序时极易错位损坏，且难以与 Web Studio 的结构化表单抽屉及 Tag 联动重命名集成。
- **纯消费端剥离（Studio 只维护 1 份完整客户端配置）**：ShellCrash 的 `singbox_modify.sh` 会原样保留订阅中的 `route`，无法安全剥离 `wifi_ssid` 或引用不存在端点 `ts-ep` 的路由规则，也无法表达 `dns_fakeip` 网段等细粒度端差异。

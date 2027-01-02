# Architecture Decision Records

按工作区域索引 ADR；探索对应模块前先阅读相关决策。

## 网关消费、捕获路径与网络规则

- [0001](0001-gateway-consumes-external-source.md)：网关消费外部或 Studio 产出的完整 sing-box JSON
- [0002](0002-source-file-or-url.md)：`[singbox].source` 支持本地路径与 HTTP(S) URL
- [0003](0003-replace-shellcrash-on-test-linux.md)：先在测试 Linux / netns 验证网关接管
- [0004](0004-refresh-keeps-last-good.md)：URL 源刷新失败保留 last-good，成功则重启 sing-box
- [0005](0005-replace-means-takeover-not-parity.md)：测试 Linux 接管阶段的行为边界
- [0006](0006-no-shellcrash-uninstaller.md)：canto 仅管理自身的 `table inet canto` 与路由表 167
- [0007](0007-openwrt-needs-shellcrash-parity.md)：生产 OpenWrt 上线前的现网对等要求
- [0008](0008-intent-first-network-configuration.md)：意图优先（lan / local / docker、tcp / udp / ports、bypass_cn）的网络配置模型
- [0009](0009-tun-auto-redirect-default.md) *(superseded)*：TUN + `auto_redirect` 方案，已被 0010 取代
- [0010](0010-gateway-owns-nft.md)：canto 直接持有 nftables；LAN 走 prerouting、本机走 output
- [0011](0011-tproxy-only-cn-ip-file.md)：默认捕获统一走 tproxy；大陆 IP 绕过读取 `cn_ip.txt`
- [0026](0026-unified-tproxy-and-openwrt-gateway-boundary.md)：全场景统一 `tproxy`、OpenWrt `fw4` 声明式边界与 sing-box 1.14+ 网关覆盖契约
- [0027](0027-gateway-control-socket-and-source-refresh.md)：网关 UDS 控制通道、源配置条件刷新、封顶退避与闪存友好状态观测
- [0028](0028-cn-ip-list-refresh-and-source-governance.md)：大陆 IP 列表多源回退、CIDR 规范化合并、条件刷新与控制面观测契约
- [0029](0029-sing-box-binary-download-verification-and-safe-update.md)：sing-box 二进制下载、强制 SHA256 校验、安全更新与自动回滚契约
- [0030](0030-gateway-console-and-managed-config.md)：网关控制台、引导配置与网关配置彻底分离、四态生命周期、私网首次设密与安全边界（Epic `#90`：`#94`–`#97`）
- [0031](0031-gateway-auto-recovery-and-startup-delay.md)：网关控制台模式自动退避恢复、冷启动延迟与运行态观测契约（`#101`）
- [0032](0032-dynamic-network-topology-netlink-refresh.md)：动态网络拓扑与 IPv6 PD 前缀变更时的 Netlink 监听与自检刷新契约（`#102`）
- [0033](0033-ipv6-policy-tproxy-and-leak-prevention.md)：三态 IPv6 策略（直通 / `tproxy` 捕获 / `block` 防泄漏）、`cn_ipv6.txt` 治理与 IPv6 转发诊断契约（`#104`）

## Web Studio 架构、持久化与编译契约

- [0012](0012-web-studio-producer-coexistence.md)：网关消费端与 Web Studio 生产端共存
- [0013](0013-split-node-groups-from-policy-groups.md)：拆分出站策略组与节点分组两层结构
- [0014](0014-decouple-rule-sets-and-support-release-providers.md)：规则集独立解耦与 GitHub Release 规则源预设
- [0015](0015-modular-template-directory-and-canto-prefix.md)：配置模板模块化目录拆分与 `canto.` 命名空间隔离
- [0018](0018-studio-compiles-for-sing-box-1-14.md)：Web Studio 编译输出只面向 sing-box 1.14
- [0019](0019-non-destructive-node-source-pipeline.md)：节点源保留原始节点并通过非破坏性管线派生生效节点
- [0021](0021-studio-sing-box-1-14-strict-contract.md)：sing-box 1.14 严格保存校验、两层出站目标与多源消歧
- [0022](0022-template-tag-cascade-rename.md)：模板四套 Tag 命名空间联动重命名与单一语义引用图谱
- [0023](0023-web-studio-docker-image.md)：Web Studio 纯服务端 Docker 镜像与 `network.enabled` 默认禁用
- [0024](0024-lazy-source-refresh-and-pretty-subscription.md)：订阅格式化输出与外部节点源按 TTL 惰性单飞刷新
- [0025](0025-template-inheritance-and-structured-overlay.md)：配置模板单层继承与结构化变体（Epic `#80`：`#81`–`#84`）

## Web Studio UI 交互与表面规范

- [0016](0016-web-studio-ui-patterns-and-visual-hierarchy.md)：Master-Row + Drawer 交互、单一 `btn-primary` 层级与 Pure Seam
- [0017](0017-console-surface-charcoal-and-copper.md) *(superseded)*：旧版炭灰与铜暗色表面；已被 `#78` 亮色石板表面取代
- [0020](0020-confirm-modal-and-drawer-discard-guard.md)：统一 Confirm Modal 与 Drawer 未保存草稿放弃守卫

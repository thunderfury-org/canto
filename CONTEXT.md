# Canto

canto 是基于 sing-box 的透明代理网关控制面与可视化配置中心：既能在 Linux / OpenWrt 上消费完整 sing-box JSON、覆盖入站并编排劫持规则；也能通过内置 Web Studio 管理配置模板、节点源和订阅。

## Language

**源配置**:
canto 网关消费的一份完整 sing-box JSON。可来自外部服务或 canto 自身的 Web Studio。
_Avoid_: 订阅, 配置

**源地址**:
取得源配置的位置，本地路径或 HTTP(S) URL。
_Avoid_: 订阅链接

**覆盖**:
canto 对源配置的改写，使入站、路由标记、宿主本地 `hosts` DNS 与可选的 `clash_api` 监听地址对齐网关环境与数据包劫持。
_Avoid_: 合并, 补丁, 转换

**刷新**:
网关运行中重新取得源配置或 `cn_ip.txt`，或重新探测宿主机网络拓扑并自检 `table 167` 策略路由与 `table inet canto`，在必要时再次覆盖或原子更新网关网络规则（零写盘、不重启 `sing-box`）。
_Avoid_: 热更新, 订阅更新, reload

**运行时配置引擎 (Runtime Config Engine)**:
网关消费端统一管理源配置获取、入站覆盖、语法校验、last-good 缓存与原子落盘刷新的深模块。
_Avoid_: 配置管理器, 配置生成器, 配置同步器

**网关**:
canto 编排透明代理的那台 Linux / OpenWrt 机器。
_Avoid_: 客户端, 节点, 路由器

**劫持意图**:
拦谁（lan / local / docker）、拦什么（tcp / udp / ports）、如何处理 IPv6（**IPv6 策略**：`passthrough` / `tproxy` / `block`）、绕过什么（bypass_cn）。
_Avoid_: 模式, 代理模式

**IPv6 策略**:
**网关**对 IPv6 数据流量的三态编排策略：`passthrough`（直通，默认；仅保留 IPv6 DNS 防泄漏劫持，不捕获或拦截 IPv6 数据流量）、`tproxy`（IPv6 透明代理捕获与 IPv6 `table 167` 策略路由）或 `block`（防泄漏拦截，放行 ICMPv6、DNS、保留地址、LAN 前缀与大陆 IPv6，对其余公网 IPv6 全端口 TCP/UDP 执行 `reject` 促使客户端快速回落 IPv4）。
_Avoid_: IPv6 模式, 代理模式, 双栈模式

**捕获**:
把数据包送进 sing-box 入站的内核路径。网关统一走 tproxy，由 canto 编排 nft。
_Avoid_: 管道, auto_redirect, TUN

**大陆 IP 绕过**:
nft 在打标/tproxy（或 IPv6 防泄漏拦截）之前分别按 `cn_ip.txt`（`@cnip`）与激活态下的 `cn_ipv6.txt`（`@cnip_ipv6`）对目的地址 return。
_Avoid_: geoip, 源配置 cnip

**大陆 IP 列表**:
**网关**用于**大陆 IP 绕过**的 CIDR 列表（IPv4 为 `cn_ip.txt`，非直通 **IPv6 策略**下惰性激活 IPv6 `cn_ipv6.txt`），支持有序多源拉取或本机维护，不依赖**源配置**中的 `cnip` 规则集。
_Avoid_: 大陆 IP 源地址, geoip, cnip 规则集

**sing-box 二进制**:
**网关**托管并执行的数据面 `sing-box` 可执行文件。
_Avoid_: 内核, 核心, 代理内核

**二进制更新**:
获取、校验并原子切换 **sing-box 二进制**（含失败回滚）的生命周期操作，与仅更新配置或列表的**刷新**相互独立。
_Avoid_: 刷新, 内核升级, 热更新

**网关控制台 (Gateway Console)**:
面向**网关**消费端的内置 Web 运维与配置管理面，提供首次初始化引导、运行态与诊断观测、**网关配置**在线编辑、启停控制、**刷新**触发、**二进制更新**与实时日志查看。
_Avoid_: Dashboard, 网关面板, 管理后台, 节点面板

**引导配置 (Bootstrap Config)**:
进程启动所需的静态 `canto.toml` 配置（含工作目录、`[web]` 监听与能力开关），不包含**网关配置**且不由**网关控制台**改写。
_Avoid_: 网关配置, 源配置

**网关配置 (Gateway Config)**:
独立于**引导配置**、由**网关控制台**托管并持久化于 `work_dir/gateway.json` 的**网关**运行配置（含启停状态、**源地址**、**劫持意图**、网络与更新参数）。
_Avoid_: 源配置, 配置文件, 模板

**配置模板 (Template)**:
Web Studio 中可被多份订阅共用的 sing-box 配置骨架。配置编译只读取已保存的这份。
_Avoid_: 模板文件, 基础配置, 草稿

**基础模板 (Base Template)**:
不继承其他配置模板、自身完整合法且可被派生模板继承的配置模板。
_Avoid_: 父配置, 公共片段, 母模板

**派生模板 (Derived Template)**:
单层继承自某份基础模板、仅保存自身模板变体并在编译或校验时与基础模板合成的配置模板。
_Avoid_: 子配置, 补丁模板, 覆写模板

**模板变体 (Template Overlay)**:
派生模板相对其基础模板的差异集合，用于表达整块模块的切换、按 Tag 局部合并以及规则列表的增量增删。
_Avoid_: 覆盖, 补丁, diff, 模板合并

**草稿 (Draft)**:
已登录后，用户对一份配置模板、节点源或订阅做出、但尚未保存的修改。同一次打开里离开后再回来，草稿仍在。保存之前不影响已发布的内容。
_Avoid_: 已同步更新, 自动保存, 临时模板

**保存 (Save)**:
用按下保存时展示的这份，替换已保存的那份。引用它的每份订阅在下次编译时都看到新内容。
_Avoid_: 同步, 自动保存

**放弃 (Discard)**:
丢掉一份配置模板或节点源的草稿，编辑器回到服务器上当前已保存的那份。取不回那份时，草稿还在。
_Avoid_: 还原, 撤销, 重置

**节点源 (Node Source)**:
向 Web Studio 提供代理节点的输入源，支持 Clash YAML（`proxies:`）、Base64 协议 URI 列表与 sing-box 原生 JSON。
_Avoid_: 节点池, 订阅源

**节点源刷新 (Source Refresh)**:
Web Studio 重新获取外部节点源的原始节点并在失败时保留上次成功节点的更新动作，可由控制台手动触发或由订阅拉取在超过有效期时惰性触发。
_Avoid_: 节点同步, 订阅更新, 后台轮询

**原始节点**:
节点源获取并解析后保留的未加工代理节点。
_Avoid_: 全部节点, 解析节点

**生效节点**:
原始节点通过节点源过滤规则、并完成重命名与前缀拼接后，实际参与标签展开与配置编译的节点。
_Avoid_: 过滤节点, 可用节点, 活跃节点

**已过滤节点**:
未通过节点源过滤规则而不参与下游展开与编译，但在节点源管理中保留可见的节点。
_Avoid_: 禁用节点, 无效节点, 丢弃节点

**订阅 (Profile)**:
一份配置模板加若干节点源。保存后得到一条订阅地址，可供**网关**作为**源地址**拉取，也可通过**导入链接**或二维码导入到 sing-box 客户端。不是节点源，也不是网关的源配置。
_Avoid_: 配置档案, 分发配置, 源配置, 订阅配置

**导入链接 (Import Link)**:
面向 sing-box 图形客户端（SFI / SFA / SFM 等）的 `sing-box://import-remote-profile` 协议链接，封装**订阅**的拉取地址与名称，用于扫码或一键导入远程配置。
_Avoid_: 订阅链接, 源地址, 节点链接

**访问 Token**:
一条订阅的链接凭证。持有它不能进入 Web Studio。
_Avoid_: 密码, Admin Token, 管理认证, 订阅 Token

**管理认证**:
Web Studio 的进入门槛，凭据是密码。
_Avoid_: 访问 Token, admin-auth, 登录

**密码**:
管理认证的凭据。不是访问 Token，也不是账号密码。
_Avoid_: 管理口令, 口令, Admin Token, 访问 Token

**节点分组 (Node Group)**:
配置模板中负责按地区或用途通过正则占位符（如 `{(?i)hk}`）筛选并聚合代理节点的分组单元（通常为 `urltest` 自动测速或 `selector` 手动分组）。
_Avoid_: 策略组, 节点池, 代理列表

**出站策略组 (Policy Group)**:
配置模板中面向路由分流规则与 DNS Detour 的高层出站决策单元。其候选出站只能是已定义的节点分组、端点和直连。
_Avoid_: 节点分组, 出站组, 拒绝出站

**端点 (Endpoint)**:
配置模板中与直连或节点分组并列的网络端点单元（如 WireGuard、Tailscale），可作为路由规则、出站策略组、DNS Detour 与规则源下载的合法出站目标。
_Avoid_: 代理节点, 入站

**拒绝**:
路由分流规则的一种结果：丢弃这条连接。它不是出站。
_Avoid_: block, 拒绝出站

**标签展开 (Expansion)**:
Web Studio 在编译配置时，将节点分组中的正则占位符匹配并替换为具体节点标签的计算过程。
_Avoid_: 宏展开, 占位符替换

**配置编译 (Compilation)**:
Web Studio 将订阅结合配置模板与关联节点源，经由标签展开与完整性校验组装为可用 sing-box JSON 的过程。
_Avoid_: 动态生成, 导出配置, 打包

**规则集 (Rule Set)**:
定义域名、IP CIDR 等特征集合的可重用分流资产单元，独立于具体的路由分流或 DNS 规则，支持 sing-box 1.14+ 多标签聚合定义。
_Avoid_: 路由集, 规则文件, 分流包

**规则源 (Rule Source)**:
配置模板中的一条规则集来源，拥有自己的 Tag 前缀、已选规则集，以及下载这些规则集所走的出站。
_Avoid_: provider, 规则订阅源

**规则源预设 (Rule Set Release Provider)**:
提供批量规则集发布的 GitHub Release 资产源与预设配置，支持 Web Studio 自动化探测 Release 资产并提供规则勾选装配。
_Avoid_: 规则订阅, 外部规则源, 规则抓取器

**确认弹窗 (Confirm Modal)**:
请求用户确认破坏性操作、草稿放弃或冲突覆写的阻断式居中浮层。
_Avoid_: confirm, 警告框, 提示框, 对话框

**控制台表面**:
Web Studio 的亮色工具表面：浅石板灰底（`#f8fafc`）配合高对比文字（`#0f172a`），仅以品牌蓝（`#2563eb`）标记实心主操作（`btn-primary`）与键盘焦点环。
_Avoid_: 主题, 皮肤, 暗黑模式, 炭灰与铜

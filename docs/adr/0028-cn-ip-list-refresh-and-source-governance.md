---
status: accepted
---

# 大陆 IP 列表多源回退、CIDR 规范化合并、条件刷新与控制面观测契约

扩展 [ADR 0011](0011-tproxy-only-cn-ip-file.md)、[ADR 0026](0026-unified-tproxy-and-openwrt-gateway-boundary.md) 与 [ADR 0027](0027-gateway-control-socket-and-source-refresh.md)：确立 `#88` **大陆 IP 列表**（`cn_ip.txt`）的来源治理、CIDR 规范化合并、闪存友好条件**刷新**、控制面触发与统一观测契约。

## 背景

此前**网关**在 `bypass_cn = true` 时存在多处运维与闪存磨损隐患：周期自动**刷新**忽略了 `NetworkGuard::refresh_cnip` 的 `Ok(false)` 返回值，导致列表未变化时仍反复覆写 `work_dir/cn_ip.txt`；解析按行序做去重且未归零主机位、未拒绝 `0.0.0.0/0`；上游下载 URL 硬编码为单一地址且无条件请求或回退能力；定时仅按 `Instant::now() + interval` 计时，短周期重启会导致 7 天倒计时反复归零；同时缺乏在线手动触发、失败退避与统一观测状态，无法支撑 `#90` 网关管理页面。

## 决定

1. **来源配置、多源有序回退与下载通道**：
   - 新增 `[network].cn_ip_urls: Vec<String>`（仅允许 `http://` / `https://`，启动校验与离线更新前校验并按顺序去重，显式拒绝本地路径与非法 scheme）；不新增 `CANTO_NETWORK_CN_IP_*` 环境变量覆盖。
   - 留空或省略时使用内置有序三源回退：`https://testingcf.jsdelivr.net/gh/juewuy/ShellCrash@master/bin/geodata/china_ip_list.txt` → `https://fastly.jsdelivr.net/gh/juewuy/ShellCrash@master/bin/geodata/china_ip_list.txt` → `https://raw.githubusercontent.com/juewuy/ShellCrash/master/bin/geodata/china_ip_list.txt`；显式配置 `cn_ip_urls` 时严格按配置顺序回退，不静默回退至内置地址。
   - 每次**刷新**均按顺序从首选开始尝试，单候选 URL 超时 `15s`；前序候选失败或解析失败自动切至下一个，记录实际命中的 `active_source_url` 并在 `last_reason` 与日志中附带回退摘要；所有候选均失败时聚合失败原因，保留当前 `@cnip`、`cn_ip.txt` 与元数据。
   - 离线或本机自维护场景沿用 `work_dir/cn_ip.txt` + `cn_ip_refresh_interval_secs = 0` + `SIGHUP`，不在 `cn_ip_urls` 中混入本地文件路径。
   - 下载通道与 [ADR 0027](0027-gateway-control-socket-and-source-refresh.md) 对齐，统一复用 `HttpFetcher::default()`（遵循系统 `HTTP_PROXY` / `HTTPS_PROXY` 环境变量），不新增专用代理或 `SO_MARK` 通道配置。

2. **CIDR 语义规范化、安全守卫与无变化零写盘**：
   - 将有效条目解析为 IPv4 `(network_u32, prefix_len)`，归零非规范主机位并打印告警，严格拒绝 `prefix == 0`（防止 `0.0.0.0/0` 误将全部 IPv4 绕过）；保留「至少 1 条有效 IPv4 CIDR + 2 MiB 大小上限」，不设硬编码最小条数下限（兼容自定义小列表与 `netns` 集成测试）。
   - 按规范序排序、去重，并在 Rust 侧合并重叠与相邻 IPv4 区间，使新旧集合比对完全顺序无关、拆分/合并无关。
   - 仅当规范化后的 CIDR 集合相对当前运行态确有变化时才更新 nft，并以每行一条规范化 CIDR 原子写入 `work_dir/cn_ip.txt`；未变化时完全跳过写盘（消除 OpenWrt 等闪存设备的无效磨损）。

3. **HTTP 条件请求、低频元数据与 `SIGHUP` 防漂移**：
   - 复用 `HttpFetcher::fetch_conditional`（`ETag` / `If-None-Match` 与 `Last-Modified` / `If-Modified-Since`），在 `work_dir/cn_ip.meta.json` 持久化低频元数据：`source_url`、`etag`、`last_modified`、`updated_at`、`cidr_count` 与 `content_hash`（纯 Rust 确定性 64-bit FNV-1a 十六进制，零新增 crate 依赖）。
   - 仅当本地 `cn_ip.txt` 有效、`meta.source_url == candidate_url` 且当前已加载规范化列表的 `content_hash == meta.content_hash` 时才携带条件请求头：既避免将某镜像的 `ETag` 错发给其他镜像，也保证离线 `canto config update-cn-ip` + `SIGHUP` 保留 `ETag`，而手工编辑 `cn_ip.txt` + `SIGHUP` 自动忽略过时 `ETag` 且 `SIGHUP` 自身零写盘。
   - `304 Not Modified`、CIDR 集合未变化（且元数据未变）与失败重试期间零闪存写入；仅在 `cn_ip.txt` 内容更新或校验头/`source_url` 变更时原子写入 `cn_ip.meta.json`。

4. **沿用单事务整表原子替换 nftables**：
   - 运行期**刷新**继续沿用单次 `nft -f -` 整表原子替换（`add table` + `delete table` + 重建），不改为单事务 `flush set inet canto cnip` + `add element`。
   - `table inet canto` 中 `@cnip` 占约 99% 元素量（约 4,507 条 vs 其余集合合计不足 20 条）；整表替换已无规则空窗并在 OpenWrt 24.10（`nftables 1.0.8` / 内核 6.6）与 CI `netns` 验证通过，同时规避 `flags interval; auto-merge` 在单批 `flush set` + `add element` 下的历史兼容性风险，并能自愈表被外部误删的情况。

5. **控制面、CLI 与 `SIGHUP` 分工**：
   - 复用 `work_dir/canto.sock` 与 `GatewayControlHandle`（为**大陆 IP 列表**维护独立于**源配置**的单飞锁），新增 `canto refresh cn-ip [--force]`（UDS 读超时 `120s`）；`--force` 跳过条件请求头，但规范化集合未变仍跳过 nft 与写盘。`applied` / `not_modified` / `unchanged` 均返回退出码 `0` 并清晰输出状态、生效 CIDR 数量与来源 URL；`failed` 返回非零退出码并保留现网状态。
   - **网关**未运行，或当前未启用网络接管（`network.enabled = false` / `--no-network`）或 `bypass_cn = false` 时，`canto refresh cn-ip` 经 UDS 返回明确错误并退出非零，不写盘。
   - `SIGHUP` 保持「仅从磁盘重载 `work_dir/cn_ip.txt`、不发网络请求、不重启 `sing-box`」，以独立 `RefreshTrigger::Sighup` 更新内存观测（生效记 `Applied`、未变记 `Unchanged` 并跳过 nft、缺失/非法记 `Failed` 并保留当前 `@cnip`），不重置上游周期定时与退避状态。
   - `canto config update-cn-ip [--force]` 保持离线落盘定位（复用多源回退、规范化、条件请求、无变化零写盘并更新 `cn_ip.meta.json`），不隐式调用运行中的**网关**；`applied` / `not_modified` / `unchanged` 均返回 `0` 并区分提示输出。

6. **封顶退避、重启超期衔接与统一观测契约**：
   - 泛化复用 `#87` 的退避调度器：周期**刷新**失败启用内置封顶阶梯 `5m → 15m → 1h → 4h`（单步不超过 `cn_ip_refresh_interval_secs`）；手动失败仅更新观测不切入退避；任一次自动或手动成功即清零退避并重置正常周期。
   - 启动时本地 `cn_ip.txt` 有效则立即使用并启动（绝不阻塞开机）；若 `cn_ip_refresh_interval_secs > 0`，按 `meta.updated_at`（当 `content_hash` 匹配本地列表时，否则回退 `cn_ip.txt` 文件 `mtime`）计算剩余周期：未超期按剩余时间调度；已超期或不足 30 秒则施加 `min(30s, interval)` 启动缓冲延迟后再后台补刷，避开 `local = true` 下与 `sing-box` 冷启动的端口竞态（同时坚持 `304` 零写盘，重启后超期最多发一次轻量 `304` 校验并重置内存周期）。
   - `GatewayStatusSnapshot` 始终包含非空 `cn_ip: CnIpObservabilitySnapshot`（含 `enabled`、`cidr_count`、已配置来源列表、`active_source_url`、`in_flight`、最近尝试/触发方式/成功/应用时间、最近结果与原因、连续失败次数、调度模式、下次计划时间）；`canto status` 在线经 UDS 展示，离线展示 `cn_ip.txt` 条数与 `cn_ip.meta.json`（不发起网络请求），为 `#90` 网关管理页面提供稳定非空契约。

## 备选方案

- **单事务 `flush set inet canto cnip` + `add element`**：默认 7 天刷新一次收益极低，却引入 `flags interval; auto-merge` 跨内核/nft 版本兼容性风险且无法自愈外部误删表。
- **新增专用代理字段或自动回退本机 `mixed-in`**：引入第二套 HTTP 通道配置，与 [ADR 0027](0027-gateway-control-socket-and-source-refresh.md) 不一致；国内可达镜像与自定义 `cn_ip_urls` / 环境变量已覆盖受限网络需求。
- **仅排序去重不做区间合并，或设硬编码最小条数下限**：无法消除上游相邻网段拆分/合并导致的无效更新；硬编码下限会破坏自定义小列表与 `netns` 集成测试。
- **`SIGHUP` 删除 `cn_ip.meta.json` 或 `304` 时刷新磁盘时间戳**：前者破坏离线 `config update-cn-ip` + `SIGHUP` 的 `ETag` 并产生额外写盘；后者违背 `304` 零写盘原则。
- **启动超期 `0ms` 立刻补刷，或每次重启重置 7 天倒计时**：前者在 `local = true` 下会撞上 `sing-box` 冷启动端口未就绪直接打入退避；后者导致短周期重启设备长期无法更新列表。
- **`canto config update-cn-ip` 隐式通知运行中网关，或禁用态省略 `cn_ip` 字段**：前者模糊离线落盘与在线控制（`canto refresh cn-ip`）的职责边界；后者会迫使 `#90` 管理页处理可空对象分支。

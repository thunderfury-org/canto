---
status: accepted
---

# sing-box 二进制下载、强制 SHA256 校验、安全更新与自动回滚契约

修正 [docs/DESIGN.md](../DESIGN.md) 第 8.4 节「不下载 sing-box」边界，并扩展 [ADR 0018](0018-studio-compiles-for-sing-box-1-14.md)、[ADR 0026](0026-unified-tproxy-and-openwrt-gateway-boundary.md)、[ADR 0027](0027-gateway-control-socket-and-source-refresh.md) 与 [ADR 0028](0028-cn-ip-list-refresh-and-source-governance.md)：为**网关**消费端确立 **sing-box 二进制** 的托管边界、发布源与校验规则、版本与架构匹配策略、在线两阶段安全**二进制更新**、短时健康观察窗口自动回滚及 `#90` 控制面观测契约。

## 背景

此前 canto 仅在启动时通过 `sing-box version` 检查 `[singbox].binary` 是否可执行，不负责下载或更新 **sing-box 二进制**，也不校验 `1.14+` 版本下限；[ProcessSupervisor](../../src/supervisor/process.rs) 在重启后拿到 PID 即视为成功，子进程短时崩溃会直接退出 `canto run` 并拆除 `NetworkGuard`。在 OpenWrt 等长期运行的家庭网关设备上，手工下载正确架构的静态二进制、验证完整性并在不断网前提下安全升级回滚成本高且易出错；同时 `#90` 网关 Web 管理页面也需要通过既有 `GatewayControlHandle` 统一观测和触发 **sing-box 二进制** 的安全更新。

## 决定

1. **放开边界、术语收口与路径所有权**：
   - 正式调整「不下载 sing-box」边界（`docs/DESIGN.md`、`docs/openwrt-gateway.md` 与 `docs/linux-test-gateway.md` 随代码实现同步更新）；术语统一为 **sing-box 二进制**（避免与 Linux 内核混淆）与 **二进制更新**（与仅更新**源配置**或**大陆 IP 列表**的**刷新**区隔）。
   - 采用「显式路径原地原子托管 + 裸名回落 `work_dir/bin/sing-box`」所有权模型：
     - 当 `[singbox].binary` 包含路径分隔符（如 `/usr/bin/sing-box`、`/opt/sing-box`）时，直接以该路径为安装与原地原子替换目标，兼容既有 `canto.toml` 并支持将大体积二进制放置在独立大容量分区；
     - 当 `[singbox].binary` 为裸命令名（默认 `"sing-box"`）时，托管路径固定为 `work_dir/bin/sing-box`；运行时优先使用已存在的 `work_dir/bin/sing-box`，不存在时再回退 `$PATH`（`canto status` 明确区分当前生效外部路径与托管路径）。

2. **配置结构与触发矩阵**：
   - 在 `[singbox]` 下新增带 `#[serde(default)]` 的嵌套子表 `[singbox.update]`（向后兼容既有配置），一期**不新增** `[singbox.update]` 的 `CANTO_*` 环境变量（既有 `CANTO_SINGBOX_BINARY` 自动生效）：
     - `version = "1.14"`：支持 `"1.14"`（默认，追踪 `1.14.x` 最新正式版）、`"latest"`（任意 `>= 1.14.0` 最新正式版）或精确版本（如 `"1.14.9"`、`"v1.14.9"`，仅在显式指定精确 prerelease 标签如 `"1.15.0-beta.6"` 时允许预发布版）。
     - `auto_download = false`：`canto run` 启动时（纯服务端 Web Studio 模式不触发）仅当目标二进制缺失时在准备配置与加载 nftables 之前自动引导下载，下载失败报错退出且不修改防火墙；已存在但旧版或校验失败绝不静默自动升级。
     - `keep_backup = false`：默认在健康观察窗口通过后自动清理 `<binary>.prev` 以节省 OpenWrt 闪存；设为 `true` 时长期保留一份上一版本备份以支持手动回滚。
     - `target`（可选）：留空自动探测；显式指定时直接对应官方压缩包后缀（如 `"linux-amd64-musl"`、`"linux-armv7"`）。
     - `download_mirrors = []`（可选）：有序下载镜像前缀列表，仅允许 `http://` / `https://`。
     - `api_base_url`（可选）：留空默认 `https://api.github.com`，仅允许 `http://` / `https://`，用于受限网络下自建 GitHub Releases API 反向代理。
   - **触发边界**：一期支持手动离线安装、手动在线安全更新（经 `work_dir/canto.sock`）、可选启动缺失引导（默认关闭）；**不做**后台定时自动升级，也**不做**后台定时轮询检查（避免高权限二进制静默变更、闪存磨损与 GitHub 匿名 API 限流）。

3. **版本契约与存量守卫**：
   - 与 [ADR 0018](0018-studio-compiles-for-sing-box-1-14.md) 对齐，canto 下载或切换的 **sing-box 二进制** 硬性要求 `>= 1.14.0`，拒绝任何 `< 1.14.0` 目标。
   - 解析 `"1.14"` 频道时通过 `/repos/SagerNet/sing-box/releases?per_page=100`（设有限分页上限）过滤 `!draft && !prerelease` 的最高 `1.14.x` 版本，避免上游 `1.15.0-beta.*` 预发布或 `1.15.0` 正式版干扰默认稳定频道；`"latest"` 走 `/releases/latest`；精确版本走 `/releases/tags/v<ver>`。
   - 对宿主机已有的存量二进制：`canto run` 与 `canto status` 解析 `sing-box version` 首行，若 `< 1.14.0` 或非常规版本串仅打印明确告警（不硬阻断启动，最终兼容性交由 `sing-box check` 裁决，兼容自编译 `dev` 版本与测试桩脚本）。

4. **发布源、平台变体与强制 SHA256 安全边界**：
   - 默认仅使用官方 GitHub（沿用系统 `HTTP_PROXY` / `HTTPS_PROXY`，与 [ADR 0027](0027-gateway-control-socket-and-source-refresh.md)/[0028](0028-cn-ip-list-refresh-and-source-governance.md) 一致），**不内置硬编码第三方 GitHub 代理域名**（高权限可执行文件不引入不受控供应链依赖）。
   - 配置 `download_mirrors` 时按配置顺序依次尝试 `<mirror>/<browser_download_url>`，全部镜像失败后兜底尝试一次官方原始 `browser_download_url`。
   - `SagerNet/sing-box` 官方 Release 无独立 `checksums.txt`，但 GitHub Releases API 为所有 1.14+ 资产提供原生 `assets[].digest`（`sha256:<hex>`）。下载全链路**强制校验 SHA256**，缺摘要或校验不匹配一律拒绝解压与替换，一期不提供跳过校验开关或无校验直链下载模式。
   - **平台变体匹配**：Linux 下自动识别 CPU 架构并优先选择官方 `-musl` 全静态变体（`amd64`、`arm64`、`386`、`armv7`、`mipsle-softfloat`、`riscv64`、`loong64`，经查证采用 `with_musl` + `-static` 编译，单文件内建 `with_naive_outbound` 无外部 `.so`，通吃 glibc Linux 与 OpenWrt musl）；无 `-musl` 变体的架构自动回退纯 Go 无后缀单二进制（`armv5`/`armv6`/`mips-softfloat`/`mips64-softfloat`/`mips64le`/`ppc64le`/`s390x`）；同时兼容 macOS 开发机（`darwin-amd64` / `darwin-arm64`）。

5. **闪存友好的流式下载、Tar 安全解压与同版本幂等**：
   - 目标解析版本与本地已安装版本一致且未传 `--force` 时，直接返回 `up_to_date`（退出码 `0`），零下载、零写盘、不重启 `sing-box`。
   - 启用 `reqwest` `stream` 特性将 `.tar.gz` 流式写入 `std::env::temp_dir()`（OpenWrt 默认 `/tmp` tmpfs，支持 `TMPDIR` 覆盖，硬上限 `128 MiB`）并同步计算 SHA256；**仅在完整 SHA256 校验通过后**才调用 `flate2` + `tar` 解压，防止未校验字节进入解压器。
   - Tar 解压严格白名单仅提取唯一普通文件条目 `sing-box`（`EntryType::Regular`，允许官方归档自带的单层顶层目录与可选单个 `LICENSE` 条目且跳过不落盘；拒绝路径穿越 `..`、软硬链接、额外条目与重复条目，解压上限 `256 MiB`），直接流式写入目标二进制同目录的 `<binary>.next`（初始权限 `0600`，`sync_all` 后设为 `0755`），确保最终 `fs::rename` 严格同文件系统不触发 `EXDEV`；全程使用 RAII guard 在任何错误或中断时自动清理临时压缩包与 `.next`。
   - 离线 `install` 若检测到 `[singbox].config_path` 已存在则默认执行 `<staging> check -c <config_path>`（允许 `--skip-config-check` 跳过）；首次装机尚无配置文件时仅校验 `<staging> version`。

6. **两阶段在线安全切换、10s 健康窗口、自动回滚与 CLI / 控制面契约**：
   - 新增独立顶层命令族 `canto singbox`（严格分离在线控制与离线写盘，不静默降级）：
     - `canto singbox check [--version <spec>]`：纯只读查本地版本与上游目标版本，零写盘。
     - `canto singbox install [--version <spec>] [--force] [--skip-config-check]`：离线下载校验安装；探测到运行中 `canto.sock` 立即拒绝并提示改用 `update`。
     - `canto singbox update [--version <spec>] [--force]`：经 `canto.sock` 在线触发安全更新；网关未运行时报错并提示改用 `install`。
     - `canto singbox rollback [--offline]`：切回 `<binary>.prev`（需备份存在）；默认在线经 UDS 安全回滚并走健康窗口，停机应急时显式加 `--offline`。成功回滚后清理被回滚的旧目标，避免循环回滚至故障版本。
   - **两阶段在线执行**：在线 `update` 在独立异步任务中完成 Release 查询、流式下载、SHA256 校验、解压与 `<staging> version`/`check` 预检，期间原 `sing-box` 照常运行并受 `child.wait()` 监督、`canto status` 毫秒级响应且 `SIGINT`/`SIGTERM` 可即时取消下载并清理临时文件；staging 就绪后再在主监督循环串行执行「`<binary>` → `<binary>.prev` 备份、`<binary>.next` → `<binary>` 原子替换、仅重启 `sing-box`（不拆 nftables）、进入内置 `10s` 健康观察窗口」，消除与 `source` 刷新的竞态。
   - **自动回滚与 fail-closed**：若新二进制 `spawn` 失败或在 `10s` 健康窗口内异常退出（排除主动 `SIGINT`/`SIGTERM`），立即还原 `<binary>.prev` 并重启 last-good（不拆 nftables），向调用方返回明确的失败与已回滚结果；若回滚重启也失败，则按不可恢复故障退出监督器，交由 `NetworkGuard` 清理规则与 systemd/procd 介入。
   - **单飞、超时与 `#90` 观测契约**：`GatewayControlHandle` 为 **二进制更新** 建立独立单飞槽，并发重复触发直接返回 `Conflict`（避免不同 `--version` 参数语义混淆）；UDS 在线更新读超时 `300s`（下载侧连接超时 `15s`、单次读超时 `30s`、下载总超时 `240s`）。`GatewayStatusSnapshot` 始终包含非空 `sing_box: SingBoxObservabilitySnapshot`（含 `binary_path`、`managed`、`installed_version`、`version_spec`、`asset_target`、`keep_backup`、`has_backup`、`backup_version`、`in_flight`、最近操作时间/类型/目标版本/结果/原因）；低频元数据 `work_dir/sing-box.meta.json` 仅在实际安装/更新/回滚变更二进制时原子写入，检查、幂等与失败期间零闪存写入；`canto status` 在线经 UDS 展示、离线展示本地版本与元数据，均不请求 GitHub API。

## 备选方案

- **沿用 `canto refresh` 承载二进制升级或允许在线/离线静默降级**：混淆「更新可执行文件」与「刷新配置/列表」的领域边界，且离线覆写正在运行网关的二进制会与监督器产生竞态。
- **默认追踪 `latest` 而非 `"1.14"` 稳定系列**：`sing-box` 跨 minor 版本历史上频繁变更配置结构，且上游 `1.15` 已进入 beta，默认追踪 `latest` 容易在无预期情况下跨大版本破坏配置兼容。
- **内置第三方 `ghproxy`/`ghfast` 镜像域名或允许无 SHA256 校验安装**：与纯文本 `cn_ip.txt` 不同，`sing-box` 以高权限（`CAP_NET_ADMIN` / root）运行，硬编码第三方代理域名既易失效又引入可执行文件供应链风险。
- **在 Linux 上优先使用无后缀包而非 `-musl` 变体**：`amd64`/`arm64` 无后缀包为 `purego` 变体并依赖外部 glibc `libcronet.so`，在 OpenWrt musl 环境下无法独立提供完整特性，而官方 `-musl` 变体为全静态单文件且通吃 glibc 与 musl。
- **默认长期保留 `<binary>.prev` 或在后台静默定时升级**：单份静态二进制解压后约 60–90 MiB，常驻双份对 OpenWrt 闪存压力大；后台无人值守自动替换代理二进制的断网风险远高于配置刷新。
- **将 30 MiB 下载直接放在监督器 `on_tick` 内同步 `await`**：会阻塞 `child.wait()` 崩溃感知与其他刷新控制指令，且无法在慢网下载期间维持现网健康监督。

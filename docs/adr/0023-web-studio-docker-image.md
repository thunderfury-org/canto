---
status: accepted
---

# Web Studio 纯服务端 Docker 镜像与 `network.enabled` 默认禁用

延续 [ADR 0003](0003-replace-shellcrash-on-test-linux.md) 与 [ADR 0012](0012-web-studio-producer-coexistence.md)，并修正 ADR 0012 中未改动既有默认开关的兼容性约定：正式发布面向 **Web Studio** 纯服务端的 Docker 容器镜像（`ghcr.io/thunderfury-org/canto`），同时将 `[network].enabled` 的全局默认值改为 `false`。

## 背景

1. **网关与容器的边界**：ADR 0003 已明确容器不作为生产透明代理**网关**交付；而 ADR 0012 引入了无需 root 与网络特权的纯服务端模式（`[network].enabled = false` 且 `[web].enabled = true`），天然适合以轻量容器部署在云 VPS 或家庭服务器。
2. **默认开关冲突**：此前 `NetworkSettings::default().enabled` 为 `true`。当用户在无配置或仅编写 `[web]` 节的精简 `canto.toml` 下启动 `canto` 时，程序会默认尝试执行网关逻辑并失败；若仅在容器内硬编码覆盖，宿主机与容器的配置语义又会分裂。
3. **在线编译校验依赖**：[ADR 0018](0018-studio-compiles-for-sing-box-1-14.md) 与 [ADR 0021](0021-studio-sing-box-1-14-strict-contract.md) 要求 **Web Studio** 的配置编译面向 `sing-box 1.14`，预览与校验接口会调用 `PATH` 中的 `sing-box check`。

## 决定

1. **Docker 镜像定位为 Web Studio 纯服务端**：
   - 基于 Alpine + musl 静态编译产出多架构镜像（`linux/amd64` 与 `linux/arm64`），以非 root 用户（`1000:1000`）运行，不包含 `nftables`、`iproute2` 等网关劫持组件。
   - 镜像预置 `/etc/canto/canto.toml`（`network.enabled = false`、`web.enabled = true`、`work_dir = "/data"`、`listen = "0.0.0.0:5800"`），通过 `/data` 持久化状态并暴露 `5800` 端口。
2. **内置固定版本 `sing-box 1.14` 静态二进制仅用于校验**：
   - 镜像中打包 `sing-box` 1.14.x（如 `1.14.9`）以便 Web Studio 开箱提供在线 `sing-box check` 能力；容器默认不托管或运行 `sing-box` 代理进程。
3. **`[network].enabled` 全局默认改为 `false` 并支持环境变量覆盖**：
   - `NetworkSettings::default().enabled` 与 Serde 缺省值改为 `false`；宿主机作为**网关**使用时，必须在 `canto.toml` 中显式设置 `[network].enabled = true`。
   - `Settings::load` 原生支持 `CANTO_*` 环境变量覆盖（`CANTO_ADMIN_TOKEN`、`CANTO_WEB_ENABLED`、`CANTO_NETWORK_ENABLED`、`CANTO_WEB_LISTEN`、`CANTO_PUBLIC_URL`、`CANTO_WORK_DIR` 等），便于容器化与无文件启动。
4. **CI 发布规则**：
   - Pull Request 阶段不构建 Docker 镜像；`push` 到 `main` 时构建并推送 `edge` 与 `sha-<short>`；推送 `v*` 正式标签时构建并推送对应语义化版本标签与 `latest`。

## 备选方案

- **在容器内附带 `nftables` / `iproute2` 做全功能网关镜像**：违背 ADR 0003 边界、显著增大镜像体积并鼓励以特权容器代替宿主机网关。
- **不在镜像中内置 `sing-box`**：虽然可省去约 15MB 体积，但会导致 Web Studio 预览与编译校验始终显示 `available: false`，削弱模板排错体验。
- **仅在容器入口脚本中处理环境变量与 `network.enabled = false`**：会导致精简挂载不含 `[network]` 节的 `canto.toml` 时在启动阶段意外进入网关路径。

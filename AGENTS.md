# Repository Guidelines

canto 是基于 Rust (Edition 2024) 的 sing-box 透明代理网关与内置 Web Studio（Svelte 5 + Vite + Tailwind 4）配置编排工具。

## Navigation

- **领域术语**：[CONTEXT.md](CONTEXT.md)（所有命名与文案严格对齐 Glossary，避免 `_Avoid_` 同义词）。
- **编码与审阅规范**：[CODING_STANDARDS.md](CODING_STANDARDS.md)（Rust / Web Studio 架构边界、判断型规范与 Git/PR 约定）。
- **架构与网络文档**：[DESIGN.md](docs/DESIGN.md)（v1 网关行为）；修改数据包劫持路径或大陆 IP 绕过前先读 [INBOUND.md](docs/INBOUND.md)；修改网关启动时序、`canto status`/`refresh` 契约、nftables 规则或信号清理前同步核对 [netns-check.sh](scripts/netns-check.sh)（非 root 开发机可用 [netns-in-docker.sh](scripts/netns-in-docker.sh) 本地实跑）；按模块查阅 [ADR 索引](docs/adr/README.md)。
- **Agent 协作约定**：[Issue Tracker](docs/agents/issue-tracker.md)（查 GitHub Issue 必须用 `--json ... --jq`，禁用 `--comments`）、[Triage Labels](docs/agents/triage-labels.md)、[Domain Docs](docs/agents/domain.md)。

## Verification

全量本地检查直接运行 [verify.sh](scripts/verify.sh)（按 fail-fast 顺序与 [CI 工作流](.github/workflows/ci.yml) 对齐，覆盖脚本语法、[文件行数检查](scripts/check-file-lines.sh)、`rustfmt`、`clippy -D warnings`、Rust 全量测试与 `npm --prefix web run verify`）；提交钩子见 [pre-commit](scripts/pre-commit)。修改既有大文件前先确认行数上限，逼近上限时优先拆分子模块或纯函数；前端每个切片完成后及时运行 `npm --prefix web run check`。

- **格式化陷阱**：始终使用 `npm --prefix web run format`；直接使用 `npx --prefix web prettier "src/..."` 会因相对路径 glob 从仓库根目录解析而漏匹配。

## Branch Rule

所有变更从最新 `main` 切出 `dev/<feature-description>` 分支开发，通过 Pull Request 合并，不在 `main` 直接修改或提交。

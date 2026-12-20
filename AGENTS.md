# Repository Guidelines

canto 是基于 Rust (Edition 2024) 的 sing-box 透明代理网关与内置 Web Studio（Svelte 5 + Vite + Tailwind 4）配置编排工具。

## Navigation

- **领域术语**：[CONTEXT.md](CONTEXT.md)（所有命名与文案严格对齐 Glossary，避免 `_Avoid_` 同义词）。
- **编码与审阅规范**：[CODING_STANDARDS.md](CODING_STANDARDS.md)（Rust / Web Studio 架构边界、判断型规范与 Git/PR 约定）。
- **架构与网络文档**：[DESIGN.md](docs/DESIGN.md)（v1 网关行为）；修改数据包劫持路径或大陆 IP 绕过前先读 [INBOUND.md](docs/INBOUND.md)；按模块查阅 [ADR 索引](docs/adr/README.md)。
- **Agent 协作约定**：[Issue Tracker](docs/agents/issue-tracker.md)（查 GitHub Issue 必须用 `--json ... --jq`，禁用 `--comments`）、[Triage Labels](docs/agents/triage-labels.md)、[Domain Docs](docs/agents/domain.md)。

## Verification

构建、测试与格式化检查以 [Cargo.toml](Cargo.toml)、[web/package.json](web/package.json)（含 `npm --prefix web run verify`）、[CI 工作流](.github/workflows/ci.yml)、[文件行数检查](scripts/check-file-lines.sh) 与 [pre-commit](scripts/pre-commit) 为准；修改完成或提交前对齐其中任务跑全量检查。修改既有大文件前先确认行数上限，逼近上限时优先拆分子模块或纯函数；前端每个切片完成后及时运行 `npm --prefix web run check`。

- **格式化陷阱**：始终使用 `npm --prefix web run format`；直接使用 `npx --prefix web prettier "src/..."` 会因相对路径 glob 从仓库根目录解析而漏匹配。

## Branch Rule

所有变更从最新 `main` 切出 `dev/<feature-description>` 分支开发，通过 Pull Request 合并，不在 `main` 直接修改或提交。

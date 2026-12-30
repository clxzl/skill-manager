# Skill Manager

[中文](README.md) | [English](README.en.md)

统一管理本机 AI Agent Skill 的跨平台桌面工具（支持 Windows 与 Linux）：中央库是唯一真实副本，各 Agent 目录通过链接引用；内置 Git 同步，可与 GitHub、Gitee 等远端仓库双向同步。

基于 Tauri 2 + React 19 + TypeScript + Rust。

## 功能

- **中央技能库**：默认位于 `~/.agents/skills`，扫描每个技能的 `SKILL.md` 名称与描述，展示文件数、体积和修改时间。
- **多 Agent 链接管理**：支持 Claude Code、Codex、Qoder、Qoder CN、Cursor、Zcode、DeepSeek Harness、Workbuddy、Workbuddy AI、Trae、Trae CN、OpenCode（仅显示本机已安装的 Agent）。
- **分类与收藏**：点击技能卡片的星标收藏，点击分类名称新建、更改或清空分类。可组合使用分类、收藏和名称搜索。设置按中央库保存在本机，归档和恢复后保留。
- **项目级作用域**：在「项目」页登记项目并设置类型标签；技能适用范围可设为全局、按项目类型或指定项目。项目级技能只在匹配项目的 `.claude/skills` 等目录建立链接，自动移除全局链接；链接会写入项目本地的 `.git/info/exclude`，不会污染仓库。
- **安装状态**：区分已链接、独立副本、源目录和未安装。
- **安全操作**：一键创建链接、把独立副本替换为中央库链接、合并多份副本；覆盖和删除前均有确认。
- **归档与恢复**：归档时移除对应的 Agent 链接，可逐个勾选要移到系统回收站的独立副本。中央库中的目录链接只归档链接本身。可从归档页恢复技能。
- **从仓库安装**：支持 `技能名@owner/repo`、`owner/repo`、`https://github.com/owner/repo` 和 `file://` 地址；自动识别仓库根目录的 `SKILL.md` 或 `skills/*/SKILL.md`，浅克隆安装且不复制 `.git`。
- **Git 同步**：提交本地变更、拉取远端并 rebase、再推送；冲突时中止本次同步并列出冲突文件，交给用户处理，从不强制推送。
- **自动同步**：在设置中开启后按 5/10/30/60 分钟间隔后台同步（默认关闭），窗口隐藏到托盘后仍按时运行。
- **在线升级**：启动时及之后每 10 分钟静默检查 GitHub Releases，发现新版本会在后台自动下载，下载完成后提醒重启安装（支持 Windows 与 Linux AppImage；`.deb` 安装包可在「设置 › 软件更新」前往 Releases 下载新版）。
- **凭据安全**：访问令牌只写入系统凭据管理器（Windows 凭据管理器 / Linux Secret Service 密钥环），不保存到配置文件，也不会出现在日志中；Linux 下内置受控 Git 凭据助手，无需额外安装 GCM。
- **OAuth 登录**：在「设置 › OAuth 登录」配置 OAuth 应用凭据后，可使用 GitHub Device Flow 或 Gitee 授权码流程登录；支持查看账号状态、刷新 Gitee 令牌和退出登录，OAuth 令牌同时用于 Git 同步与技能市场。

## 下载安装

前往 [Releases](https://github.com/clxzl/skill-manager/releases/latest) 下载对应平台安装包：

**Windows x64**

- `Skill-Manager_<version>_x64-setup.exe`（NSIS，推荐）
- `Skill-Manager_<version>_x64_en-US.msi`

系统要求：Windows 10/11 x64；Windows 10 需已安装 WebView2 Runtime。安装包未做代码签名，首次运行可能触发 SmartScreen 提示。

**Linux x64**

- `Skill-Manager_<version>_amd64.AppImage`（推荐，支持应用内在线升级）
- `Skill-Manager_<version>_amd64.deb`（Debian / Ubuntu）

系统要求：64 位 Linux（glibc 2.35+，如 Ubuntu 22.04+），桌面环境需提供 Secret Service 密钥环（如 GNOME Keyring / KWallet）以安全保存 HTTPS 令牌与 OAuth 登录状态。

## 快速上手

1. **确认中央库**：首次启动默认使用 `~/.agents/skills`，可在「设置」中改为其他绝对路径。
2. **添加技能**：把已有技能文件夹复制进中央库，或点击「添加技能」从 Git 仓库安装。
3. **建立链接**：在「目标 Agent」页为技能勾选 Agent；若该 Agent 下已有同名真实目录，可将其替换为链接。
4. **开启同步**：在「同步」页填写远端仓库地址、用户名和访问令牌，连接后点击「立即同步」；需要后台自动同步时在「设置 › 同步」中打开。

### 从仓库添加技能

在「添加技能」中输入以下任一形式：

```text
ponytail@DietrichGebert/ponytail   # 只安装仓库中的 ponytail 技能
DietrichGebert/ponytail            # 安装仓库内全部技能
https://github.com/DietrichGebert/ponytail
```

仓库根目录有 `SKILL.md` 时按仓库名安装；存在 `skills/<name>/SKILL.md` 时安装其中所有技能。也可点击「选择本地文件夹…」直接导入本地目录。

### Git 同步行为

- 连接时支持 `https://`、`ssh://`、`git@host:path`、`file://` 地址；令牌仅适用于 HTTPS 地址。
- 同步流程：`git add -A` → 提交（`sync: 首次推送 N 个技能` / `sync: 更新 N 个技能`）→ `fetch` → `rebase origin/<branch>` → `push`。
- 发生冲突时执行 `rebase --abort`，本次不推送，并提示冲突文件；请在外部 Git 工具中解决后重试。
- 远端已有历史、本地为空仓库时，会自动采用远端分支历史，不会覆盖远端。
- 自动同步复用同一流程，按固定间隔触发；冲突时同样停止并提醒，不会强推。

## 开发

环境要求：

- Node.js 20+ 与 pnpm
- Rust stable（edition 2024）
- Git（同步功能运行时依赖）
- Windows：WebView2 Runtime
- Linux（Ubuntu / Debian）：`libwebkit2gtk-4.1-dev`、`build-essential`、`libxdo-dev`、`libssl-dev`、`libayatana-appindicator3-dev`、`librsvg2-dev`、`patchelf`、`xdg-utils`

```bash
pnpm install
pnpm tauri dev          # 开发模式
pnpm tauri build        # 构建安装包

pnpm typecheck          # TypeScript 类型检查
pnpm test               # 前端自检脚本
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
```

`pnpm tauri build` 首次运行会自动下载 NSIS/WiX 打包工具。

### Pull Request 自动合并

- 向 `main` 提交 PR 后会自动运行 `CI` 工作流（Frontend、Rust 两组检查）。
- 检查通过且 PR 非草稿、与 `main` 无冲突时，`Auto Merge` 工作流会以 squash 方式自动合并，提交标题统一为 `sync: <PR 标题>`；合并成功后若涉及应用代码，会继续触发 `Auto Release` 自动发版（见下一节）。
- 给 PR 添加 `hold` 标签可暂停自动合并。
- 修改 `.github/**`、`market-template/.github/**`、`src-tauri/tauri.conf.json`、`src-tauri/tauri.updater.conf.json` 的 PR 需要维护者人工合并。
- 存在冲突或合并失败时会评论提示，请 rebase 后重新推送，CI 会重新运行。

### 发布新版本与在线升级

1. 合并到 `main` 且涉及应用代码（`src/**`、`src-tauri/**`、`package.json` 等）时，`Auto Release` 工作流会自动把 patch 版本号加 1，更新 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock` 和 `src-tauri/tauri.conf.json`，提交 `sync: 版本升至 <版本>` 并打 `v<版本>` 标签，随后调用 `Release` 工作流构建并发布。
2. 仅文档或工作流改动不会触发自动发版；提交信息以 `sync: 版本升至` 开头或包含 `[skip release]` 时也会跳过。
3. 也可以手动发布：按需更新上述版本号后提交并推送 `v*` 标签（例如 `git tag v0.3.0 && git push origin v0.3.0`），`Release` 工作流会并行构建 Windows（NSIS / MSI）与 Linux（AppImage / deb）安装包、签名并统一发布 Release，同时生成合并后的 `latest.json`。
4. 应用从 `https://github.com/clxzl/skill-manager/releases/latest/download/latest.json` 检查更新，安装包签名使用 `tauri.conf.json` 中的 `plugins.updater.pubkey` 校验。

首次使用自动发布前，需要在 GitHub 仓库的 Secrets 中配置：

- `TAURI_SIGNING_PRIVATE_KEY`：Tauri 升级签名私钥的内容（本机由 `pnpm tauri signer generate` 生成，例如 `~/.tauri/skill-manager.key`，请勿提交到仓库）。
- 如果私钥设置了口令，再配置 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。

本地调试或覆盖安装仍可直接执行 `pnpm tauri build`，不需要签名私钥；只有发布工作流会启用 `createUpdaterArtifacts`。

## 数据与安全

| 内容 | Windows | Linux |
| --- | --- | --- |
| 中央技能库 | `%USERPROFILE%\.agents\skills`（可配置） | `~/.agents/skills`（可配置） |
| 归档 | `%USERPROFILE%\.agents\archive` | `~/.agents/archive` |
| 应用配置 | `%APPDATA%\com.skillmanager.desktop\config.json` | `~/.config/com.skillmanager.desktop/config.json` |
| Git / OAuth 凭据 | Windows 凭据管理器 | 系统密钥环（Secret Service） |

- 文件系统、Git 和凭据操作全部在 Rust 侧完成，路径会 canonicalize 后校验；扫描不跟随符号链接。
- Windows 优先使用 junction 创建链接，Linux 使用符号链接；只链接单个技能，不覆盖已有真实目录。
- 删除链接只删除链接本身，不会删除中央库内容；删除技能会进入系统回收站。
- 推送前先拉取并 rebase；不执行 force push；令牌不落盘、不进日志。

## 已知限制

- 当前发布 Windows x64 与 Linux x64 安装包（暂未提供 macOS 构建）。
- 同步依赖本机安装的 Git；Windows 需配合 Git Credential Manager，Linux 需桌面环境已启动并解锁 Secret Service（如 GNOME Keyring / KWallet），也可使用 SSH 地址。
- Linux 下应用内在线升级仅支持 AppImage，`.deb` 安装需手动下载新版覆盖安装。
- 冲突只能由用户在外部 Git 工具中解决，应用不会自动合并。
- 自动同步按固定间隔运行，不做文件级实时监听。

## 目录结构

```text
src/                  React 前端（界面、状态与 invoke 封装）
src-tauri/src/        Rust 后端
  lib.rs              命令注册、配置与应用状态
  scan.rs             技能扫描、链接、归档与仓库安装
  sync.rs             Git 同步与凭据管理
src-tauri/icons/      应用图标
```

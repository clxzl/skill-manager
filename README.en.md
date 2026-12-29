# Skill Manager

[中文](README.md) | English

A desktop app for Windows and Linux that manages AI agent skills in one place. The central library is the single source of truth; each agent directory links to it. Built-in Git sync keeps the library in step with a remote repository such as GitHub or Gitee.

Built with Tauri 2, React 19, TypeScript, and Rust.

## Features

- **Central skill library**: stored at `~/.agents/skills` by default. Each skill's `SKILL.md` name and description are scanned and shown with file count, size, and modification time.
- **Multi-agent link management**: Claude Code, Codex, Qoder, Qoder CN, Cursor, Zcode, DeepSeek Harness, Workbuddy, Workbuddy AI, Trae, Trae CN, and OpenCode. Only agents present on the machine are listed.
- **Categories and favorites**. Star a skill on its card, or click its category to assign, change, or clear it. Combine the category and favorites filters with a name search. These preferences are saved locally for each library and survive archiving and restoring.
- **Per-agent status** distinguishes linked skills, independent copies, source directories, and missing skills.
- **Safe operations**: create links, replace an independent copy with a link to the central library, or merge copies. Overwrite and delete actions require confirmation.
- **Archive and restore**. Archiving removes managed agent links. Select individual agent copies to move them to the recycle bin. For linked library entries, only the link moves into the archive. Restore skills from the archive view.
- **Install from a repository**: accepts `skill@owner/repo`, `owner/repo`, `https://github.com/owner/repo`, and `file://` URLs. Detects either a root `SKILL.md` or `skills/*/SKILL.md`, installs from a shallow clone, and never copies `.git`.
- **Git sync**: commits local changes, fetches and rebases onto the remote branch, then pushes. On conflict, the sync stops and lists the conflicting files for manual resolution. Force push is never used.
- **Auto-sync**: optional background sync every 5/10/30/60 minutes (off by default), configured in Settings. Keeps running on schedule while the window is hidden to the tray.
- **In-app updates**: checks GitHub Releases silently at startup and every 10 minutes, downloads a new version in the background, and prompts you to restart when the download completes (supported on Windows and Linux AppImage; `.deb` installations link directly to Releases in **Settings › Software Update**).
- **Credential safety**: access tokens are written only to the OS credential store (Windows Credential Manager / Linux Secret Service keyring), never to the config file or logs. On Linux, Skill Manager uses a built-in Git credential helper backed by the keyring so no external GCM installation is required.
- **OAuth sign-in**: configure OAuth app credentials under **Settings › OAuth Sign-in**, then sign in with GitHub Device Flow or the Gitee authorization code flow. You can view account status, refresh the Gitee token, and sign out. OAuth tokens are shared by Git sync and the skill market.

## Download

Get the installer for your platform from [Releases](https://github.com/clxzl/skill-manager/releases/latest):

**Windows x64**

- `Skill-Manager_<version>_x64-setup.exe` (NSIS, recommended)
- `Skill-Manager_<version>_x64_en-US.msi`

Requirements: Windows 10/11 x64. Windows 10 requires the WebView2 Runtime. The installers are not code-signed, so SmartScreen may warn on first launch.

**Linux x64**

- `Skill-Manager_<version>_amd64.AppImage` (recommended, supports in-app updates)
- `Skill-Manager_<version>_amd64.deb` (Debian / Ubuntu)

Requirements: 64-bit Linux (glibc 2.35+, e.g. Ubuntu 22.04+) with a Freedesktop Secret Service keyring (such as GNOME Keyring or KWallet) for storing HTTPS tokens and OAuth sessions.

## Quick start

1. **Check the central library**: on first launch it defaults to `~/.agents/skills`; change it to any existing absolute path in Settings.
2. **Add skills**: copy existing skill folders into the central library, or click **Add skill** and install from a Git repository.
3. **Create links**: on the **Agents** page, select the agents that should see a skill. If an agent already has a real directory with the same name, replace it with a link.
4. **Turn on sync**: on the **Sync** page, enter the remote URL, username, and access token, connect, then click **Sync now**. Optionally enable auto-sync in **Settings › Sync**.

### Installing from a repository

Enter any of the following in the **Add skill** dialog:

```text
ponytail@DietrichGebert/ponytail   # install only the ponytail skill
DietrichGebert/ponytail            # install every skill in the repository
https://github.com/DietrichGebert/ponytail
```

A root `SKILL.md` is installed under the repository name; otherwise every `skills/<name>/SKILL.md` is installed. You can also choose **Select local folder…** to import a directory directly.

### How sync works

- Remote URLs may use `https://`, `ssh://`, `git@host:path`, or `file://`. Tokens apply only to HTTPS URLs.
- Sync runs `git add -A` → commit (`sync: 首次推送 N 个技能` or `sync: 更新 N 个技能`) → `fetch` → `rebase origin/<branch>` → `push`.
- On conflict it runs `rebase --abort`, pushes nothing, and reports the conflicting files. Resolve them with an external Git tool and retry.
- If the remote already has history while the local library is empty, the app adopts the remote history instead of overwriting it.
- Auto-sync reuses the same flow on a fixed interval; conflicts stop it and surface a notification. Force push is never used.

## Development

Requirements:

- Node.js 20+ and pnpm
- Rust stable (edition 2024)
- Git (runtime dependency for sync)
- Windows: WebView2 Runtime
- Linux (Ubuntu / Debian): `libwebkit2gtk-4.1-dev`, `build-essential`, `libxdo-dev`, `libssl-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf`, `xdg-utils`

```bash
pnpm install
pnpm tauri dev          # development mode
pnpm tauri build        # build installers

pnpm typecheck          # TypeScript type check
pnpm test               # frontend self-check
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
```

The first `pnpm tauri build` downloads the NSIS/WiX bundling tools automatically.

### Publishing releases and in-app updates

1. When a change touching application code (`src/**`, `src-tauri/**`, `package.json`, and similar) is pushed to `main`, the `Auto Release` workflow bumps the patch version in `package.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, and `src-tauri/tauri.conf.json`, commits `sync: 版本升至 <version>`, tags `v<version>`, and then calls the `Release` workflow to build and publish.
2. Documentation-only or workflow-only changes do not trigger auto-release; commits whose message starts with `sync: 版本升至` or contains `[skip release]` are skipped too.
3. You can still release manually: update the version files above, commit, and push a `v*` tag (for example, `git tag v0.3.0 && git push origin v0.3.0`). The GitHub Actions `Release` workflow builds Windows (NSIS / MSI) and Linux (AppImage / deb) packages in parallel, signs updater artifacts, publishes the GitHub Release, and uploads the merged `latest.json`.
4. The app checks `https://github.com/clxzl/skill-manager/releases/latest/download/latest.json` and verifies installer signatures with `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`.

Before using automated releases, add `TAURI_SIGNING_PRIVATE_KEY` to the repository's GitHub Actions secrets with the contents of the Tauri updater signing private key (for example `~/.tauri/skill-manager.key`, never commit it). Add `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` as well if the key has a password.

Local builds and overwrite installs can still run `pnpm tauri build` without a signing key; updater artifacts are enabled only by the release workflow via `src-tauri/tauri.updater.conf.json`.

## Data and security

| Item | Windows | Linux |
| --- | --- | --- |
| Central skill library | `%USERPROFILE%\.agents\skills` (configurable) | `~/.agents/skills` (configurable) |
| Archive | `%USERPROFILE%\.agents\archive` | `~/.agents/archive` |
| App config | `%APPDATA%\com.skillmanager.desktop\config.json` | `~/.config/com.skillmanager.desktop/config.json` |
| Git / OAuth credentials | Windows Credential Manager | System keyring (Secret Service) |

- Filesystem, Git, and credential operations all live in Rust; paths are canonicalized and validated. Scanning does not follow symlinks.
- Windows junctions are preferred on Windows and symlinks on Linux. Only individual skills are linked, and existing real directories are never overwritten.
- Removing a link deletes the link only, not the content in the central library. Deleting a skill sends it to the system recycle bin.
- Changes are fetched and rebased before pushing. Force push is never used. Tokens are never written to disk or logs.

## Known limitations

- Official releases target Windows x64 and Linux x64 (macOS builds are not included yet).
- Sync requires Git; Windows uses Git Credential Manager, and Linux uses a running/unlocked Secret Service keyring (GNOME Keyring / KWallet), or SSH URLs.
- In-app updates on Linux are supported for AppImage only; `.deb` installations update by downloading a new package from Releases.
- Conflicts must be resolved manually with an external Git tool; the app does not auto-merge.
- Auto-sync runs on a fixed interval; there is no file-level real-time watching.

## Project layout

```text
src/                 React frontend (UI, state, invoke wrappers)
src-tauri/src/       Rust backend
  lib.rs             Command registration, config, app state
  scan.rs            Skill scanning, linking, archive, repo install
  sync.rs            Git sync and credential handling
src-tauri/icons/     Application icons
```

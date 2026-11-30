# Changelog

All notable changes to **CleverGit** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [2.2.0] — 2026-11-30

### First Official Release — *Obsidian Studio*

#### Added
- **Multi-Window Native Desktop Experience**:
  - 6 specialized workspace perspectives (`Working Tree`, `Log Graph`, `Standard`, `Conflict Solver`, `DeepGit`, and `Pull Request Hub`) plus multi-repository tabs with instant cached snapshot switching and middle-click close.
  - All 28 dialogs and tool panels (Preferences, Clone Wizard, File Compare, 3-Way Conflict Solver, Command Palette, Git Console, Branch/Tag/Stash/Merge/Rebase/Interactive Rebase, Git-Flow, Feature Flow, Stacked Branches, Patch Export/Apply, Git LFS Manager, Push to Gerrit, Coding Agents, SSH Key Manager, Monorepo Scale, Jira Picker/Resolve, AI Result, Confirmations) open as independent native OS windows with popup-aware `Escape` handling and automatic focus management.
  - Cascading top-level application menu (`Repository`, `Edit`, `View`, `Remote`, `Local`, `Window`, `Help`) and contextual overflow actions.
- **Staging, Commit & Clean-History Workflows**:
  - Split and Unified Working Tree file tables with multi-select, directory staging/unstaging, `Delete` discard confirmation, and Side-by-Side / Unified interactive hunk & single-line staging (`Word Wrap` and Moved-Block detection included).
  - Image & binary diff viewer supporting `Side-by-Side`, `Swipe`, and `Onion-Skin` modes (PNG, JPEG, GIF, WebP, BMP, ICO, and SVG).
  - Commit Composer with `Ctrl+Enter` / `Cmd+Enter` commit shortcut, full multi-line body preservation on `Amend` and `Reword`, `.gitmessage` template auto-loading, conventional commit prefix chips (`feat:`, `fix:`, `refactor:`), `50/72` subject length indicator, co-author picker, `-S` GPG/SSH signing, and localized spellcheck.
  - Continuity-verified **Git Undo (`Ctrl+Z`)** across commits, amends, checkouts, branch deletions, merges, and resets (`post_head_oid` guard prevents overwriting newer commits).
  - **Stacked Branches** workflow (`Create Child Branch`, `Restack`, `Sync Merged`, `Submit Stack PRs`).
- **3-Way Conflict Solver & DeepGit Archaeology**:
  - True `:1:` / `:2:` / `:3:` index-stage 3-way conflict alignment preserving `Base` lines, undo/redo history, viewport-local `Ctrl+S` / `Ctrl+Z` / `Ctrl+Y` shortcuts, and post-stage continuation banner (*Next Conflicted File* / *Continue Merge or Rebase*).
  - DeepGit blame explorer and multi-commit line-origin history tracer.
- **Hosting Providers, OAuth 2.0 & Pull Request Hub**:
  - Support for GitHub, GitLab, Bitbucket (Cloud & Data Center), Azure DevOps, Codeberg, Gitea / Forgejo, and custom-domain self-hosted servers.
  - 1-click cancellable OAuth 2.0 + PKCE browser sign-in, 1-click re-login on expired sessions (`Auth expired` status indicator), and automatic token rotation/refresh across both REST APIs and HTTPS Git operations (with cross-tab token salvage).
  - Native Pull Request Hub with searchable branch pickers, Markdown PR descriptions, virtualized `Files Changed` diffs, inline review threads, real Azure DevOps reviewer voting, CI check status rollups, and 1-click merge strategies.
- **Multi-Provider AI Assistant & Coding Agents**:
  - Support for Antigravity CLI (`agy`), OpenAI, Anthropic Claude (`4096` max tokens), Google Gemini, and Ollama.
  - Isolated Git worktree manager for running CLI coding agents (`claude`, `codex`, `gemini`, `agy`, or custom commands).
- **Enterprise Integrations, Diagnostics & Packaging**:
  - Git LFS Manager with 1-click system `git-lfs` package installation (Polkit `pkexec` / `brew` / `winget`) and pure-Rust `.gitattributes` pattern tracking fallback.
  - Gerrit `refs/for/<branch>` push dialog, Jira Cloud REST v3 (ADF) issue picker & transition resolver, and Jenkins / TeamCity CI status connectors.
  - Persistent rotating diagnostic logger (`~/.local/share/clevergit/clevergit.log`) with panic hooks, slow-frame detection, and full `exit_code` / `stderr` / `stdout` output in the Git Command Console.
  - Native packaging scripts for Linux (`.deb`, `.AppImage`), macOS (`.app` / `.dmg`), and Windows (portable `.zip` + Inno Setup `.exe`).
  - Complete 6-language localization (`EN`, `IT`, `ES`, `FR`, `DE`, `JA`).

#### Security
- Locked managed Cloud Run OAuth broker confidential secrets strictly to canonical cloud provider origins, disabled upstream redirect following, and bounded upstream response payloads to `64 KiB`.
- Enforced strict same-origin validation on HTTP pagination links (`Link` headers and JSON `next` URLs) and disabled cross-origin credential redirects.
- Scoped `EphemeralAskpass` HTTPS credentials to the target remote host (`CLEVERGIT_ASKPASS_HOST`) so submodules or secondary remotes never receive primary tokens.
- Protected `clone_repository` against non-empty target directory deletion and hardened `discard_file` / `.gitmessage` with `symlink_metadata` checks to prevent symlink traversal.
- Stored all hosting, AI, Jira, and CI credentials in the OS Keyring with dirty-tracked writes and automatic `.corrupt` backup protection on `config.json`.

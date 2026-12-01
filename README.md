<p align="center">
  <img src="assets/clevergit-logo-180.png" alt="CleverGit Logo" width="128" height="128" />
</p>

<h1 align="center">CleverGit — Obsidian Studio</h1>

<p align="center">
  <strong>Fast, native, cross-platform Git client written in 100% Rust.</strong><br/>
  Multi-window desktop ergonomics, topological commit graphs, interactive 3-way conflict resolution, stacked branches, OAuth 2.0 hosting integrations, and multi-provider AI assistance.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
  <img src="https://img.shields.io/badge/rust-2024%20edition-orange.svg" alt="Rust 2024" />
  <img src="https://img.shields.io/badge/version-2.3.0-emerald.svg" alt="Version 2.3.0" />
  <img src="https://img.shields.io/badge/platforms-Linux%20%7C%20macOS%20%7C%20Windows-informational.svg" alt="Platforms" />
</p>

---

## Overview

**CleverGit** is a high-performance desktop Git GUI engineered in Rust (`egui` / `eframe` + OpenGL) for developers who manage complex histories, multi-repository workspaces, and large monorepos without Electron overhead.

Every dialog and tool window in CleverGit opens as a **true independent native OS window**, while all Git, diff, syntax-highlighting, hosting API, and AI operations execute asynchronously on background workers so the interface stays responsive.

---

## Key Features

### 6 Specialized Workspace Perspectives
Switch instantly via the left Activity Rail or `Alt+1` .. `Alt+6`:

| Shortcut | Perspective | Purpose |
| :--- | :--- | :--- |
| `Alt+1` | **Working Tree** | File-centric dock layout: Repositories & Directory tree, Split/Unified Files table, Interactive Diff (`HEAD` / Index / Worktree), Commit Composer, and Branch Journal |
| `Alt+2` | **Log Graph** | 16-color topological DAG commit graph focused on the current branch by default (with searchable branch switcher and `--all` multi-branch mode), ref grouping, Pickaxe (`-S` / `-G`) code search, author/path/date filters, commit overlap detector, and Commit Inspector |
| `Alt+3` | **Standard** | Streamlined daily view combining local changes, quick staging, and recent branch commits |
| `Alt+4` | **Conflict Solver** | Interactive 3-way merge editor (`Ours` / `Base` / `Theirs` / `Merged Result`) with per-chunk resolution, undo/redo history, AI conflict suggestions, and post-stage continuation |
| `Alt+5` | **DeepGit Archaeology** | Line-level blame explorer and multi-hop commit origin tracer across file renames and refactorings |
| `Alt+6` | **Pull Request Hub** | Native Pull Request & Merge Request browser, creation composer, Markdown overview, virtualized file diffs, inline review threads, CI check rollups, and 1-click merge/vote actions |

### Interactive Staging, Clean History & Safety Undo
- **Granular Staging**: Stage, unstage, or discard entire directories, multi-selected files, individual diff hunks, or single lines in both Unified and Side-by-Side diff modes (with Moved-Block detection and Image Diff `Side-by-Side` / `Swipe` / `Onion-Skin`).
- **Index Editor**: Edit staged (`Index`) and working-tree versions of a file side by side in a dedicated window.
- **History Surgery**: Interactive Rebase (`pick`, `reword`, `edit`, `squash`, `fixup`, `drop`), drag-and-drop commit reordering/squashing on the graph, non-HEAD commit rewording and splitting, and **Stacked Branches** (`Restack`, `Sync Merged`, `Submit Stack PRs`).
- **Continuity-Verified Git Undo (`Ctrl+Z`)**: Safely undo commits, amends, checkouts, branch deletions, merges, and resets with `HEAD` OID continuity verification so newer commits are never overwritten.

### Hosting Providers, OAuth 2.0 & OS Keyring Vault
- First-class support for **GitHub**, **GitLab**, **Bitbucket** (Cloud & Data Center), **Azure DevOps**, **Codeberg**, **Gitea / Forgejo**, and custom self-hosted instances.
- **1-Click Browser OAuth 2.0 + PKCE** with automatic background token refresh on both API requests and HTTPS Git operations (`Pull`, `Push`, `Sync`, `Fetch`, `Auto-Fetch`), plus Personal Access Token (PAT) and SSH key authentication.
- All tokens and API keys are stored in the native **OS Keyring** (Linux Secret Service / GNOME Keyring / KWallet, macOS Keychain, Windows Credential Manager) rather than plaintext config files.

### Multi-Provider AI Assistant & Agentic CLI Integration
- Compose conventional commit messages from staged diffs, refine commit drafts, summarize stashes, explain diffs/commits/PRs, suggest 3-way conflict resolutions, and run custom prompt templates (`{{diff}}`, `{{staged}}`, `{{commit}}`, `{{file}}`).
- Supports **Antigravity CLI (`agy`)** in sandboxed headless agentic mode inside your repository (no API key required; compliant with official Google Antigravity Additional Terms of Service), **Google Gemini API**, **OpenAI**, **Anthropic Claude**, **Mistral AI**, and local **Ollama** endpoints.

### Enterprise & Monorepo Tooling
- **Git LFS Manager**: Track/untrack `.gitattributes` patterns, inspect LFS files, lock/unlock assets, `LFS Fetch` / `LFS Pull`, and 1-click OS `git-lfs` installation via Polkit/package managers.
- **Gerrit, Jira & External CI**: Push directly to `refs/for/<branch>` with topic/reviewers/WIP flags, pick and transition Jira issues (`bugtraq.*` & Jira Cloud REST v3 ADF), and monitor Jenkins / TeamCity build statuses.
- **Monorepo Scale & SSH Manager**: Configure `git sparse-checkout`, background `git maintenance`, and `scalar`, and generate/inspect `ed25519` SSH keys and `~/.ssh/known_hosts`.
- **6 Built-In Languages**: English, Italiano, Español, Français, Deutsch, and 日本語 (Japanese), with Dark & Light *Obsidian Studio* themes and configurable UI zoom (`Ctrl++` / `Ctrl+-` / `Ctrl+0`).

---

## Installation

### Prebuilt Packages
Download the latest release package for your platform from the [**Releases**](https://github.com/dmz86/CleverGit/releases) page:

- **Debian / Ubuntu LTS (`.deb` for Ubuntu `20.04`, `22.04`, `24.04`, and `26.04` LTS)**:
  ```bash
  # Pick the .deb matching your Ubuntu LTS release (20.04, 22.04, 24.04, or 26.04)
  sudo apt install ./clevergit_2.3.0_ubuntu24.04_amd64.deb
  ```
- **Universal Linux AppImage (`glibc >= 2.31`, Ubuntu `20.04+`)**:
  ```bash
  chmod +x CleverGit-2.3.0-x86_64.AppImage
  ./CleverGit-2.3.0-x86_64.AppImage
  ```
- **Linux Portable Archive (`.tar.gz`)**:
  ```bash
  tar -xzf clevergit-v2.3.0-linux-x86_64.tar.gz
  ./clevergit-v2.3.0-linux-x86_64/clevergit
  ```
- **Multi-LTS Matrix Builder / macOS `.dmg` / Windows Setup**: run `./scripts/build-ubuntu-lts.sh` to build and verify all 4 Ubuntu LTS packages, or see [`packaging/README.md`](packaging/README.md).

### Build from Source

#### Prerequisites
- **Rust** `1.85+` (2024 edition) via [rustup](https://rustup.rs/)
- **Git** `2.30+` in `PATH`
- **Linux system libraries** (Ubuntu/Debian):
  ```bash
  sudo apt-get update
  sudo apt-get install -y build-essential pkg-config libdbus-1-dev \
    libx11-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
    libxkbcommon-dev libwayland-dev libgl1-mesa-dev
  ```

#### Compile & Run
```bash
git clone https://github.com/dmz86/CleverGit.git
cd CleverGit
cargo build --release --bin clevergit
./target/release/clevergit
```

---

## Command-Line Usage

```text
CleverGit 2.2 — Obsidian Studio
Usage: clevergit [OPTIONS] [REPO_PATH]
  -h, --help        Print help
  -V, --version     Print version
```

Passing a repository root or any subdirectory opens and focuses that repository directly:
```bash
clevergit ~/Projects/my-repo
```

---

## Workspace Structure

```text
CleverGit/
├── crates/
│   ├── cg-core/        # Config persistence, OS Keyring vault, 6-language i18n, theme palettes
│   ├── cg-git/         # Hardened Git CLI engine, workflows, LFS/Gerrit, stacks, SSH, undo
│   ├── cg-diff/        # Myers/inline diff, hunk/line patch builder, moved-block & 3-way merge
│   ├── cg-graph/       # 16-lane topological DAG layout & O(N*F) commit overlap analyzer
│   ├── cg-providers/   # GitHub/GitLab/Bitbucket/Azure/Gitea APIs, OAuth2+PKCE, Jira, CI, AI
│   └── cg-app/         # Native egui/eframe desktop GUI, 28 detached OS modals, async workers
├── e2e-tests/          # Tier 1–5 architectural, workflow, boundary & adversarial E2E suites
├── packaging/          # Native .deb, .AppImage, macOS .dmg, and Windows Inno Setup recipes
├── services/
│   └── oauth-broker/   # Stateless Cloud Run OAuth 2.0 confidential-client token broker
└── docs/
    ├── USER_GUIDE.md   # Comprehensive end-to-end user manual
    └── ARCHITECTURE.md # Crate architecture, threading, multi-viewport & security design
```

---

## Documentation

- [**User Guide (`docs/USER_GUIDE.md`)**](docs/USER_GUIDE.md) — Detailed walkthrough of workspaces, staging, conflict resolution, OAuth setup, stacked branches, AI features, and shortcuts.
- [**Architecture & Security (`docs/ARCHITECTURE.md`)**](docs/ARCHITECTURE.md) — Deep dive into the crate graph, non-blocking worker scheduler, detached OS viewports, and security model.
- [**Packaging Guide (`packaging/README.md`)**](packaging/README.md) — Building `.deb`, `.AppImage`, `.dmg`, and Windows installers.
- [**Changelog (`CHANGELOG.md`)**](CHANGELOG.md) — Release history and highlights.

---

## Verification & Testing

```bash
# Strict lint check (zero warnings)
cargo clippy --workspace --all-targets -- -D warnings

# Run all 412 workspace unit tests
cargo test --workspace

# Run all 387 end-to-end & adversarial tests
cd e2e-tests && cargo test
```

---

## License

Licensed under the [MIT License](LICENSE).

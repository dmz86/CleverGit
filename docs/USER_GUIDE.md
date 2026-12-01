# CleverGit User Guide

Welcome to **CleverGit 2.2 — Obsidian Studio**. This guide covers everyday Git workflows, advanced history tools, hosting integrations, AI features, keyboard shortcuts, and diagnostics.

---

## 1. Getting Started

### Opening, Initializing & Cloning Repositories
On first launch, CleverGit displays the **Welcome Screen** where you can:
- **Clone Repository (`Ctrl+Shift+O`)**: Open the standalone **Clone Wizard** window to clone from an HTTPS/SSH URL or browse your connected GitHub, GitLab, Bitbucket, Azure DevOps, Codeberg, or Gitea accounts directly.
- **Open / Init Repository**: Select an existing Git working tree on disk—or an empty folder to initialize a new repository (`git init`).
- **Scan Folder**: Recursively discover all Git repositories inside a workspace directory (e.g., `~/Projects`) and import them into the sidebar.

### Multi-Repository Tabs & Sidebar Groups
- Click any repository in the left **Repositories** tree to open or switch to it; open repositories appear as tabs across the top bar (middle-click or click `×` to close a tab; right-click a repository in the sidebar to open in Terminal, File Manager, Default Editor, move to a group, or remove it from the list).
- Click **Fetch All Repos** in the sidebar header to refresh remote tracking statuses across all registered repositories in parallel.

---

## 2. Workspace Perspectives

Switch perspectives from the left **Activity Rail**, the **Window** menu, or keyboard shortcuts:

1. **Working Tree (`Alt+1`)**: Resizable multi-tile dock with Directory Tree, Split/Unified Files table, Interactive Diff viewer, Commit Composer, and Branch Journal. Drag `::` tile grips to rearrange docks or reset via **View -> Reset Tile Layout**.
2. **Log Graph (`Alt+2`)**: Full-screen 16-color commit graph with Pickaxe code search (`-S` literal / `-G` regex), branch/author/path/date filters, commit overlap badges, and the Commit Inspector.
3. **Standard (`Alt+3`)**: Compact two-column workspace pairing working-tree staging with commit history.
4. **Conflict Solver (`Alt+4`)**: Dedicated 3-way merge editor (also available as a standalone OS window whenever you open a conflicted file).
5. **DeepGit (`Alt+5`)**: Line-level `git blame` paired with multi-hop origin tracing to see when and why a block of code was introduced or moved.
6. **Pull Request Hub (`Alt+6`)**: Browse, filter, create, review, comment on, and merge Pull Requests / Merge Requests without leaving CleverGit.

---

## 3. Staging, Diffing & Committing

### Files Table (Split vs. Unified)
- Toggle **Split** in the Files toolbar (or **View -> Split Files Table**) to switch between separate *Working Tree* / *Staged* tables and a single unified table.
- **Keyboard & Mouse**:
  - `Up` / `Down` (with `Shift` for range or `Ctrl+Click` for multi-select), `Ctrl+A` to select all visible files.
  - `Space` toggles Stage / Unstage on the selected file(s).
  - `Delete` prompts to discard local changes (unlinking untracked symlinks safely without touching symlink targets).
  - Right-click any **directory** in the Repository tree to stage or unstage all modified files under that folder.

### Interactive Diff Viewer
- Switch between **Unified** and **Side-by-Side** views, toggle **Compact** context folding, **Ignore Whitespace**, **Word Wrap**, and **Moved** block highlighting.
- Click **`+ Stage Hunk`**, **`- Unstage Hunk`**, or **`Discard Hunk`** on any hunk header (including while `Word Wrap` is enabled), or click **`+L` / `-L` / `xL`** on individual changed lines for surgical single-line staging.
- Press `Ctrl+F` inside the diff viewer to search within changed hunks.
- Binary image files (`PNG`, `JPEG`, `GIF`, `WebP`, `BMP`, `ICO`, `SVG`) automatically render visual `Side-by-Side`, `Swipe`, and `Onion-Skin` comparisons.

### Commit Composer
- Use conventional commit chips (`feat:`, `fix:`, `refactor:`) to insert or replace the subject prefix; watch the live `50/72` subject character counter on the header bar.
- Enable **Sign (`-S`)** for GPG/SSH commit signing, pick **Co-Authors** from repository history, link **Jira** issues, or toggle **Spellcheck**.
- Check **Amend** to load the full multi-line `HEAD` commit message (`subject + body`); unchecking **Amend** before editing restores a clean draft. Each repository tab preserves its own independent commit draft.
- Press **`Ctrl+Enter`** (`Cmd+Enter` on macOS) inside the commit editor to commit immediately.

---

## 4. Branching, Merging, Rebasing & Stacked Branches

### Interactive Rebase & History Cleanup
- Open **Menu -> Local -> Interactive Rebase...** to reorder commits and assign `Pick`, `Reword`, `Edit`, `Squash`, `Fixup`, or `Drop` actions. Markdown headings (`# ...`) in custom commit messages are preserved verbatim.
- Right-click any commit in **Log Graph** to **Cherry-Pick**, **Revert**, **Reword Commit...** (HEAD or non-HEAD), **Split Commit**, **Modify Commit**, **Create Branch/Tag**, **Export Patch**, or **Reset (`--soft` / `--mixed` / `--hard`)**.
- Drag one commit onto another in the Commit Graph to interactively squash, fixup, or reorder commits.

### Continuity-Safe Git Undo (`Ctrl+Z`)
- Click the **Undo** icon in the top header or press `Ctrl+Z` to undo the last local Git operation (Commit, Amend, Stage/Unstage, Checkout, Branch Delete, Merge, or Reset).
- CleverGit verifies both the branch name and the expected post-operation `HEAD` OID before restoring state, refusing to run destructive resets if newer commits or pulls occurred afterward.

### Stacked Branches
- Open **Menu -> Local -> Stacked Branches...** to build dependent feature branch chains (`main <- feat/auth <- feat/auth-ui`).
- Run **Restack** to rebase child branches onto updated parents automatically, **Sync Merged** to clean up merged base branches, and **Submit PRs** to create/update pull requests for the entire stack with proper base branches.

---

## 5. 3-Way Conflict Solver

When a Merge, Rebase, Cherry-Pick, or Stash Apply stops with conflicts:
1. Click **Open Conflict Solver** in the top repository state banner (or double-click any conflicted file).
2. Inspect **Ours (`:2:`)**, **Base (`:1:`)**, **Theirs (`:3:`)**, and the editable **Merged Result** pane (choose between 3-column and stacked layouts).
3. Resolve each conflict block with 1-click **Take Ours**, **Take Theirs**, **Take Both**, manual editing, or **Ask AI** (`Ctrl+Z` / `Ctrl+Y` undo/redo inside the solver window).
4. Click **Save & Stage Resolved** (`Ctrl+S`). An inline completion banner immediately offers **Next Conflicted File** or **Continue Merge / Rebase** once all conflicts are resolved.

---

## 6. Hosting Accounts, OAuth 2.0 & Pull Request Hub

### Connecting Accounts
Open **Preferences (`Ctrl+,`) -> Hosting & System -> GitHub / GitLab / Hosting**:
- **Cloud Providers (1-Click OAuth 2.0)**: Click a provider pill (**GitHub**, **GitLab**, **Bitbucket**, **Codeberg**, **Gitea**) and click **Sign in with Browser (OAuth 2.0)**. CleverGit opens your system browser, completes PKCE/broker exchange on loopback, verifies your identity, and stores tokens in your OS Keyring.
- **Expired Sessions**: If an OAuth token expires and cannot be refreshed, the status bar displays an amber **`Auth expired (N)`** pill—click it (or click **Re-login OAuth2** on the account card) to renew in one click.
- **Self-Hosted Enterprise Servers**: Select your provider kind (e.g., **GitLab**, **GitHub**, **Bitbucket**, or **Gitea / Forgejo**), enter your custom corporate `https://` URL, and authenticate with a Personal Access Token (PAT) or per-instance OAuth application credentials.

### Pull Request Hub (`Alt+6`)
- Filter pull requests by `Open`, `Draft`, or `Merged`, or search by title, author, branch, or `#number`.
- Click **+ New PR** to pick source/target branches from searchable dropdowns and publish a PR.
- Inspect rendered **Markdown** descriptions, review **Files Changed** with inline comment threads, check **CI Status** badges, and run **Approve**, **Request Changes**, or **Merge / Squash / Rebase**.

---

## 7. AI Assistant & Coding Agents

- Configure your AI provider in **Preferences -> Artificial Intelligence (AI)**:
  - **Antigravity CLI (`agy`)**: Runs your local official `agy` installation in sandboxed headless agentic mode directly inside your active repository (uses your existing `agy` sign-in with no API key required; subject to the official Google Antigravity Additional Terms of Service). Auto-discovers live models via `agy models`.
  - **Google Gemini API / OpenAI / Anthropic Claude / Mistral AI**: Direct HTTPS REST inference with API keys stored securely in your OS Keyring.
  - **Ollama**: Local endpoint (default `http://localhost:11434`).
- Use **Compose AI** in the Commit Composer, **Explain Diff with AI** in the Diff Viewer / PR Hub, **Suggest Resolution** in the Conflict Solver, or **Coding Agents (Worktrees)** (`Menu -> Local -> Coding Agents...`) to spawn isolated Git worktrees for CLI agents.

---

## 8. Git LFS, Gerrit, Monorepo & SSH Tools

- **Git LFS Manager (`Menu -> Remote -> Git LFS Manager...`)**:
  - If `git-lfs` is not installed on your system, click **Install System git-lfs** for 1-click native installation (via Polkit on Linux, Homebrew on macOS, or Winget on Windows)—or track `.gitattributes` patterns immediately using CleverGit's built-in Rust fallback.
  - Once installed, enable repo hooks, run `LFS Fetch` / `LFS Pull`, and lock/unlock binary assets.
- **Push to Gerrit (`Menu -> Remote -> Push to Gerrit...`)**: Auto-detects `.gitreview` and pushes `HEAD:refs/for/<branch>` with optional topic, reviewers, and `wip` flags.
- **SSH Key Manager (`Menu -> Remote -> SSH Key Manager...`)**: Inspect `~/.ssh` keys, generate `ed25519` keypairs, copy public keys, and audit `~/.ssh/known_hosts`.
- **Monorepo Scale (`Menu -> Repository -> Monorepo Scale...`)**: Manage `git sparse-checkout` cone directories, enable background `git maintenance`, or register repositories with `scalar`.

---

## 9. Keyboard Shortcuts Reference

All shortcuts are customizable in **Preferences (`Ctrl+,`) -> General -> Keybindings**:

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+P` / `Cmd+P` | Open / Focus Command Palette |
| `Ctrl+,` / `Cmd+,` | Open Preferences Window |
| `Ctrl+Shift+O` | Open Clone Repository Wizard |
| `F5` / `Ctrl+R` | Refresh Active Repository |
| `Ctrl+Enter` / `Cmd+Enter` | Commit (when Commit Composer is focused) |
| `Ctrl+Z` / `Cmd+Z` | Git Undo (Main Window) / Undo Resolution (Conflict Solver) |
| `Ctrl+S` / `Cmd+S` | Save & Stage Resolved File (Conflict Solver) |
| `Space` | Stage / Unstage Selected File(s) in Files Table |
| `Delete` | Discard Selected File(s) (with confirmation) |
| `Ctrl+F` / `Cmd+F` | Find in Diff / Log Search |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom In / Zoom Out / Reset UI Zoom |
| `Alt+1` .. `Alt+6` | Switch Workspace Perspective |
| `Esc` | Close active popup, or close focused detached dialog window |

---

## 10. Diagnostics & Troubleshooting

- **Git Command Console**: Click **`Git Console (N)`** in the bottom-right status bar (or click any status-bar error toast) to inspect exact executed Git commands, duration, `exit_code`, and full redacted `stderr` / `stdout` output.
- **Application Log File**: Runtime diagnostics, slow-frame warnings (`>= 200 ms`), job timeouts, and panic traces are written to:
  - **Linux**: `~/.local/share/clevergit/clevergit.log`
  - **macOS**: `~/Library/Application Support/clevergit/clevergit.log`
  - **Windows**: `%LOCALAPPDATA%\clevergit\clevergit.log`
  - Set `CLEVERGIT_DEBUG=1` for verbose debug logging, or `CLEVERGIT_WAYLAND=1` on Linux to force the native Wayland backend instead of X11/XWayland.

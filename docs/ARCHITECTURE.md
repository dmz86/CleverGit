# CleverGit Architecture & Security Reference

CleverGit is structured as a modular 6-crate Rust 2024 workspace paired with a stateless OAuth 2.0 token broker and a 5-tier end-to-end verification harness.

---

## 1. Crate Dependency Graph

```mermaid
flowchart TD
    App["cg-app (egui/eframe GUI, Detached Viewports, Async Workers)"]
    Git["cg-git (Git CLI Engine, Workflows, Undo, LFS/Gerrit, Stacks, SSH)"]
    Diff["cg-diff (Myers/Inline Diff, Patch Builder, Moved Blocks, 3-Way Merge)"]
    Graph["cg-graph (16-Lane Topological DAG & O(N*F) Commit Overlap)"]
    Prov["cg-providers (Hosting REST APIs, OAuth2+PKCE, Jira, External CI, AI)"]
    Core["cg-core (WorkspaceConfig, OS Keyring Vault, 6-Lang i18n, Palettes)"]

    App --> Git
    App --> Diff
    App --> Graph
    App --> Prov
    App --> Core
    Git --> Core
    Git --> Diff
    Diff --> Core
    Graph --> Git
    Graph --> Core
    Prov --> Core
    Prov --> Diff
    Prov --> Git
```

| Crate | Responsibility |
| :--- | :--- |
| **`cg-core`** | Configuration schema (`WorkspaceConfig`), dirty-tracked OS Keyring integration (`OsKeyringStore`), single-pass AI prompt templating, ref-grouping regex compiler, theme palettes, and 6-language static `I18n` tables. |
| **`cg-git`** | Subprocess-hardened `GitEngine`: status/snapshot loading, hunk/line patching, interactive rebase, Git-Flow/Feature-Flow, stacked branches (`stacks.rs`), continuity-verified `GitUndoRecord`, Git LFS & Gerrit (`lfs_gerrit.rs`), SSH key management (`ssh_keys.rs`), and monorepo tooling (`monorepo.rs`). |
| **`cg-diff`** | Line and inline word-level diffing (`similar`), C-quoted unified patch generation, frequency-capped moved-block detection (`move_detect.rs`), and index-stage-preserving `ThreeWayMergeDocument`. |
| **`cg-graph`** | 16-color topological branch/commit lane layout (`CommitGraphLayout`) with non-topological zombie-lane guards and linear inverted-index commit overlap computation (`overlap.rs`). |
| **`cg-providers`** | Unified `HostingIntegration` across GitHub, GitLab, Bitbucket (Cloud & DC), Azure DevOps, Codeberg, and Gitea; PKCE + loopback OAuth 2.0 with single-flight rotating refresh-token deduplication; Jira REST v3 (ADF) & CI connectors; `AiAssistant` across sandboxed headless `agy` CLI, Google Gemini API, OpenAI, Anthropic, Mistral, and Ollama. |
| **`cg-app`** | Native `eframe` / `egui` desktop shell, 6 perspectives, 28 detached OS dialog viewports (`show_detached_dialog`), virtualized diff/graph/PR widgets, debounced `FsWatcher`, `AutoFetchManager`, `ConfigSaveManager`, and `JobScheduler`. |

---

## 2. Threading, Non-Blocking Scheduling & State Isolation

CleverGit enforces a strict **zero blocking I/O on the UI thread** rule:

1. **Multi-Slot `JobScheduler` (`crates/cg-app/src/worker/scheduler.rs`)**:
   - Background operations are partitioned into 15 typed `JobSlot`s (`RepoRefresh`, `RepoDiscover`, `WorkingTreeDiff`, `CommitDetails`, `CommitFileDiff`, `Blame`, `DeepGitOrigin`, `RemoteOp`, `HostingSync`, `OAuthFlow`, `AiOp`, `CloneOp`, `Reflog`, `InteractiveRebasePrep`, `SubmoduleOp`).
   - Each slot carries a `JobScope` (`Global` vs. `RepoScoped(generation)`), a cooperative `CancellationToken`, and per-slot watchdog timeouts.
   - **OAuth Token Salvage**: If a user switches repository tabs while a `RepoScoped` remote Git or PR sync job rotates a single-use OAuth refresh token, `JobScheduler::poll` salvages and persists the refreshed `HostingAccount` before discarding the stale UI payload.
2. **Serialized Git Mutation Actor (`cg-git-mutation`)**:
   - Local `.git` mutations run sequentially on a dedicated background actor thread to prevent `.git/index.lock` contention, suppressing `FsWatcher` notifications during mutations and stamping `last_mutation_completed_id` so older in-flight `SnapshotLoaded` jobs can never overwrite fresher post-mutation state.
3. **Filesystem Watcher & Debounced Config Saver**:
   - `FsWatcher` (`notify` v9) watches `.git` metadata and working-tree paths with epoch-isolated repo switching (`watch_epoch`) and canonical-path equivalence (`paths_refer_to_same_repo`) so symlinked repositories auto-refresh reliably.
   - `ConfigSaveManager` writes `config.json` atomically on a background worker thread with non-blocking exit flush timeouts so stalled desktop DBus/keyring daemons never hang shutdown.

---

## 3. Multi-Viewport Desktop Architecture

All 28 dialogs and auxiliary windows render through `ctx.show_viewport_immediate(...)` (`show_detached_dialog` in `crates/cg-app/src/modals/mod.rs`):
- **Desktop OS Windows**: Each dialog runs in its own native OS window (`ViewportClass::Immediate`) with `app_id("clevergit")`, opening-transition `ViewportCommand::Focus`, popup-aware `Escape` dismissal (`!vp_ctx.memory(|m| m.any_popup_open())`), vertical scroll protection at `min_size`, and inline error banners.
- **Linux Display Stability**: On Linux desktops where X11/XWayland (`DISPLAY`) is present, CleverGit selects the X11 backend with `vsync: false` (`logger::configure_display_backend`), avoiding Mesa/Wayland synchronous `wl_surface.frame` deadlocks across occluded multi-viewports while providing native server-side window decorations (pure Wayland remains selectable via `CLEVERGIT_WAYLAND=1`).
- **Repository-Switch Safety**: Because OS viewports are non-modal, switching repository tabs automatically saves/restores per-repository commit drafts and closes repo-bound dialogs so stale buffers or OIDs from Repository A can never mutate Repository B.
- **Headless Test Compatibility**: When driven by headless `egui::Context` tests (`ViewportClass::Embedded`), `show_detached_dialog` transparently falls back to an embedded `egui::Window` so geometry, widget-ID clash, and text-overlap assertions execute without a display server.

---

## 4. Security Architecture

- **OS Keyring Secret Storage**: Hosting tokens, OAuth refresh tokens, AI API keys, Jira tokens, and CI tokens are stored in the platform keyring keyed by stable per-account UUIDs (`account_id`), with dirty-tracking cache deduplication and non-destructive migration fallbacks if the keyring is locked. Corrupt `config.json` files are backed up to `config.json.corrupt` (`0600`) rather than silently overwritten.
- **Hardened Git Subprocess Execution**:
  - Every `git` invocation sets `GIT_TERMINAL_PROMPT=0`, `GCM_INTERACTIVE=never`, `LC_ALL=C`, and `BatchMode=yes` SSH options, with concurrent scoped `stdin` streaming to prevent pipe deadlocks.
  - File operations pass `--literal-pathspecs` (preventing glob expansion on routes like `[id].tsx`) and validate paths via `resolve_repo_leaf_no_follow` + `fs::symlink_metadata` so untracked symlinks or `.gitmessage` symlinks cannot traverse into tracked directories or host files.
  - `clone_repository` verifies destination directories are empty before execution and tracks directory creation ownership so retry cleanup never deletes pre-existing user files.
  - `EphemeralAskpass` scopes credentials via `CLEVERGIT_ASKPASS_HOST`, ensuring primary tokens are never echoed to third-party submodule or secondary remote hosts.
  - `redact_secrets` scrubs credentials from command logs and error messages while leaving raw `stdout` intact for patches, diffs, and blame.
- **HTTP & OAuth Broker Protections**:
  - `cg-providers` disables automatic HTTP redirects (`.redirects(0)`), enforcing strict same-origin (`scheme + host + port`) checks on HTTPS redirects, `Link` pagination headers, and JSON `next` cursors, and percent-encodes all dynamic URL path segments.
  - The stateless Cloud Run OAuth broker (`services/oauth-broker/server.mjs`) injects confidential OAuth client secrets exclusively toward hardcoded canonical cloud origins (`github.com`, `gitlab.com`, `bitbucket.org`, `codeberg.org`, `gitea.com`), blocks upstream redirects, and caps upstream response bodies to `64 KiB`.

---

## 5. Quality Gates & Architectural Invariants

Enforced continuously by `e2e-tests/`:
- **Modularity Caps**: Every `.rs` file in `crates/cg-app/src/` is strictly `< 800` LOC (`main.rs < 100` LOC), and every function is `< 150` LOC.
- **Zero Warnings**: `cargo clippy --workspace --all-targets -- -D warnings` must pass with 0 warnings.
- **Localization & Rendering**: 100% key parity across all 6 languages (`EN`, `IT`, `ES`, `FR`, `DE`, `JA`), zero raw tofu emojis, zero `egui` widget ID clashes, and zero text-rect overlaps at `1024x640`.

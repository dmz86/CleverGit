use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cg_core::CompiledRefGroupRule;
use cg_diff::{DeepGitEngine, FileDiffDocument, IgnoreWhitespace};
use cg_git::GitEngine;
use cg_graph::CommitGraphLayout;
use eframe::egui;

use crate::state::caches::DiffPairMeta;
use crate::worker::fs_watcher::FsWatcher;
use crate::worker::git_ops::{
    LocalGitOp, LocalMutationTask, MutationPostHint, RemoteGitOp, execute_local_git_op,
};
use crate::worker::git_ops_workflows::{execute_remote_op, load_conflict_document_worker};
use crate::worker::scheduler::{
    ActiveSlotState, CancellationToken, JobEnvelope, JobOutput, JobScheduler, JobScope, JobSlot,
};

pub(crate) fn spawn_mutation_actor(
    tx: mpsc::Sender<JobEnvelope>,
    mut_rx: mpsc::Receiver<LocalMutationTask>,
    fs_suppress_handle: Arc<std::sync::atomic::AtomicU64>,
) -> Option<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("cg-git-mutation-actor".to_string())
        .spawn(move || {
            let mut engine = GitEngine::new();
            while let Ok(task) = mut_rx.recv() {
                let tr = cg_core::I18n::for_lang(task.lang);
                let is_undo_restore = matches!(task.op, LocalGitOp::RestoreUndo { .. });
                let pre_undo =
                    crate::worker::undo_capture::capture_pre_op_undo_context(&mut engine, &task.op);
                FsWatcher::suppress_handle_for(&fs_suppress_handle, Duration::from_millis(350));
                let (repo_path, op_res, opened_repo) = execute_local_git_op(&mut engine, &task.op, tr);
                FsWatcher::suppress_handle_for(&fs_suppress_handle, Duration::from_millis(350));
                let undo_record = crate::worker::undo_capture::finalize_undo_record(
                    &mut engine,
                    pre_undo,
                    op_res.is_ok(),
                );
                let clear_undo_stack = !is_undo_restore
                    && undo_record.is_none()
                    && task.op.invalidates_undo_history();

                let snapshot_result = if op_res.is_ok() && repo_path.is_dir() {
                    let limit = task.max_commits.max(1);
                    Some(match engine.load_snapshot(&repo_path, limit) {
                        Ok(snap) => {
                            let layout =
                                CommitGraphLayout::build_with_rules(&snap.commits, &task.ref_rules);
                            Ok((snap, layout))
                        }
                        Err(e) => Err(e.to_string()),
                    })
                } else {
                    None
                };

                let records = std::mem::take(&mut engine.command_log);
                let _ = tx.send(JobEnvelope {
                    job_id: task.job_id,
                    slot: JobSlot::RepoRefresh,
                    scope: task.scope,
                    cancel: CancellationToken::new(),
                    output: JobOutput::MutationCompleted {
                        repo: repo_path,
                        action_label: task.action_label,
                        ok_toast: task.ok_toast,
                        op_result: op_res,
                        snapshot_result,
                        command_records: records,
                        post_hint: task.post_hint,
                        opened_repo,
                        undo_record: undo_record.map(Box::new),
                        is_undo_restore,
                        clear_undo_stack,
                    },
                });
                task.ctx.request_repaint();
            }
        })
        .ok()
}

impl JobScheduler {
    #[cfg_attr(not(feature = "demo"), allow(dead_code))]
    pub(crate) fn dispatch_startup_discover(
        &mut self,
        ctx: &egui::Context,
        roots: Vec<PathBuf>,
        demo_sample_repo: Option<PathBuf>,
    ) -> u64 {
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(
            JobSlot::RepoDiscover,
            tr.job_discovering_repos,
            self.timeouts.local_git,
        );
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut found = Vec::new();
            #[cfg_attr(not(feature = "demo"), allow(unused_mut))]
            let mut err_msg = None;
            if let Ok(cwd) = std::env::current_dir() {
                for ancestor in cwd.ancestors() {
                    if ancestor.join(".git").exists() {
                        found.push(ancestor.to_path_buf());
                        break;
                    }
                }
            }
            if found.is_empty() {
                for root in roots {
                    if cancel.is_cancelled() {
                        return;
                    }
                    if root.is_dir() {
                        found.extend(GitEngine::discover_repositories(&root, 2));
                    }
                }
            }
            if found.is_empty()
                && let Some(sample) = demo_sample_repo
            {
                #[cfg(feature = "demo")]
                match GitEngine::ensure_sample_repository(&sample) {
                    Ok(()) => found.push(sample),
                    Err(e) => err_msg = Some(format!("{}: {e}", tr.job_create_sample_failed)),
                }
                #[cfg(not(feature = "demo"))]
                let _ = sample;
            }
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::RepoDiscover,
                scope: JobScope::Global,
                cancel,
                output: JobOutput::StartupReposDiscovered {
                    repos: found,
                    error: err_msg,
                },
            });
            ctx.request_repaint();
        });
        job_id
    }

    pub(crate) fn dispatch_scan_folder(&mut self, ctx: &egui::Context, parent: PathBuf) -> u64 {
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(
            JobSlot::RepoDiscover,
            tr.job_scanning_folder,
            self.timeouts.local_git,
        );
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let found = GitEngine::discover_repositories(&parent, 3);
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::RepoDiscover,
                scope: JobScope::Global,
                cancel,
                output: JobOutput::ScanReposDiscovered {
                    parent,
                    repos: found,
                },
            });
            ctx.request_repaint();
        });
        job_id
    }

    pub(crate) fn dispatch_load_snapshot(
        &mut self,
        ctx: &egui::Context,
        repo: PathBuf,
        ref_rules: Vec<CompiledRefGroupRule>,
        max_commits: usize,
    ) -> u64 {
        let limit = max_commits.max(1);
        self.log_max_commits = limit;
        let gen_id = self.repo_generation;
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(
            JobSlot::RepoRefresh,
            tr.job_refreshing_repo,
            self.timeouts.local_git,
        );
        let tx = self.tx.clone();
        let suppress = Arc::clone(&self.fs_suppress_handle);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if cancel.is_cancelled() {
                return;
            }
            FsWatcher::suppress_handle_for(&suppress, Duration::from_millis(350));
            let mut engine = GitEngine::new();
            let result = match engine.load_snapshot(&repo, limit) {
                Ok(snap) => {
                    if cancel.is_cancelled() {
                        return;
                    }
                    let layout = CommitGraphLayout::build_with_rules(&snap.commits, &ref_rules);
                    Ok((snap, layout))
                }
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::RepoRefresh,
                scope: JobScope::RepoScoped(gen_id),
                cancel,
                output: JobOutput::SnapshotLoaded {
                    repo,
                    result,
                    command_records: engine.command_log,
                },
            });
            ctx.request_repaint();
        });
        job_id
    }

    pub(crate) fn dispatch_local_mutation(
        &mut self,
        ctx: &egui::Context,
        op: LocalGitOp,
        ref_rules: Vec<CompiledRefGroupRule>,
        action_label: impl Into<String>,
        ok_toast: impl Into<String>,
        post_hint: MutationPostHint,
    ) -> u64 {
        let scope = if matches!(
            op,
            LocalGitOp::InitAndOpenRepo { .. } | LocalGitOp::OpenDroppedRepo { .. }
        ) {
            JobScope::Global
        } else {
            JobScope::RepoScoped(self.repo_generation)
        };
        let label = action_label.into();
        if let Some(prev) = self.slots[JobSlot::RepoRefresh.index()].take() {
            prev.cancel.cancel();
        }
        let job_id = self.next_job_id.fetch_add(1, Ordering::Relaxed);
        self.slots[JobSlot::RepoRefresh.index()] = Some(ActiveSlotState {
            job_id,
            label: label.clone(),
            started_at: Instant::now(),
            timeout: self.timeouts.local_git,
            cancel: CancellationToken::new(),
        });
        if let Some(mut_tx) = &self.mutation_tx {
            let _ = mut_tx.send(LocalMutationTask {
                job_id,
                scope,
                lang: self.lang,
                op,
                ref_rules,
                max_commits: self.log_max_commits,
                post_hint,
                ok_toast: ok_toast.into(),
                action_label: label,
                ctx: ctx.clone(),
            });
        }
        job_id
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_working_tree_diff(
        &mut self,
        ctx: &egui::Context,
        repo: PathBuf,
        path: String,
        staged: bool,
        compact: bool,
        expanded_blocks: std::collections::HashSet<usize>,
        ignore_ws: IgnoreWhitespace,
    ) -> u64 {
        let gen_id = self.repo_generation;
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(
            JobSlot::FileDiff,
            format!("{}: {path}", tr.job_loading_diff),
            self.timeouts.local_git,
        );
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if cancel.is_cancelled() {
                return;
            }
            let mut engine = GitEngine::new();
            let diff = match engine.read_file_pair(&repo, &path, staged) {
                Ok((old_fc, new_fc)) => {
                    if cancel.is_cancelled() {
                        return;
                    }
                    let meta = DiffPairMeta::from_contents_for_path(&path, &old_fc, &new_fc);
                    let doc = if meta.any_binary() {
                        FileDiffDocument {
                            file_path: path.clone(),
                            eol_label: tr.bin_fmt_generic.to_string(),
                            ignore_ws,
                            ..Default::default()
                        }
                    } else {
                        FileDiffDocument::compute_from_contents(
                            &path, &old_fc, &new_fc, 3, ignore_ws,
                        )
                    };
                    let sbs = if meta.any_binary() {
                        Vec::new()
                    } else {
                        doc.build_side_by_side_rows(&expanded_blocks, compact)
                    };
                    Ok((doc, sbs, meta))
                }
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::FileDiff,
                scope: JobScope::RepoScoped(gen_id),
                cancel,
                output: JobOutput::WorkingDiffLoaded {
                    path,
                    staged,
                    diff,
                    command_records: engine.command_log,
                },
            });
            ctx.request_repaint();
        });
        job_id
    }

    pub(crate) fn dispatch_load_index_editor(
        &mut self,
        ctx: &egui::Context,
        repo: PathBuf,
        path: String,
    ) -> u64 {
        let gen_id = self.repo_generation;
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(
            JobSlot::IndexEditor,
            format!("{}: {path}", tr.job_loading_index_editor),
            self.timeouts.local_git,
        );
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if cancel.is_cancelled() {
                return;
            }
            let mut engine = GitEngine::new();
            let staged_buf = match cg_git::normalize_repo_rel_posix(&path) {
                Ok(rel) => engine
                    .run_git(&repo, &["show", &format!(":{rel}")])
                    .or_else(|_| engine.run_git(&repo, &["show", &format!("HEAD:{rel}")]))
                    .unwrap_or_default(),
                Err(_) => String::new(),
            };
            if cancel.is_cancelled() {
                return;
            }
            let worktree_buf = cg_git::resolve_repo_subpath(&repo, &path)
                .ok()
                .and_then(|safe_path| std::fs::read_to_string(safe_path).ok())
                .unwrap_or_default();
            if cancel.is_cancelled() {
                return;
            }
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::IndexEditor,
                scope: JobScope::RepoScoped(gen_id),
                cancel,
                output: JobOutput::IndexEditorLoaded {
                    path,
                    staged_buf,
                    worktree_buf,
                    command_records: engine.command_log,
                },
            });
            ctx.request_repaint();
        });
        job_id
    }

    pub(crate) fn dispatch_load_commit_details(
        &mut self,
        ctx: &egui::Context,
        repo: PathBuf,
        oid: String,
        ignore_ws: IgnoreWhitespace,
    ) -> u64 {
        let gen_id = self.repo_generation;
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(
            JobSlot::CommitDetails,
            tr.job_loading_commit_details,
            self.timeouts.local_git,
        );
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if cancel.is_cancelled() {
                return;
            }
            let mut engine = GitEngine::new();
            let result = match engine.inspect_commit_details(&repo, &oid) {
                Ok((body, files)) => {
                    if cancel.is_cancelled() {
                        return;
                    }
                    let first_diff = files.first().and_then(|first| {
                        let (old_fc, new_fc) =
                            engine.read_commit_file_pair(&repo, &oid, &first.path).ok()?;
                        let meta =
                            DiffPairMeta::from_contents_for_path(&first.path, &old_fc, &new_fc);
                        let doc = build_commit_diff_doc(
                            &first.path,
                            &old_fc,
                            &new_fc,
                            &meta,
                            ignore_ws,
                            tr,
                        );
                        Some((first.path.clone(), doc, meta))
                    });
                    Ok((body, files, first_diff))
                }
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::CommitDetails,
                scope: JobScope::RepoScoped(gen_id),
                cancel,
                output: JobOutput::CommitDetailsLoaded {
                    oid,
                    result,
                    command_records: engine.command_log,
                },
            });
            ctx.request_repaint();
        });
        job_id
    }

    pub(crate) fn dispatch_load_commit_file_diff(
        &mut self,
        ctx: &egui::Context,
        repo: PathBuf,
        oid: String,
        path: String,
        ignore_ws: IgnoreWhitespace,
    ) -> u64 {
        let gen_id = self.repo_generation;
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(
            JobSlot::CommitFileDiff,
            format!("{}: {path}", tr.job_loading_commit_diff),
            self.timeouts.local_git,
        );
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if cancel.is_cancelled() {
                return;
            }
            let mut engine = GitEngine::new();
            let result = match engine.read_commit_file_pair(&repo, &oid, &path) {
                Ok((old_fc, new_fc)) => {
                    let meta = DiffPairMeta::from_contents_for_path(&path, &old_fc, &new_fc);
                    let doc =
                        build_commit_diff_doc(&path, &old_fc, &new_fc, &meta, ignore_ws, tr);
                    Ok((doc, meta))
                }
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::CommitFileDiff,
                scope: JobScope::RepoScoped(gen_id),
                cancel,
                output: JobOutput::CommitFileDiffLoaded {
                    oid,
                    path,
                    result,
                    command_records: engine.command_log,
                },
            });
            ctx.request_repaint();
        });
        job_id
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_load_conflict_doc(
        &mut self,
        ctx: &egui::Context,
        repo: PathBuf,
        path: String,
        head_branch: String,
        head_oid: String,
        is_conflicted_in_index: bool,
        local_branches: Vec<(String, String, bool)>,
    ) -> u64 {
        let gen_id = self.repo_generation;
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(
            JobSlot::ConflictDoc,
            format!("{}: {path}", tr.job_loading_conflict_solver),
            self.timeouts.local_git,
        );
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if cancel.is_cancelled() {
                return;
            }
            let mut engine = GitEngine::new();
            let doc = load_conflict_document_worker(
                &mut engine,
                &repo,
                &path,
                &head_branch,
                &head_oid,
                is_conflicted_in_index,
                &local_branches,
                tr,
            );
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::ConflictDoc,
                scope: JobScope::RepoScoped(gen_id),
                cancel,
                output: JobOutput::ConflictDocLoaded {
                    doc,
                    command_records: engine.command_log,
                },
            });
            ctx.request_repaint();
        });
        job_id
    }

    pub(crate) fn dispatch_deepgit(
        &mut self,
        ctx: &egui::Context,
        repo: PathBuf,
        path: String,
        start_line: usize,
        end_line: usize,
    ) -> u64 {
        let gen_id = self.repo_generation;
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(
            JobSlot::DeepGit,
            format!("{}: {path}", tr.job_deepgit_trace),
            self.timeouts.local_git,
        );
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if cancel.is_cancelled() {
                return;
            }
            let mut engine = GitEngine::new();
            let blame_res = DeepGitEngine::blame_file(&mut engine, &repo, &path)
                .map_err(|e| e.to_string());
            if cancel.is_cancelled() {
                return;
            }
            let (s_ln, e_ln) = match &blame_res {
                Ok(b) => {
                    let max_ln = b.len().max(1);
                    let s = start_line.clamp(1, max_ln);
                    let e = end_line.max(s).min(max_ln);
                    (s, e)
                }
                Err(_) => (start_line.max(1), end_line.max(start_line.max(1))),
            };
            let origin_res =
                DeepGitEngine::trace_code_origin(&mut engine, &repo, &path, s_ln, e_ln)
                    .map_err(|e| e.to_string());
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::DeepGit,
                scope: JobScope::RepoScoped(gen_id),
                cancel,
                output: JobOutput::DeepGitLoaded {
                    path,
                    start_line: s_ln,
                    end_line: e_ln,
                    blame_res,
                    origin_res,
                    command_records: engine.command_log,
                },
            });
            ctx.request_repaint();
        });
        job_id
    }

    pub(crate) fn dispatch_load_reflog(
        &mut self,
        ctx: &egui::Context,
        repo: PathBuf,
        limit: usize,
    ) -> u64 {
        let gen_id = self.repo_generation;
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(
            JobSlot::Reflog,
            tr.job_loading_reflog,
            self.timeouts.local_git,
        );
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if cancel.is_cancelled() {
                return;
            }
            let mut engine = GitEngine::new();
            let result = engine.load_reflog(&repo, limit).map_err(|e| e.to_string());
            if cancel.is_cancelled() {
                return;
            }
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::Reflog,
                scope: JobScope::RepoScoped(gen_id),
                cancel,
                output: JobOutput::ReflogLoaded {
                    repo,
                    result,
                    command_records: engine.command_log,
                },
            });
            ctx.request_repaint();
        });
        job_id
    }

    pub(crate) fn dispatch_load_interactive_rebase_commits(
        &mut self,
        ctx: &egui::Context,
        repo: PathBuf,
        base_ref: String,
    ) -> u64 {
        let gen_id = self.repo_generation;
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(
            JobSlot::InteractiveRebasePrep,
            format!("{} {base_ref}...", tr.job_loading_commits_since),
            self.timeouts.local_git,
        );
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if cancel.is_cancelled() {
                return;
            }
            let mut engine = GitEngine::new();
            let result = engine
                .load_commits_for_interactive_rebase(&repo, &base_ref)
                .map_err(|e| e.to_string());
            if cancel.is_cancelled() {
                return;
            }
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::InteractiveRebasePrep,
                scope: JobScope::RepoScoped(gen_id),
                cancel,
                output: JobOutput::InteractiveRebaseCommitsLoaded {
                    repo,
                    base_ref,
                    result,
                    command_records: engine.command_log,
                },
            });
            ctx.request_repaint();
        });
        job_id
    }

    pub(crate) fn dispatch_remote_op(
        &mut self,
        ctx: &egui::Context,
        op: RemoteGitOp,
        label: impl Into<String>,
    ) -> Option<u64> {
        if self.is_slot_busy(JobSlot::RemoteOp) {
            return None;
        }
        let gen_id = self.repo_generation;
        let repo = op.repo().to_path_buf();
        let mutates_history = op.mutates_local_history();
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(
            JobSlot::RemoteOp,
            label,
            self.timeouts.remote_network,
        );
        let tx = self.tx.clone();
        let suppress = Arc::clone(&self.fs_suppress_handle);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            FsWatcher::suppress_handle_for(&suppress, Duration::from_millis(350));
            let mut engine = GitEngine::new();
            let (toast, is_error, refreshed_account) = execute_remote_op(&mut engine, op, tr);
            FsWatcher::suppress_handle_for(&suppress, Duration::from_millis(350));
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::RemoteOp,
                scope: JobScope::RepoScoped(gen_id),
                cancel,
                output: JobOutput::RemoteGitCompleted {
                    repo,
                    mutates_history,
                    toast,
                    is_error,
                    command_records: engine.command_log,
                    refreshed_account,
                },
            });
            ctx.request_repaint();
        });
        Some(job_id)
    }
}

fn build_commit_diff_doc(
    path: &str,
    old_fc: &cg_git::FileContent,
    new_fc: &cg_git::FileContent,
    meta: &DiffPairMeta,
    ignore_ws: IgnoreWhitespace,
    tr: &'static cg_core::I18n,
) -> FileDiffDocument {
    if meta.any_binary() {
        FileDiffDocument {
            file_path: path.to_string(),
            eol_label: tr.bin_fmt_generic.to_string(),
            ignore_ws,
            ..Default::default()
        }
    } else {
        FileDiffDocument::compute_from_contents(path, old_fc, new_fc, 3, ignore_ws)
    }
}

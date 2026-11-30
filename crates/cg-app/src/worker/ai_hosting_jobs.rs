use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use cg_core::{AiSettings, HostingAccount, HostingProviderKind};
use cg_diff::{ConflictRegion, FileDiffDocument, ThreeWayMergeDocument};
use cg_git::{CloneAuth, CloneOptions, GitEngine};
use cg_providers::{AiAssistant, MergeStrategy};
use eframe::egui;

use super::scheduler::{CancellationToken, JobEnvelope, JobOutput, JobScheduler, JobScope, JobSlot};

#[derive(Debug, Clone)]
pub(crate) enum AiJobOp {
    ComposeCommit {
        settings: AiSettings,
        files: Vec<cg_git::FileStatusEntry>,
        active_diff: Option<FileDiffDocument>,
    },
    RewordCommit {
        settings: AiSettings,
        draft: String,
    },
    TestConnection {
        settings: AiSettings,
    },
    ExplainDiff {
        settings: AiSettings,
        diff: FileDiffDocument,
        for_hosting_pr: bool,
    },
    ResolveConflictRegion {
        settings: AiSettings,
        file_path: String,
        region: ConflictRegion,
        hint: Option<String>,
    },
    ResolveAllConflicts {
        settings: AiSettings,
        doc: ThreeWayMergeDocument,
        hint: Option<String>,
    },
    ExplainCommit {
        settings: AiSettings,
        repo: Option<PathBuf>,
        oid: String,
        subject: String,
        body: String,
        files_summary: String,
    },
}

impl AiJobOp {
    fn effective_timeout(&self) -> Duration {
        let settings = match self {
            Self::ComposeCommit { settings, .. }
            | Self::RewordCommit { settings, .. }
            | Self::TestConnection { settings }
            | Self::ExplainDiff { settings, .. }
            | Self::ResolveConflictRegion { settings, .. }
            | Self::ResolveAllConflicts { settings, .. }
            | Self::ExplainCommit { settings, .. } => settings,
        };
        let per_call = settings.effective_timeout_secs();
        let retries = u64::from(settings.max_retries).saturating_add(1);
        let region_mult = match self {
            Self::ResolveAllConflicts { doc, .. } => doc.total_conflicts().clamp(1, 10) as u64,
            _ => 1,
        };
        Duration::from_secs(per_call.saturating_mul(retries).saturating_mul(region_mult) + 4)
    }
}

#[derive(Debug, Clone)]
pub(crate) enum HostingJobOp {
    VerifyAccount {
        account_idx: Option<usize>,
        acct: HostingAccount,
    },
    OAuthFlow {
        target_account_idx: Option<usize>,
        kind: HostingProviderKind,
        host_url: String,
        custom_cid: String,
        custom_csec: String,
    },
    SyncPullRequests {
        acct: HostingAccount,
        slug: String,
    },
    FetchPrDetails {
        acct: HostingAccount,
        slug: String,
        pr_number: u64,
    },
    CreatePullRequest {
        acct: HostingAccount,
        slug: String,
        title: String,
        source_branch: String,
        target_branch: String,
        description: String,
    },
    ApprovePullRequest {
        acct: HostingAccount,
        slug: String,
        pr_number: u64,
    },
    RequestChangesPullRequest {
        acct: HostingAccount,
        slug: String,
        pr_number: u64,
        body: String,
    },
    MergePullRequest {
        acct: HostingAccount,
        slug: String,
        pr_number: u64,
        strategy: MergeStrategy,
    },
    ClosePullRequest {
        acct: HostingAccount,
        slug: String,
        pr_number: u64,
    },
    AddPrComment {
        acct: HostingAccount,
        slug: String,
        pr_number: u64,
        file_path: String,
        line: usize,
        body: String,
    },
    SubmitPrReview {
        acct: HostingAccount,
        slug: String,
        pr_number: u64,
        event: cg_providers::PrReviewEvent,
        body: String,
        inline_comments: Vec<cg_providers::InlineReviewDraft>,
    },
    ReplyToPrComment {
        acct: HostingAccount,
        slug: String,
        pr_number: u64,
        thread_or_comment_id: String,
        body: String,
    },
    ListUserRepos {
        acct: HostingAccount,
    },
    SearchProviderRepos {
        acct: HostingAccount,
        query: String,
    },
    DetectCliToken {
        kind: HostingProviderKind,
        host_url: String,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum CloneJobOp {
    DiscoverSshKeys,
    TestSsh {
        target: String,
        key: Option<PathBuf>,
        accept_new: bool,
    },
    CloneRepositories {
        jobs: Vec<(String, PathBuf, CloneAuth, CloneOptions)>,
    },
}

impl JobScheduler {
    pub(crate) fn dispatch_ai_op(
        &mut self,
        ctx: &egui::Context,
        op: AiJobOp,
        label: impl Into<String>,
    ) -> Option<u64> {
        if self.is_slot_busy(JobSlot::AiOp) {
            return None;
        }
        let scope = match &op {
            AiJobOp::TestConnection { .. } => JobScope::Global,
            AiJobOp::ComposeCommit { .. }
            | AiJobOp::RewordCommit { .. }
            | AiJobOp::ExplainDiff { .. }
            | AiJobOp::ResolveConflictRegion { .. }
            | AiJobOp::ResolveAllConflicts { .. }
            | AiJobOp::ExplainCommit { .. } => JobScope::RepoScoped(self.repo_generation),
        };
        match &op {
            AiJobOp::ComposeCommit { .. } | AiJobOp::RewordCommit { .. } => {
                self.ai_commit_expected_gen = Some(self.repo_generation);
            }
            AiJobOp::ResolveConflictRegion { file_path, .. } => {
                self.ai_conflict_expected_target = Some((self.repo_generation, file_path.clone()));
            }
            AiJobOp::ResolveAllConflicts { doc, .. } => {
                self.ai_conflict_expected_target =
                    Some((self.repo_generation, doc.file_path.clone()));
            }
            _ => {}
        }
        let timeout = op.effective_timeout().max(self.timeouts.ai);
        let (job_id, cancel) = self.alloc_slot(JobSlot::AiOp, label, timeout);
        self.active_slot_is_repo_scoped[JobSlot::AiOp.index()] =
            matches!(scope, JobScope::RepoScoped(_));
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let cancel_worker = cancel.clone();
        std::thread::spawn(move || {
            let output = run_ai_job(op, &cancel_worker);
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::AiOp,
                scope,
                cancel,
                output,
            });
            ctx.request_repaint();
        });
        Some(job_id)
    }

    pub(crate) fn dispatch_hosting_op(
        &mut self,
        ctx: &egui::Context,
        op: HostingJobOp,
        label: impl Into<String>,
    ) -> Option<u64> {
        if self.is_slot_busy(JobSlot::HostingSync) {
            return None;
        }
        let scope = match &op {
            HostingJobOp::SyncPullRequests { .. }
            | HostingJobOp::FetchPrDetails { .. }
            | HostingJobOp::CreatePullRequest { .. }
            | HostingJobOp::ApprovePullRequest { .. }
            | HostingJobOp::RequestChangesPullRequest { .. }
            | HostingJobOp::MergePullRequest { .. }
            | HostingJobOp::ClosePullRequest { .. }
            | HostingJobOp::AddPrComment { .. }
            | HostingJobOp::SubmitPrReview { .. }
            | HostingJobOp::ReplyToPrComment { .. } => JobScope::RepoScoped(self.repo_generation),
            HostingJobOp::VerifyAccount { .. }
            | HostingJobOp::OAuthFlow { .. }
            | HostingJobOp::ListUserRepos { .. }
            | HostingJobOp::SearchProviderRepos { .. }
            | HostingJobOp::DetectCliToken { .. } => JobScope::Global,
        };
        let timeout = match &op {
            HostingJobOp::OAuthFlow { .. } => Duration::from_secs(125),
            _ => self.timeouts.hosting,
        };
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(JobSlot::HostingSync, label, timeout);
        self.active_slot_is_repo_scoped[JobSlot::HostingSync.index()] =
            matches!(scope, JobScope::RepoScoped(_));
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let cancel_worker = cancel.clone();
        std::thread::spawn(move || {
            let output = super::hosting_jobs::run_hosting_job(op, &cancel_worker, tr);
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::HostingSync,
                scope,
                cancel,
                output,
            });
            ctx.request_repaint();
        });
        Some(job_id)
    }

    pub(crate) fn dispatch_clone_op(
        &mut self,
        ctx: &egui::Context,
        op: CloneJobOp,
        label: impl Into<String>,
    ) -> Option<u64> {
        if self.is_slot_busy(JobSlot::CloneOp) {
            return None;
        }
        let timeout = match op {
            CloneJobOp::DiscoverSshKeys => self.timeouts.local_git,
            _ => self.timeouts.remote_network,
        };
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(JobSlot::CloneOp, label, timeout);
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let output = run_clone_job(op, &cancel, tr);
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::CloneOp,
                scope: JobScope::Global,
                cancel,
                output,
            });
            ctx.request_repaint();
        });
        Some(job_id)
    }
}

fn run_ai_job(op: AiJobOp, cancel: &CancellationToken) -> JobOutput {
    let cancel_atomic = cancel.as_atomic();
    match op {
        AiJobOp::ComposeCommit {
            settings,
            files,
            active_diff,
        } => {
            let provider_label = settings.provider.label().to_string();
            let model = settings.model.clone();
            let result = AiAssistant::compose_commit_message_with_cancel(
                &settings,
                &files,
                active_diff.as_ref(),
                cancel_atomic,
            )
            .map_err(|e| e.to_string());
            JobOutput::AiCommitMessage {
                result,
                provider_label,
                model,
            }
        }
        AiJobOp::RewordCommit { settings, draft } => {
            let provider_label = settings.provider.label().to_string();
            let model = settings.model.clone();
            let result =
                AiAssistant::reword_commit_message_with_cancel(&settings, &draft, cancel_atomic)
                    .map_err(|e| e.to_string());
            JobOutput::AiCommitMessage {
                result,
                provider_label,
                model,
            }
        }
        AiJobOp::TestConnection { settings } => {
            let provider_label = settings.provider.label().to_string();
            let model = settings.model.clone();
            let result = AiAssistant::test_connection_with_cancel(&settings, cancel_atomic)
                .map_err(|e| e.to_string());
            JobOutput::AiTestConnection {
                result,
                provider_label,
                model,
            }
        }
        AiJobOp::ExplainDiff {
            settings,
            diff,
            for_hosting_pr,
        } => {
            let provider_label = settings.provider.label().to_string();
            let model = settings.model.clone();
            let file_path = diff.file_path.clone();
            let result =
                AiAssistant::explain_diff_with_cancel(&settings, &diff, cancel_atomic)
                    .map_err(|e| e.to_string());
            JobOutput::AiDiffExplained {
                file_path,
                for_hosting_pr,
                result,
                provider_label,
                model,
            }
        }
        AiJobOp::ResolveConflictRegion {
            settings,
            file_path,
            region,
            hint,
        } => {
            let provider_label = settings.provider.label().to_string();
            let model = settings.model.clone();
            let result = AiAssistant::resolve_conflict_region_with_cancel(
                &settings,
                &file_path,
                &region,
                hint.as_deref().filter(|h| !h.trim().is_empty()),
                cancel_atomic,
            )
            .map_err(|e| e.to_string());
            JobOutput::AiConflictRegionResolved {
                conflict_id: region.id,
                result,
                provider_label,
                model,
            }
        }
        AiJobOp::ResolveAllConflicts {
            settings,
            doc,
            hint,
        } => {
            let provider_label = settings.provider.label().to_string();
            let model = settings.model.clone();
            let result = AiAssistant::resolve_all_conflicts_in_document_with_cancel(
                &settings,
                &doc,
                hint.as_deref().filter(|h| !h.trim().is_empty()),
                cancel_atomic,
            )
            .map_err(|e| e.to_string());
            JobOutput::AiConflictDocumentResolved {
                result,
                provider_label,
                model,
            }
        }
        AiJobOp::ExplainCommit {
            settings,
            repo,
            oid,
            subject,
            body,
            files_summary,
        } => run_ai_explain_commit(settings, repo, oid, subject, body, files_summary, cancel_atomic),
    }
}

fn run_ai_explain_commit(
    settings: AiSettings,
    repo: Option<PathBuf>,
    oid: String,
    subject: String,
    mut body: String,
    mut files_summary: String,
    cancel: &AtomicBool,
) -> JobOutput {
    if body.is_empty()
        && files_summary.is_empty()
        && let Some(repo_path) = repo
    {
        let mut engine = GitEngine::new();
        if let Ok((b, files)) = engine.inspect_commit_details(&repo_path, &oid) {
            body = b;
            files_summary = files
                .iter()
                .map(|f| format!("[{}] {} (+{} -{})", f.status, f.path, f.additions, f.deletions))
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
    let result = AiAssistant::explain_commit_with_cancel(
        &settings,
        &oid,
        &subject,
        &body,
        &files_summary,
        cancel,
    )
    .map_err(|e| e.to_string());
    JobOutput::AiCommitExplained { oid, result }
}

fn run_clone_job(
    op: CloneJobOp,
    cancel: &CancellationToken,
    tr: &'static cg_core::I18n,
) -> JobOutput {
    match op {
        CloneJobOp::DiscoverSshKeys => JobOutput::CloneSshKeysDiscovered {
            keys: GitEngine::discover_ssh_keys(),
        },
        CloneJobOp::TestSsh {
            target,
            key,
            accept_new,
        } => match GitEngine::test_ssh_connection(&target, key.as_deref(), accept_new) {
            Ok(msg) => JobOutput::CloneSshTestCompleted {
                ok: true,
                status_message: msg,
            },
            Err(e) => JobOutput::CloneSshTestCompleted {
                ok: false,
                status_message: format!("{e}"),
            },
        },
        CloneJobOp::CloneRepositories { jobs } => {
            let mut cloned_paths = Vec::new();
            let mut errors = Vec::new();
            for (url, dest, auth, opts) in jobs {
                if cancel.is_cancelled() {
                    break;
                }
                if let Some(parent) = dest.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                match GitEngine::clone_repository(&url, &dest, &auth, &opts) {
                    Ok(_) => cloned_paths.push(dest),
                    Err(e) => errors.push(format!("{url}: {e}")),
                }
            }
            let toast = if errors.is_empty() {
                if cloned_paths.len() == 1 {
                    format!("{} {}", tr.job_cloned_one, cloned_paths[0].display())
                } else {
                    format!("{} ({})", tr.job_cloned_many, cloned_paths.len())
                }
            } else if !cloned_paths.is_empty() {
                format!(
                    "{}: {} / {} — {}",
                    tr.job_cloned_partial,
                    cloned_paths.len(),
                    errors.len(),
                    errors.join(" | ")
                )
            } else {
                format!("{}: {}", tr.job_clone_failed, errors.join(" | "))
            };
            JobOutput::CloneRepositoriesCompleted {
                cloned_paths,
                errors,
                toast,
            }
        }
    }
}

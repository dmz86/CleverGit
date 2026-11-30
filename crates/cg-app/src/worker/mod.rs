pub(crate) mod ai_hosting_jobs;
pub(crate) mod auto_fetch;
#[cfg(test)]
mod auto_fetch_tests;
pub(crate) mod config_saver;
pub(crate) mod fs_watcher;
pub(crate) mod git_jobs;
pub(crate) mod git_ops;
pub(crate) mod git_ops_workflows;
pub(crate) mod hosting_jobs;
pub(crate) mod parity_jobs;
pub(crate) mod parity_jobs_exec;
pub(crate) mod scheduler;
#[cfg(test)]
mod scheduler_tests;
pub(crate) mod ssh_monorepo_jobs;
pub(crate) mod stack_jobs;
pub(crate) mod undo_capture;

pub(crate) use ai_hosting_jobs::{AiJobOp, CloneJobOp, HostingJobOp};
pub(crate) use auto_fetch::AutoFetchManager;
pub(crate) use config_saver::ConfigSaveManager;
pub(crate) use fs_watcher::FsWatcher;
pub(crate) use git_ops::{LocalGitOp, MutationPostHint, RemoteGitOp};
pub(crate) use scheduler::JobSlot;
pub(crate) use scheduler::{DialogTarget, JobOutput, JobScheduler};

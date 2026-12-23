use crate::git::graph::{compute_graph, GraphRow};
use crate::git::{
    runner, BlameLine, BranchStatsResult, CommitDetails, CommitInfo, CommitStats, DiffData,
    MultiCommitSummary, RepoSnapshot,
};
use crate::theme::ThemeMode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Log,
    BranchStats,
    LocalChanges,
    Stashes,
    FileHistory,
    Blame,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffMode {
    SideBySide,
    Unified,
}

fn default_auto_fetch_minutes() -> u64 {
    10
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub theme: ThemeMode,
    pub diff_mode: DiffMode,
    pub recent_repos: Vec<String>,
    pub max_commits: usize,
    #[serde(default)]
    pub open_repos: Vec<String>,
    #[serde(default)]
    pub active_repo_index: usize,
    #[serde(default = "default_auto_fetch_minutes")]
    pub auto_fetch_minutes: u64,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            diff_mode: DiffMode::SideBySide,
            recent_repos: Vec::new(),
            max_commits: 2000,
            open_repos: Vec::new(),
            active_repo_index: 0,
            auto_fetch_minutes: 10,
        }
    }
}

impl AppConfig {
    fn config_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("LWGit").join("config.json"))
    }

    pub fn load() -> Self {
        Self::config_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Some(p) = Self::config_path() {
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string_pretty(self) {
                let _ = std::fs::write(p, json);
            }
        }
    }

    pub fn push_recent(&mut self, path: &str) {
        self.recent_repos.retain(|p| p != path);
        self.recent_repos.insert(0, path.to_string());
        self.recent_repos.truncate(12);
        self.save();
    }
}

pub enum WorkerTask {
    LoadRepo {
        path: String,
        max_commits: usize,
        branch_filter: Option<String>,
        path_filter: Option<String>,
    },
    LoadCommitDetails {
        repo_path: String,
        hash: String,
    },
    LoadMultiCommitSummary {
        repo_path: String,
        hashes: Vec<String>,
    },
    LoadBranchStats {
        repo_path: String,
        target_branch: String,
        base_branch: Option<String>,
    },
    LoadBranchFileDiff {
        repo_path: String,
        target_branch: String,
        base_branch: Option<String>,
        file_path: String,
    },
    LoadCommitFileDiff {
        repo_path: String,
        hash: String,
        file_path: String,
    },
    LoadLocalFileDiff {
        repo_path: String,
        file_path: String,
        staged: bool,
        untracked: bool,
    },
    LoadStashDiff {
        repo_path: String,
        stash_ref: String,
    },
    LoadFileHistory {
        repo_path: String,
        file_path: String,
    },
    LoadBlame {
        repo_path: String,
        file_path: String,
        rev: Option<String>,
    },
    RunGitAction {
        repo_path: String,
        label: String,
        action: GitAction,
    },
}

pub enum StatsTask {
    LoadAllCommitStats {
        repo_path: String,
        max_commits: usize,
        branch_filter: Option<String>,
    },
}

pub enum GitAction {
    Fetch,
    Pull,
    Push,
    Checkout(String),
    CreateBranch { name: String, start_point: String },
    CherryPick(String),
    Reset { mode: String, hash: String },
    StageFile(String),
    UnstageFile(String),
    DiscardFile { path: String, untracked: bool },
    StageAll,
    UnstageAll,
    Commit { message: String, amend: bool },
    StashPush { message: String, include_untracked: bool },
    StashApply(String),
    StashPop(String),
    StashDrop(String),
}

pub enum WorkerEvent {
    RepoLoaded(Result<(RepoSnapshot, Vec<GraphRow>), String>),
    CommitStatsLoaded(Result<HashMap<String, CommitStats>, String>),
    CommitDetailsLoaded(Result<CommitDetails, String>),
    MultiCommitSummaryLoaded(Result<MultiCommitSummary, String>),
    BranchStatsLoaded(Result<BranchStatsResult, String>),
    DiffLoaded {
        cache_key: Option<(String, String)>,
        result: Result<DiffData, String>,
    },
    FileHistoryLoaded {
        file_path: String,
        result: Result<Vec<CommitInfo>, String>,
    },
    BlameLoaded {
        file_path: String,
        result: Result<Vec<BlameLine>, String>,
    },
    ActionFinished {
        label: String,
        result: Result<String, String>,
    },
    AutoFetchFinished(Result<String, String>),
}

pub struct BackgroundWorker {
    tx: Sender<WorkerTask>,
    stats_tx: Sender<StatsTask>,
    ev_tx: Sender<WorkerEvent>,
    rx: Receiver<WorkerEvent>,
}

impl BackgroundWorker {
    pub fn spawn() -> Self {
        let (task_tx, task_rx) = mpsc::channel::<WorkerTask>();
        let (stats_tx, stats_rx) = mpsc::channel::<StatsTask>();
        let (ev_tx, ev_rx) = mpsc::channel::<WorkerEvent>();

        // Thread 1: Interactive worker with latest-wins coalescing for fast commit/diff clicking.
        let ev_tx_main = ev_tx.clone();
        thread::spawn(move || {
            let mut pending: Vec<WorkerTask> = Vec::new();
            loop {
                if pending.is_empty() {
                    match task_rx.recv() {
                        Ok(t) => pending.push(t),
                        Err(_) => break,
                    }
                }
                while let Ok(t) = task_rx.try_recv() {
                    pending.push(t);
                }

                // Coalesce stale interactive preview requests (keep only the latest).
                let mut coalesced: Vec<WorkerTask> = Vec::with_capacity(pending.len());
                let last_details_idx = pending
                    .iter()
                    .rposition(|t| matches!(t, WorkerTask::LoadCommitDetails { .. }));
                let last_diff_idx = pending
                    .iter()
                    .rposition(|t| matches!(t, WorkerTask::LoadCommitFileDiff { .. }));
                let last_multi_idx = pending
                    .iter()
                    .rposition(|t| matches!(t, WorkerTask::LoadMultiCommitSummary { .. }));

                for (idx, t) in pending.drain(..).enumerate() {
                    let skip = match &t {
                        WorkerTask::LoadCommitDetails { .. } => last_details_idx != Some(idx),
                        WorkerTask::LoadCommitFileDiff { .. } => last_diff_idx != Some(idx),
                        WorkerTask::LoadMultiCommitSummary { .. } => last_multi_idx != Some(idx),
                        _ => false,
                    };
                    if !skip {
                        coalesced.push(t);
                    }
                }

                for task in coalesced {
                    let ev = match task {
                        WorkerTask::LoadRepo {
                            path,
                            max_commits,
                            branch_filter,
                            path_filter,
                        } => {
                            let res = runner::load_snapshot(
                                &path,
                                max_commits,
                                branch_filter.as_deref(),
                                path_filter.as_deref(),
                            )
                            .map(|snap| {
                                let graph = compute_graph(&snap.commits);
                                (snap, graph)
                            });
                            WorkerEvent::RepoLoaded(res)
                        }
                        WorkerTask::LoadCommitDetails { repo_path, hash } => {
                            WorkerEvent::CommitDetailsLoaded(runner::load_commit_details(
                                &repo_path, &hash,
                            ))
                        }
                        WorkerTask::LoadMultiCommitSummary { repo_path, hashes } => {
                            WorkerEvent::MultiCommitSummaryLoaded(
                                runner::load_multi_commit_summary(&repo_path, &hashes),
                            )
                        }
                        WorkerTask::LoadBranchStats {
                            repo_path,
                            target_branch,
                            base_branch,
                        } => WorkerEvent::BranchStatsLoaded(runner::load_branch_stats(
                            &repo_path,
                            &target_branch,
                            base_branch.as_deref(),
                        )),
                        WorkerTask::LoadBranchFileDiff {
                            repo_path,
                            target_branch,
                            base_branch,
                            file_path,
                        } => WorkerEvent::DiffLoaded {
                            cache_key: None,
                            result: runner::load_branch_file_diff(
                                &repo_path,
                                &target_branch,
                                base_branch.as_deref(),
                                &file_path,
                            ),
                        },
                        WorkerTask::LoadCommitFileDiff {
                            repo_path,
                            hash,
                            file_path,
                        } => WorkerEvent::DiffLoaded {
                            cache_key: Some((hash.clone(), file_path.clone())),
                            result: runner::load_commit_file_diff(&repo_path, &hash, &file_path),
                        },
                        WorkerTask::LoadLocalFileDiff {
                            repo_path,
                            file_path,
                            staged,
                            untracked,
                        } => WorkerEvent::DiffLoaded {
                            cache_key: None,
                            result: runner::load_local_file_diff(
                                &repo_path, &file_path, staged, untracked,
                            ),
                        },
                        WorkerTask::LoadStashDiff {
                            repo_path,
                            stash_ref,
                        } => WorkerEvent::DiffLoaded {
                            cache_key: None,
                            result: runner::load_stash_diff(&repo_path, &stash_ref),
                        },
                        WorkerTask::LoadFileHistory {
                            repo_path,
                            file_path,
                        } => WorkerEvent::FileHistoryLoaded {
                            result: runner::load_file_history(&repo_path, &file_path),
                            file_path,
                        },
                        WorkerTask::LoadBlame {
                            repo_path,
                            file_path,
                            rev,
                        } => WorkerEvent::BlameLoaded {
                            result: runner::load_blame(&repo_path, &file_path, rev.as_deref()),
                            file_path,
                        },
                        WorkerTask::RunGitAction {
                            repo_path,
                            label,
                            action,
                        } => {
                            let result = match action {
                                GitAction::Fetch => runner::fetch_all(&repo_path),
                                GitAction::Pull => runner::pull_current(&repo_path),
                                GitAction::Push => runner::push_current(&repo_path),
                                GitAction::Checkout(target) => {
                                    runner::checkout_ref(&repo_path, &target)
                                }
                                GitAction::CreateBranch { name, start_point } => {
                                    runner::create_branch(&repo_path, &name, &start_point)
                                }
                                GitAction::CherryPick(hash) => {
                                    runner::cherry_pick(&repo_path, &hash)
                                }
                                GitAction::Reset { mode, hash } => {
                                    runner::reset_commit(&repo_path, &mode, &hash)
                                }
                                GitAction::StageFile(p) => runner::stage_file(&repo_path, &p),
                                GitAction::UnstageFile(p) => runner::unstage_file(&repo_path, &p),
                                GitAction::DiscardFile { path, untracked } => {
                                    runner::discard_file(&repo_path, &path, untracked)
                                }
                                GitAction::StageAll => runner::stage_all(&repo_path),
                                GitAction::UnstageAll => runner::unstage_all(&repo_path),
                                GitAction::Commit { message, amend } => {
                                    runner::commit_staged(&repo_path, &message, amend)
                                }
                                GitAction::StashPush {
                                    message,
                                    include_untracked,
                                } => runner::stash_push(&repo_path, &message, include_untracked),
                                GitAction::StashApply(r) => runner::stash_apply(&repo_path, &r),
                                GitAction::StashPop(r) => runner::stash_pop(&repo_path, &r),
                                GitAction::StashDrop(r) => runner::stash_drop(&repo_path, &r),
                            };
                            WorkerEvent::ActionFinished { label, result }
                        }
                    };
                    if ev_tx_main.send(ev).is_err() {
                        return;
                    }
                }
            }
        });

        // Thread 2: Dedicated background stats thread so loading commit line counts
        // never blocks interactive clicking or diff rendering.
        let ev_tx_stats = ev_tx.clone();
        thread::spawn(move || {
            while let Ok(mut task) = stats_rx.recv() {
                while let Ok(newer) = stats_rx.try_recv() {
                    task = newer;
                }
                match task {
                    StatsTask::LoadAllCommitStats {
                        repo_path,
                        max_commits,
                        branch_filter,
                    } => {
                        let res = runner::load_commit_stats_map(
                            &repo_path,
                            max_commits,
                            branch_filter.as_deref(),
                        );
                        if ev_tx_stats.send(WorkerEvent::CommitStatsLoaded(res)).is_err() {
                            break;
                        }
                    }
                }
            }
        });

        Self {
            tx: task_tx,
            stats_tx,
            ev_tx,
            rx: ev_rx,
        }
    }

    /// Runs `git fetch --all --prune` on a detached thread so network latency never blocks UI actions.
    pub fn spawn_auto_fetch(&self, repo_path: String) {
        let ev_tx = self.ev_tx.clone();
        thread::spawn(move || {
            let res = runner::fetch_all(&repo_path);
            let _ = ev_tx.send(WorkerEvent::AutoFetchFinished(res));
        });
    }

    pub fn send(&self, task: WorkerTask) {
        let _ = self.tx.send(task);
    }

    pub fn send_stats(&self, task: StatsTask) {
        let _ = self.stats_tx.send(task);
    }

    pub fn poll(&self) -> Vec<WorkerEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }
}

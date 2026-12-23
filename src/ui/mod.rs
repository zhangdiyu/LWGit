pub mod branch_stats_view;
pub mod commit_view;
pub mod diff_view;
pub mod history_blame;
pub mod log_view;
pub mod stash_view;

use crate::git::graph::GraphRow;
use crate::git::{
    BlameLine, CommitDetails, CommitInfo, CommitStats, DiffData, MultiCommitSummary, RepoSnapshot,
};
use crate::state::{
    ActiveTab, AppConfig, BackgroundWorker, GitAction, StatsTask, WorkerEvent, WorkerTask,
};
use crate::theme::{JbPalette, ThemeMode};
use crate::ui::branch_stats_view::{
    render_branch_stats_view, BranchStatsAction, BranchStatsUiState,
};
use crate::ui::commit_view::{render_commit_view, CommitUiAction, LocalCommitState};
use crate::ui::diff_view::{DiffViewerState, SyntaxHighlighter};
use crate::ui::history_blame::{
    render_blame_view, render_file_history_view, HistoryBlameAction,
};
use crate::ui::log_view::{render_log_view, LogFilterState, LogUiAction};
use crate::ui::stash_view::{render_stash_view, StashUiAction};
use eframe::egui::{self, CornerRadius, RichText, Stroke};
use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::Receiver;

fn normalize_path_key(p: &str) -> String {
    let replaced = p.trim().replace('/', "\\");
    let trimmed = if replaced.len() > 3 {
        replaced.trim_end_matches('\\')
    } else {
        replaced.as_str()
    };
    trimmed.to_ascii_lowercase()
}

/// Independent state for a single opened Git repository tab.
struct RepoTab {
    requested_path: String,
    worker: BackgroundWorker,

    active_view: ActiveTab,
    snapshot: Option<RepoSnapshot>,
    graph_rows: Vec<GraphRow>,

    // Caches for instant commit/diff revisiting
    commit_stats: HashMap<String, CommitStats>,
    commit_details_cache: HashMap<String, CommitDetails>,
    diff_cache: HashMap<(String, String), DiffData>,

    commit_details: Option<CommitDetails>,
    multi_summary: Option<MultiCommitSummary>,
    current_diff: Option<DiffData>,
    diff_state: DiffViewerState,

    log_filter: LogFilterState,
    branch_stats_state: BranchStatsUiState,
    local_state: LocalCommitState,
    selected_stash: Option<String>,

    file_history_path: Option<String>,
    file_history_commits: Vec<CommitInfo>,
    file_history_selected: Option<String>,

    blame_path: Option<String>,
    blame_lines: Vec<BlameLine>,

    new_branch_modal: Option<(String, String)>,
    discard_confirm_modal: Option<(String, bool)>,

    is_loading: bool,
    status_message: String,
    status_is_error: bool,
    last_auto_fetch: std::time::Instant,
    auto_fetch_in_flight: bool,
}

impl RepoTab {
    fn new(path: String, max_commits: usize) -> Self {
        let worker = BackgroundWorker::spawn();
        let tab = Self {
            requested_path: path.clone(),
            worker,
            active_view: ActiveTab::Log,
            snapshot: None,
            graph_rows: Vec::new(),
            commit_stats: HashMap::new(),
            commit_details_cache: HashMap::new(),
            diff_cache: HashMap::new(),
            commit_details: None,
            multi_summary: None,
            current_diff: None,
            diff_state: DiffViewerState::default(),
            log_filter: LogFilterState::default(),
            branch_stats_state: BranchStatsUiState::default(),
            local_state: LocalCommitState::default(),
            selected_stash: None,
            file_history_path: None,
            file_history_commits: Vec::new(),
            file_history_selected: None,
            blame_path: None,
            blame_lines: Vec::new(),
            new_branch_modal: None,
            discard_confirm_modal: None,
            is_loading: true,
            status_message: format!("Loading repository: {path}..."),
            status_is_error: false,
            last_auto_fetch: std::time::Instant::now(),
            auto_fetch_in_flight: false,
        };
        tab.worker.send(WorkerTask::LoadRepo {
            path,
            max_commits,
            branch_filter: None,
            path_filter: None,
        });
        tab
    }

    fn canonical_path(&self) -> &str {
        self.snapshot
            .as_ref()
            .map(|s| s.repo_path.as_str())
            .unwrap_or(&self.requested_path)
    }

    fn display_name(&self) -> String {
        if let Some(snap) = &self.snapshot {
            snap.repo_name.clone()
        } else {
            Path::new(&self.requested_path)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| self.requested_path.clone())
        }
    }

    fn matches_path(&self, candidate: &str) -> bool {
        let key = normalize_path_key(candidate);
        if normalize_path_key(&self.requested_path) == key {
            return true;
        }
        if let Some(snap) = &self.snapshot {
            if normalize_path_key(&snap.repo_path) == key {
                return true;
            }
        }
        false
    }

    fn reload_repo(&mut self, max_commits: usize) {
        let pf = (!self.log_filter.path_filter.trim().is_empty())
            .then(|| self.log_filter.path_filter.trim().to_string());
        if let Some(snap) = &self.snapshot {
            self.is_loading = true;
            self.status_is_error = false;
            self.status_message = "Refreshing repository...".to_string();
            self.worker.send(WorkerTask::LoadRepo {
                path: snap.repo_path.clone(),
                max_commits,
                branch_filter: self.log_filter.branch_filter.clone(),
                path_filter: pf,
            });
        } else {
            self.is_loading = true;
            self.status_is_error = false;
            self.status_message = format!("Loading repository: {}...", self.requested_path);
            self.worker.send(WorkerTask::LoadRepo {
                path: self.requested_path.clone(),
                max_commits,
                branch_filter: None,
                path_filter: pf,
            });
        }
    }

    fn select_commits(&mut self, hashes: Vec<String>) {
        self.log_filter.selected_commits = hashes.clone();
        self.log_filter.selected_file_path = None;
        self.current_diff = None;

        if hashes.len() > 1 {
            self.commit_details = None;
            self.multi_summary = None;
            if let Some(snap) = &self.snapshot {
                self.worker.send(WorkerTask::LoadMultiCommitSummary {
                    repo_path: snap.repo_path.clone(),
                    hashes,
                });
            }
            return;
        }

        self.multi_summary = None;
        let Some(hash) = hashes.into_iter().next() else {
            self.commit_details = None;
            return;
        };

        // Instant cache hit!
        if let Some(cached) = self.commit_details_cache.get(&hash).cloned() {
            let first_file = cached.files.first().map(|f| f.path.clone());
            self.commit_details = Some(cached);
            if let Some(fp) = first_file {
                self.request_commit_file_diff(hash, fp);
            }
            return;
        }

        self.commit_details = None;
        if let Some(snap) = &self.snapshot {
            self.worker.send(WorkerTask::LoadCommitDetails {
                repo_path: snap.repo_path.clone(),
                hash,
            });
        }
    }

    fn request_commit_file_diff(&mut self, hash: String, path: String) {
        self.log_filter.selected_file_path = Some(path.clone());
        let key = (hash.clone(), path.clone());
        if let Some(cached) = self.diff_cache.get(&key).cloned() {
            self.diff_state.current_hunk = 0;
            self.diff_state.scroll_to_row = None;
            self.current_diff = Some(cached);
            return;
        }
        if let Some(snap) = &self.snapshot {
            self.worker.send(WorkerTask::LoadCommitFileDiff {
                repo_path: snap.repo_path.clone(),
                hash,
                file_path: path,
            });
        }
    }

    fn run_git_action(&mut self, label: impl Into<String>, action: GitAction) {
        if let Some(snap) = &self.snapshot {
            let label_s = label.into();
            self.is_loading = true;
            self.status_is_error = false;
            self.status_message = format!("{label_s}...");
            self.worker.send(WorkerTask::RunGitAction {
                repo_path: snap.repo_path.clone(),
                label: label_s,
                action,
            });
        }
    }

    /// Returns `Some(resolved_repo_path)` whenever a `RepoLoaded(Ok(..))` event completed.
    fn poll_worker(&mut self, max_commits: usize) -> Option<String> {
        let mut newly_loaded_repo: Option<String> = None;
        let events = self.worker.poll();
        for ev in events {
            match ev {
                WorkerEvent::RepoLoaded(res) => {
                    self.is_loading = false;
                    match res {
                        Ok((snap, graph)) => {
                            let repo_path = snap.repo_path.clone();
                            newly_loaded_repo = Some(repo_path.clone());
                            self.status_is_error = false;
                            self.status_message = format!(
                                "Loaded {} ({} commits, {} local changes)",
                                snap.repo_name,
                                snap.commits.len(),
                                snap.local_changes.len()
                            );

                            // Trigger background per-commit line stats on separate worker thread
                            self.worker.send_stats(StatsTask::LoadAllCommitStats {
                                repo_path,
                                max_commits,
                                branch_filter: self.log_filter.branch_filter.clone(),
                            });

                            let prev_sel = self.log_filter.selected_commits.clone();
                            let first_hash = snap.commits.first().map(|c| c.hash.clone());
                            self.snapshot = Some(snap);
                            self.graph_rows = graph;

                            if !prev_sel.is_empty()
                                && self.snapshot.as_ref().is_some_and(|s| {
                                    prev_sel
                                        .iter()
                                        .any(|h| s.commits.iter().any(|c| &c.hash == h))
                                })
                            {
                                self.select_commits(prev_sel);
                            } else if let Some(fh) = first_hash {
                                self.select_commits(vec![fh]);
                            }
                        }
                        Err(e) => {
                            self.status_is_error = true;
                            self.status_message = format!("Error: {e}");
                        }
                    }
                }
                WorkerEvent::CommitStatsLoaded(res) => {
                    if let Ok(map) = res {
                        self.commit_stats = map;
                    }
                }
                WorkerEvent::CommitDetailsLoaded(res) => match res {
                    Ok(det) => {
                        let hash = det.hash.clone();
                        self.commit_stats.insert(
                            hash.clone(),
                            CommitStats {
                                files_changed: det.files.len(),
                                additions: det.total_additions,
                                deletions: det.total_deletions,
                            },
                        );
                        self.commit_details_cache.insert(hash.clone(), det.clone());

                        if self.log_filter.selected_commits.len() == 1
                            && self.log_filter.primary_commit() == Some(hash.as_str())
                        {
                            let first_file = det.files.first().map(|f| f.path.clone());
                            self.commit_details = Some(det);
                            if let Some(fp) = first_file {
                                self.request_commit_file_diff(hash, fp);
                            }
                        }
                    }
                    Err(e) => {
                        self.status_is_error = true;
                        self.status_message = format!("Failed to load commit details: {e}");
                    }
                },
                WorkerEvent::MultiCommitSummaryLoaded(res) => match res {
                    Ok(summary) => {
                        if summary.hashes == self.log_filter.selected_commits {
                            self.multi_summary = Some(summary);
                        }
                    }
                    Err(e) => {
                        self.status_is_error = true;
                        self.status_message = format!("Multi-commit stats error: {e}");
                    }
                },
                WorkerEvent::BranchStatsLoaded(res) => {
                    self.branch_stats_state.is_loading = false;
                    match res {
                        Ok(stats) => {
                            self.status_is_error = false;
                            self.status_message = format!(
                                "Branch {}: {} commits, {} files, +{} -{}",
                                stats.target_branch,
                                stats.commit_count,
                                stats.files.len(),
                                stats.total_additions,
                                stats.total_deletions
                            );
                            self.branch_stats_state.result = Some(stats);
                        }
                        Err(e) => {
                            self.status_is_error = true;
                            self.status_message = format!("Branch stats error: {e}");
                        }
                    }
                }
                WorkerEvent::DiffLoaded { cache_key, result } => match result {
                    Ok(diff) => {
                        if let Some(k) = cache_key {
                            if self.diff_cache.len() > 256 {
                                self.diff_cache.clear();
                            }
                            self.diff_cache.insert(k, diff.clone());
                        }
                        self.diff_state.current_hunk = 0;
                        self.diff_state.scroll_to_row = None;
                        self.current_diff = Some(diff);
                    }
                    Err(e) => {
                        self.status_is_error = true;
                        self.status_message = format!("Failed to load diff: {e}");
                    }
                },
                WorkerEvent::FileHistoryLoaded { file_path, result } => {
                    self.is_loading = false;
                    match result {
                        Ok(commits) => {
                            let first = commits.first().map(|c| c.hash.clone());
                            self.file_history_path = Some(file_path.clone());
                            self.file_history_commits = commits;
                            self.file_history_selected = first.clone();
                            self.active_view = ActiveTab::FileHistory;
                            if let (Some(h), Some(snap)) = (first, &self.snapshot) {
                                self.worker.send(WorkerTask::LoadCommitFileDiff {
                                    repo_path: snap.repo_path.clone(),
                                    hash: h,
                                    file_path,
                                });
                            }
                        }
                        Err(e) => {
                            self.status_is_error = true;
                            self.status_message = format!("File history error: {e}");
                        }
                    }
                }
                WorkerEvent::BlameLoaded { file_path, result } => {
                    self.is_loading = false;
                    match result {
                        Ok(lines) => {
                            self.blame_path = Some(file_path);
                            self.blame_lines = lines;
                            self.active_view = ActiveTab::Blame;
                        }
                        Err(e) => {
                            self.status_is_error = true;
                            self.status_message = format!("Blame error: {e}");
                        }
                    }
                }
                WorkerEvent::ActionFinished { label, result } => {
                    self.is_loading = false;
                    match result {
                        Ok(_) => {
                            self.status_is_error = false;
                            self.status_message = format!("{label}: Done");
                            if label == "Commit" {
                                self.local_state.commit_message.clear();
                                self.local_state.amend = false;
                            } else if label == "Stash Push" {
                                self.local_state.stash_message.clear();
                            } else if label == "Fetch" || label == "Pull" {
                                self.last_auto_fetch = std::time::Instant::now();
                            }
                            self.reload_repo(max_commits);
                        }
                        Err(e) => {
                            self.status_is_error = true;
                            self.status_message = format!("{label} failed: {e}");
                        }
                    }
                }
                WorkerEvent::AutoFetchFinished(result) => {
                    self.auto_fetch_in_flight = false;
                    self.last_auto_fetch = std::time::Instant::now();
                    if result.is_ok() {
                        let now_str = chrono::Local::now().format("%H:%M").to_string();
                        self.status_is_error = false;
                        self.status_message = format!("Auto-fetched remote at {now_str}");
                        self.reload_repo(max_commits);
                    }
                }
            }
        }
        newly_loaded_repo
    }

    fn render_new_branch_modal(&mut self, ctx: &egui::Context) {
        let mut close_modal = false;
        let mut create_req: Option<(String, String)> = None;

        if let Some((start_hash, name_buf)) = &mut self.new_branch_modal {
            let short: String = start_hash.chars().take(7).collect();
            egui::Window::new(format!("New Branch from {short}"))
                .collapsible(false)
                .resizable(true)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("Branch name:");
                    ui.text_edit_singleline(name_buf);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            close_modal = true;
                        }
                        if ui
                            .add_enabled(
                                !name_buf.trim().is_empty(),
                                egui::Button::new("Create & Checkout"),
                            )
                            .clicked()
                        {
                            create_req = Some((name_buf.trim().to_string(), start_hash.clone()));
                            close_modal = true;
                        }
                    });
                });
        }

        if close_modal {
            self.new_branch_modal = None;
        }
        if let Some((name, start_point)) = create_req {
            self.run_git_action(
                format!("Create branch {name}"),
                GitAction::CreateBranch { name, start_point },
            );
        }

        let mut close_discard = false;
        let mut do_discard: Option<(String, bool)> = None;
        if let Some((path, untracked)) = &self.discard_confirm_modal {
            let title = if *untracked {
                "Delete Untracked File"
            } else {
                "Discard Local Changes"
            };
            egui::Window::new(title)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(if *untracked {
                        format!("Permanently delete untracked file:\n{path}?")
                    } else {
                        format!("Discard all unstaged changes in:\n{path}?")
                    });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            close_discard = true;
                        }
                        if ui
                            .button(RichText::new("Discard").strong().color(egui::Color32::from_rgb(224, 108, 117)))
                            .clicked()
                        {
                            do_discard = Some((path.clone(), *untracked));
                            close_discard = true;
                        }
                    });
                });
        }
        if close_discard {
            self.discard_confirm_modal = None;
        }
        if let Some((path, untracked)) = do_discard {
            self.run_git_action(
                format!("Discard {path}"),
                GitAction::DiscardFile { path, untracked },
            );
        }
    }
}

pub struct LwGitApp {
    config: AppConfig,
    palette: JbPalette,
    highlighter: SyntaxHighlighter,

    tabs: Vec<RepoTab>,
    active_tab_idx: usize,
    ipc_rx: Option<Receiver<String>>,

    path_input: String,
    global_status: Option<(String, bool)>,
    last_window_title: String,
    theme_applied: bool,
    context_menu_installed: bool,
    was_focused: bool,
    last_unfocused_at: Option<std::time::Instant>,
}

impl LwGitApp {
    pub fn new(initial_repos: Vec<String>, ipc_rx: Option<Receiver<String>>) -> Self {
        let config = AppConfig::load();
        let palette = JbPalette::for_mode(config.theme);

        let mut app = Self {
            config,
            palette,
            highlighter: SyntaxHighlighter::default(),
            tabs: Vec::new(),
            active_tab_idx: 0,
            ipc_rx,
            path_input: String::new(),
            global_status: None,
            last_window_title: "LWGit".to_string(),
            theme_applied: false,
            context_menu_installed: crate::shell_menu::is_registered(),
            was_focused: true,
            last_unfocused_at: None,
        };

        // 1. Restore previously open repository tabs that still exist on disk.
        let saved_open = app.config.open_repos.clone();
        let saved_idx = app.config.active_repo_index;
        for p in saved_open {
            if Path::new(&p).exists() {
                app.open_repo_tab_internal(p, false);
            }
        }
        if !app.tabs.is_empty() {
            app.active_tab_idx = saved_idx.min(app.tabs.len() - 1);
        }

        // 2. Open any repositories explicitly passed on the command line (and activate the last one).
        if !initial_repos.is_empty() {
            for p in initial_repos {
                app.open_repo_tab(p);
            }
        } else if app.tabs.is_empty() {
            // 3. Fallback to most recent repo if no tabs were restored.
            if let Some(recent) = app.config.recent_repos.first().cloned() {
                if Path::new(&recent).exists() {
                    app.open_repo_tab(recent);
                }
            }
        }

        app
    }

    fn persist_open_tabs(&mut self) {
        self.config.open_repos = self
            .tabs
            .iter()
            .map(|t| t.canonical_path().to_string())
            .collect();
        self.config.active_repo_index = self.active_tab_idx;
        self.config.save();
    }

    fn open_repo_tab(&mut self, path: String) {
        self.open_repo_tab_internal(path, true);
        self.persist_open_tabs();
    }

    fn open_repo_tab_internal(&mut self, path: String, activate_and_refresh: bool) {
        if let Some(idx) = self.tabs.iter().position(|t| t.matches_path(&path)) {
            if activate_and_refresh {
                self.active_tab_idx = idx;
                self.tabs[idx].reload_repo(self.config.max_commits);
            }
            return;
        }
        let tab = RepoTab::new(path, self.config.max_commits);
        self.tabs.push(tab);
        if activate_and_refresh {
            self.active_tab_idx = self.tabs.len() - 1;
        }
    }

    fn close_repo_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.active_tab_idx = 0;
        } else if self.active_tab_idx >= self.tabs.len() {
            self.active_tab_idx = self.tabs.len() - 1;
        } else if idx < self.active_tab_idx {
            self.active_tab_idx -= 1;
        }
        self.persist_open_tabs();
    }

    fn set_status(&mut self, msg: String, is_error: bool) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
            tab.status_message = msg;
            tab.status_is_error = is_error;
        } else {
            self.global_status = Some((msg, is_error));
        }
    }

    fn poll_ipc(&mut self, ctx: &egui::Context) {
        let mut incoming = Vec::new();
        if let Some(rx) = &self.ipc_rx {
            while let Ok(msg) = rx.try_recv() {
                incoming.push(msg);
            }
        }
        if !incoming.is_empty() {
            for path in incoming {
                if !path.is_empty() {
                    self.open_repo_tab(path);
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    fn poll_all_workers(&mut self) {
        let max_commits = self.config.max_commits;
        let mut loaded_events: Vec<(usize, String)> = Vec::new();

        for (idx, tab) in self.tabs.iter_mut().enumerate() {
            if let Some(resolved) = tab.poll_worker(max_commits) {
                loaded_events.push((idx, resolved));
            }
        }

        if loaded_events.is_empty() {
            return;
        }

        let mut dup_indices_to_remove: Vec<usize> = Vec::new();
        for (idx, resolved) in loaded_events {
            self.config.push_recent(&resolved);
            let key = normalize_path_key(&resolved);
            // If another tab already resolved to the same git root (e.g. opened via subdirectory),
            // keep the earlier tab and remove the duplicate.
            if let Some(existing) = self
                .tabs
                .iter()
                .enumerate()
                .find(|(i, t)| {
                    *i != idx
                        && !dup_indices_to_remove.contains(i)
                        && t.snapshot
                            .as_ref()
                            .is_some_and(|s| normalize_path_key(&s.repo_path) == key)
                })
                .map(|(i, _)| i)
            {
                if self.active_tab_idx == idx {
                    self.active_tab_idx = existing;
                }
                dup_indices_to_remove.push(idx);
            }
        }

        dup_indices_to_remove.sort_unstable();
        dup_indices_to_remove.dedup();
        for idx in dup_indices_to_remove.into_iter().rev() {
            self.close_repo_tab(idx);
        }
        self.persist_open_tabs();
    }

    fn update_window_title(&mut self, ctx: &egui::Context) {
        let title = if let Some(tab) = self.tabs.get(self.active_tab_idx) {
            if let Some(snap) = &tab.snapshot {
                format!("LWGit — {} [{}]", snap.repo_name, snap.current_branch)
            } else {
                format!("LWGit — {}", tab.display_name())
            }
        } else {
            "LWGit".to_string()
        };

        if title != self.last_window_title {
            self.last_window_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }

        // Ctrl+Tab / Ctrl+Shift+Tab to switch between open repository tabs
        if self.tabs.len() > 1 {
            let next_tab =
                ctx.input(|i| i.modifiers.ctrl && !i.modifiers.shift && i.key_pressed(egui::Key::Tab));
            let prev_tab =
                ctx.input(|i| i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::Tab));
            if next_tab {
                self.active_tab_idx = (self.active_tab_idx + 1) % self.tabs.len();
                self.persist_open_tabs();
            } else if prev_tab {
                self.active_tab_idx = if self.active_tab_idx == 0 {
                    self.tabs.len() - 1
                } else {
                    self.active_tab_idx - 1
                };
                self.persist_open_tabs();
            }
        }

        // Ctrl+W to close active repository tab
        if !self.tabs.is_empty()
            && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::W))
        {
            self.close_repo_tab(self.active_tab_idx);
            return;
        }

        let max_commits = self.config.max_commits;
        let diff_mode = self.config.diff_mode;
        let Some(tab) = self.tabs.get_mut(self.active_tab_idx) else {
            return;
        };

        let refresh = ctx.input(|i| {
            i.key_pressed(egui::Key::F5) || (i.modifiers.ctrl && i.key_pressed(egui::Key::R))
        });
        if refresh {
            tab.reload_repo(max_commits);
        }

        let next_hunk = ctx.input(|i| !i.modifiers.shift && i.key_pressed(egui::Key::F7));
        let prev_hunk = ctx.input(|i| i.modifiers.shift && i.key_pressed(egui::Key::F7));
        if let Some(diff) = &tab.current_diff {
            let hunks = match diff_mode {
                crate::state::DiffMode::SideBySide => &diff.sbs_hunk_indices,
                crate::state::DiffMode::Unified => &diff.hunk_indices,
            };
            if !hunks.is_empty() {
                if next_hunk {
                    tab.diff_state.current_hunk =
                        (tab.diff_state.current_hunk + 1) % hunks.len();
                    tab.diff_state.scroll_to_row =
                        hunks.get(tab.diff_state.current_hunk).copied();
                } else if prev_hunk {
                    tab.diff_state.current_hunk = if tab.diff_state.current_hunk == 0 {
                        hunks.len() - 1
                    } else {
                        tab.diff_state.current_hunk - 1
                    };
                    tab.diff_state.scroll_to_row =
                        hunks.get(tab.diff_state.current_hunk).copied();
                }
            }
        }
    }

    fn render_repo_tab_bar(&mut self, ctx: &egui::Context) {
        if self.tabs.is_empty() {
            return;
        }

        let mut switch_to: Option<usize> = None;
        let mut close_idx: Option<usize> = None;
        let mut open_new_picker = false;

        egui::TopBottomPanel::top("jb_repo_tabs")
            .frame(
                egui::Frame::new()
                    .fill(self.palette.bg_header)
                    .inner_margin(egui::Margin {
                        left: 10,
                        right: 10,
                        top: 5,
                        bottom: 0,
                    })
                    .stroke(Stroke::new(1.0_f32, self.palette.border)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("repo_tabs_scroll")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;

                            ui.label(
                                RichText::new("LWGit")
                                    .strong()
                                    .size(13.5)
                                    .color(self.palette.accent),
                            );
                            ui.add_space(6.0);

                            for (idx, tab) in self.tabs.iter().enumerate() {
                                let is_active = idx == self.active_tab_idx;
                                let bg = if is_active {
                                    self.palette.bg_toolbar
                                } else {
                                    egui::Color32::TRANSPARENT
                                };

                                let frame_out = egui::Frame::new()
                                    .fill(bg)
                                    .corner_radius(CornerRadius {
                                        nw: 6,
                                        ne: 6,
                                        sw: 0,
                                        se: 0,
                                    })
                                    .inner_margin(egui::Margin::symmetric(10, 5))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            if tab.is_loading {
                                                ui.spinner();
                                            }
                                            let label_text = if let Some(snap) = &tab.snapshot {
                                                format!(
                                                    "{} [{}]",
                                                    snap.repo_name, snap.current_branch
                                                )
                                            } else {
                                                tab.display_name()
                                            };
                                            let text_color = if is_active {
                                                self.palette.text_primary
                                            } else {
                                                self.palette.text_secondary
                                            };
                                            let lbl_resp = ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new(label_text)
                                                            .small()
                                                            .strong()
                                                            .color(text_color),
                                                    )
                                                    .selectable(false)
                                                    .sense(egui::Sense::click()),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text(tab.canonical_path());
                                            if lbl_resp.clicked() {
                                                switch_to = Some(idx);
                                            }
                                            if lbl_resp.middle_clicked() {
                                                close_idx = Some(idx);
                                            }

                                            let close_btn = ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("×")
                                                            .small()
                                                            .color(self.palette.text_muted),
                                                    )
                                                    .frame(false),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text("Close repository tab (Ctrl+W)");
                                            if close_btn.clicked() {
                                                close_idx = Some(idx);
                                            }
                                        });
                                    });

                                // Crisp 2px JetBrains Blue active bottom accent bar
                                if is_active {
                                    let r = frame_out.response.rect;
                                    ui.painter().line_segment(
                                        [
                                            egui::pos2(r.min.x + 2.0, r.max.y - 1.0),
                                            egui::pos2(r.max.x - 2.0, r.max.y - 1.0),
                                        ],
                                        Stroke::new(2.0, self.palette.accent),
                                    );
                                }

                                if frame_out.response.clicked() {
                                    switch_to = Some(idx);
                                }
                                if frame_out.response.middle_clicked() {
                                    close_idx = Some(idx);
                                }
                            }

                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("+")
                                            .size(14.0)
                                            .strong()
                                            .color(self.palette.text_secondary),
                                    )
                                    .frame(false),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text("Open another Git repository in a new tab")
                                .clicked()
                            {
                                open_new_picker = true;
                            }
                        });
                    });
            });

        if let Some(idx) = switch_to {
            if idx < self.tabs.len() && idx != self.active_tab_idx {
                self.active_tab_idx = idx;
                self.persist_open_tabs();
            }
        }
        if let Some(idx) = close_idx {
            self.close_repo_tab(idx);
        }
        if open_new_picker {
            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                self.open_repo_tab(folder.to_string_lossy().into_owned());
            }
        }
    }

    fn render_top_toolbar(&mut self, ctx: &egui::Context) {
        let mut open_path_req: Option<String> = None;
        let mut shell_status_update: Option<(String, bool)> = None;
        let max_commits = self.config.max_commits;

        egui::TopBottomPanel::top("jb_top_toolbar")
            .frame(
                egui::Frame::new()
                    .fill(self.palette.bg_toolbar)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .stroke(Stroke::new(1.0_f32, self.palette.border)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;

                    if self.tabs.is_empty() {
                        ui.label(
                            RichText::new("LWGit")
                                .strong()
                                .size(14.5)
                                .color(self.palette.accent),
                        );
                        ui.separator();
                    }

                    let primary_fg = self.palette.text_primary;
                    let flat_btn = |ui: &mut egui::Ui, text: &str| {
                        ui.add(
                            egui::Button::new(RichText::new(text).color(primary_fg))
                                .fill(egui::Color32::TRANSPARENT),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                    };

                    if flat_btn(ui, "📂 Open")
                        .on_hover_text("Open Git repository in a new tab")
                        .clicked()
                    {
                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            open_path_req = Some(folder.to_string_lossy().into_owned());
                        }
                    }

                    if !self.config.recent_repos.is_empty() {
                        let recents = self.config.recent_repos.clone();
                        ui.menu_button("Recent ▾", |ui| {
                            for p in recents {
                                if ui.button(&p).clicked() {
                                    open_path_req = Some(p);
                                    ui.close_menu();
                                }
                            }
                        });
                    }

                    if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
                        if tab.snapshot.is_some() {
                            ui.separator();
                            if flat_btn(ui, "⟳ Refresh").on_hover_text("F5 / Ctrl+R").clicked() {
                                tab.reload_repo(max_commits);
                            }
                            if flat_btn(ui, "↓ Fetch").clicked() {
                                tab.run_git_action("Fetch", GitAction::Fetch);
                            }
                            if flat_btn(ui, "↙ Pull").clicked() {
                                tab.run_git_action("Pull", GitAction::Pull);
                            }
                            if flat_btn(ui, "↗ Push").clicked() {
                                tab.run_git_action("Push", GitAction::Push);
                            }
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        let theme_lbl = match self.config.theme {
                            ThemeMode::Dark => "☀ Light",
                            ThemeMode::Light => "🌙 Dark",
                        };
                        if flat_btn(ui, theme_lbl).clicked() {
                            self.config.theme = match self.config.theme {
                                ThemeMode::Dark => ThemeMode::Light,
                                ThemeMode::Light => ThemeMode::Dark,
                            };
                            self.palette = JbPalette::for_mode(self.config.theme);
                            self.palette.apply_to_ctx(ctx, self.config.theme);
                            self.config.save();
                        }

                        ui.menu_button("⚙ Settings", |ui| {
                            ui.label(
                                RichText::new("Auto-Fetch Remote")
                                    .small()
                                    .strong()
                                    .color(self.palette.text_primary),
                            );
                            for &(mins, label) in &[
                                (0u64, "Off"),
                                (5, "Every 5 min"),
                                (10, "Every 10 min (Default)"),
                                (30, "Every 30 min"),
                            ] {
                                let selected = self.config.auto_fetch_minutes == mins;
                                if ui.selectable_label(selected, label).clicked() {
                                    self.config.auto_fetch_minutes = mins;
                                    self.config.save();
                                    let msg = if mins == 0 {
                                        "Auto-fetch disabled".to_string()
                                    } else {
                                        format!("Auto-fetch set to every {mins} min")
                                    };
                                    shell_status_update = Some((msg, false));
                                    ui.close_menu();
                                }
                            }

                            ui.separator();
                            let state_text = if self.context_menu_installed {
                                "Explorer Menu: Installed (HKCU)"
                            } else {
                                "Explorer Menu: Not Installed"
                            };
                            ui.label(
                                RichText::new(state_text)
                                    .small()
                                    .color(self.palette.text_secondary),
                            );
                            if ui
                                .button("Install Explorer Context Menu")
                                .on_hover_text(
                                    "Show 'LWGit: Git Log' on right-click inside any Git folder",
                                )
                                .clicked()
                            {
                                match crate::shell_menu::register() {
                                    Ok(msg) => {
                                        self.context_menu_installed = true;
                                        shell_status_update = Some((msg, false));
                                    }
                                    Err(err) => {
                                        shell_status_update = Some((err, true));
                                    }
                                }
                                ui.close_menu();
                            }
                            if ui.button("Uninstall Explorer Context Menu").clicked() {
                                match crate::shell_menu::unregister() {
                                    Ok(msg) => {
                                        self.context_menu_installed = false;
                                        shell_status_update = Some((msg, false));
                                    }
                                    Err(err) => {
                                        shell_status_update = Some((err, true));
                                    }
                                }
                                ui.close_menu();
                            }
                        });

                        if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
                            if let Some(snap) = &tab.snapshot {
                                ui.separator();
                                let changes_n = snap.local_changes.len();
                                let stashes_n = snap.stashes.len();

                                let view_pill = |ui: &mut egui::Ui, active: bool, label: String| {
                                    let (fill, fg) = if active {
                                        (self.palette.accent, egui::Color32::WHITE)
                                    } else {
                                        (egui::Color32::TRANSPARENT, self.palette.text_secondary)
                                    };
                                    let txt = if active {
                                        RichText::new(label).strong().color(fg)
                                    } else {
                                        RichText::new(label).color(fg)
                                    };
                                    ui.add(
                                        egui::Button::new(txt)
                                            .fill(fill)
                                            .corner_radius(CornerRadius::same(6)),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                };

                                if view_pill(ui, tab.active_view == ActiveTab::Blame, "Blame".into())
                                    .clicked()
                                {
                                    tab.active_view = ActiveTab::Blame;
                                }
                                if view_pill(
                                    ui,
                                    tab.active_view == ActiveTab::FileHistory,
                                    "File History".into(),
                                )
                                .clicked()
                                {
                                    tab.active_view = ActiveTab::FileHistory;
                                }
                                if view_pill(
                                    ui,
                                    tab.active_view == ActiveTab::Stashes,
                                    if stashes_n > 0 {
                                        format!("Stashes ({stashes_n})")
                                    } else {
                                        "Stashes".into()
                                    },
                                )
                                .clicked()
                                {
                                    tab.active_view = ActiveTab::Stashes;
                                }
                                if view_pill(
                                    ui,
                                    tab.active_view == ActiveTab::LocalChanges,
                                    if changes_n > 0 {
                                        format!("Commit ({changes_n})")
                                    } else {
                                        "Commit".into()
                                    },
                                )
                                .clicked()
                                {
                                    tab.active_view = ActiveTab::LocalChanges;
                                }
                                if view_pill(
                                    ui,
                                    tab.active_view == ActiveTab::BranchStats,
                                    "📊 Branch Stats".into(),
                                )
                                .clicked()
                                {
                                    tab.active_view = ActiveTab::BranchStats;
                                }
                                if view_pill(
                                    ui,
                                    tab.active_view == ActiveTab::Log,
                                    "Git Log".into(),
                                )
                                .clicked()
                                {
                                    tab.active_view = ActiveTab::Log;
                                }
                            }
                        }
                    });
                });
            });

        if let Some((msg, is_err)) = shell_status_update {
            self.set_status(msg, is_err);
        }
        if let Some(path) = open_path_req {
            self.open_repo_tab(path);
        }
    }

    fn render_status_bar(&mut self, ctx: &egui::Context) {
        let (is_loading, msg, is_error, repo_path_opt) =
            if let Some(tab) = self.tabs.get(self.active_tab_idx) {
                (
                    tab.is_loading || tab.branch_stats_state.is_loading,
                    tab.status_message.clone(),
                    tab.status_is_error,
                    Some(tab.canonical_path().to_string()),
                )
            } else if let Some((m, err)) = &self.global_status {
                (false, m.clone(), *err, None)
            } else {
                (false, "Ready".to_string(), false, None)
            };

        egui::TopBottomPanel::bottom("jb_status_bar")
            .frame(
                egui::Frame::new()
                    .fill(self.palette.bg_toolbar)
                    .inner_margin(egui::Margin::symmetric(10, 4))
                    .stroke(Stroke::new(1.0_f32, self.palette.border)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if is_loading {
                        ui.spinner();
                    }
                    let msg_color = if is_error {
                        self.palette.status_untracked
                    } else {
                        self.palette.text_secondary
                    };
                    ui.label(RichText::new(&msg).small().color(msg_color));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(rp) = repo_path_opt {
                            ui.label(
                                RichText::new(rp)
                                    .small()
                                    .color(self.palette.text_muted),
                            );
                        }
                        if self.tabs.len() > 1 {
                            ui.separator();
                            ui.label(
                                RichText::new(format!(
                                    "{} repos open",
                                    self.tabs.len()
                                ))
                                .small()
                                .color(self.palette.text_muted),
                            );
                        }
                    });
                });
            });
    }

    fn render_welcome_screen(&mut self, ctx: &egui::Context) {
        let mut open_req: Option<String> = None;

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(self.palette.bg_window))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(100.0);
                    ui.label(
                        RichText::new("LWGit")
                            .size(34.0)
                            .strong()
                            .color(self.palette.badge_head_bg),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Lightweight Native Windows Git Client  •  JetBrains-style Log & Diff",
                        )
                        .size(14.0)
                        .color(self.palette.text_secondary),
                    );
                    ui.add_space(24.0);

                    if ui
                        .add_sized([220.0, 36.0], egui::Button::new("📂 Open Git Repository..."))
                        .clicked()
                    {
                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            open_req = Some(folder.to_string_lossy().into_owned());
                        }
                    }

                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        let w = ui.available_width();
                        ui.add_space((w - 380.0).max(0.0) * 0.5);
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.path_input)
                                .hint_text(r"Or paste repo path, e.g. E:\MyProject")
                                .desired_width(300.0),
                        );
                        let enter =
                            resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (ui.button("Open").clicked() || enter)
                            && !self.path_input.trim().is_empty()
                        {
                            open_req = Some(self.path_input.trim().to_string());
                        }
                    });

                    if !self.config.recent_repos.is_empty() {
                        ui.add_space(28.0);
                        ui.label(
                            RichText::new("Recent Repositories")
                                .strong()
                                .color(self.palette.text_secondary),
                        );
                        ui.add_space(6.0);
                        let recents = self.config.recent_repos.clone();
                        for p in recents {
                            if ui.link(&p).clicked() {
                                open_req = Some(p);
                            }
                        }
                    }
                });
            });

        if let Some(p) = open_req {
            self.open_repo_tab(p);
        }
    }
}

impl eframe::App for LwGitApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.theme_applied {
            self.palette.apply_to_ctx(ctx, self.config.theme);
            self.theme_applied = true;
        }

        // Auto-refresh active repository when window regains focus after >= 3s away
        let is_focused = ctx.input(|i| i.focused);
        if !is_focused && self.was_focused {
            self.last_unfocused_at = Some(std::time::Instant::now());
        } else if is_focused && !self.was_focused {
            if let Some(away_since) = self.last_unfocused_at.take() {
                if away_since.elapsed() >= std::time::Duration::from_secs(3) {
                    let max_commits = self.config.max_commits;
                    if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
                        if tab.snapshot.is_some() && !tab.is_loading {
                            tab.reload_repo(max_commits);
                        }
                    }
                }
            }
        }
        self.was_focused = is_focused;

        self.poll_ipc(ctx);
        self.poll_all_workers();

        // Periodic background auto-fetch (VS Code style, default every 10 minutes)
        if self.config.auto_fetch_minutes > 0 && !self.tabs.is_empty() {
            let interval = std::time::Duration::from_secs(self.config.auto_fetch_minutes * 60);
            for tab in &mut self.tabs {
                if !tab.auto_fetch_in_flight
                    && !tab.is_loading
                    && tab.last_auto_fetch.elapsed() >= interval
                {
                    if let Some(snap) = &tab.snapshot {
                        tab.auto_fetch_in_flight = true;
                        tab.last_auto_fetch = std::time::Instant::now();
                        tab.worker.spawn_auto_fetch(snap.repo_path.clone());
                    }
                }
            }
            // Wake up periodically even when idle so auto-fetch fires on schedule
            ctx.request_repaint_after(std::time::Duration::from_secs(30));
        }

        self.handle_shortcuts(ctx);
        self.update_window_title(ctx);

        if self
            .tabs
            .iter()
            .any(|t| t.is_loading || t.branch_stats_state.is_loading)
        {
            ctx.request_repaint();
        }

        self.render_repo_tab_bar(ctx);
        self.render_top_toolbar(ctx);
        self.render_status_bar(ctx);

        let Some(tab) = self.tabs.get_mut(self.active_tab_idx) else {
            self.render_welcome_screen(ctx);
            return;
        };

        if tab.snapshot.is_none() {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(self.palette.bg_window))
                .show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(120.0);
                        if tab.is_loading {
                            ui.spinner();
                            ui.add_space(8.0);
                        }
                        let color = if tab.status_is_error {
                            self.palette.status_untracked
                        } else {
                            self.palette.text_secondary
                        };
                        ui.label(RichText::new(&tab.status_message).size(14.0).color(color));
                    });
                });
            return;
        }

        let prev_diff_mode = self.config.diff_mode;
        let max_commits = self.config.max_commits;
        let theme = self.config.theme;

        match tab.active_view {
            ActiveTab::Log => {
                let mut actions = Vec::new();
                if let Some(snap) = &tab.snapshot {
                    render_log_view(
                        ctx,
                        snap,
                        &tab.graph_rows,
                        &tab.commit_stats,
                        tab.commit_details.as_ref(),
                        tab.multi_summary.as_ref(),
                        tab.current_diff.as_ref(),
                        &mut tab.log_filter,
                        &mut self.config.diff_mode,
                        theme,
                        &self.palette,
                        &self.highlighter,
                        &mut tab.diff_state,
                        &mut actions,
                    );
                }
                for act in actions {
                    match act {
                        LogUiAction::SelectBranchFilter(b) => {
                            tab.log_filter.branch_filter = b;
                            tab.reload_repo(max_commits);
                        }
                        LogUiAction::ApplyPathFilter => {
                            tab.reload_repo(max_commits);
                        }
                        LogUiAction::SelectCommits(hashes) => tab.select_commits(hashes),
                        LogUiAction::SelectFile { hash, path } => {
                            tab.request_commit_file_diff(hash, path);
                        }
                        LogUiAction::OpenBranchStats(branch) => {
                            tab.branch_stats_state.target_branch = branch.clone();
                            if let Some(snap) = &tab.snapshot {
                                tab.branch_stats_state.ensure_defaults(snap);
                                let base = match tab.branch_stats_state.mode {
                                    crate::git::BranchStatsMode::CompareToBase => {
                                        Some(tab.branch_stats_state.base_branch.clone())
                                    }
                                    crate::git::BranchStatsMode::FullBranch => None,
                                };
                                tab.branch_stats_state.is_loading = true;
                                tab.branch_stats_state.selected_file = None;
                                tab.current_diff = None;
                                tab.active_view = ActiveTab::BranchStats;
                                tab.worker.send(WorkerTask::LoadBranchStats {
                                    repo_path: snap.repo_path.clone(),
                                    target_branch: branch,
                                    base_branch: base,
                                });
                            }
                        }
                        LogUiAction::CheckoutRef(target) => {
                            tab.run_git_action(
                                format!("Checkout {target}"),
                                GitAction::Checkout(target),
                            );
                        }
                        LogUiAction::CherryPick(h) => {
                            tab.run_git_action("Cherry-Pick", GitAction::CherryPick(h));
                        }
                        LogUiAction::PromptNewBranch(h) => {
                            tab.new_branch_modal = Some((h, String::new()));
                        }
                        LogUiAction::ResetCommit { mode, hash } => {
                            tab.run_git_action(
                                format!("Reset {mode}"),
                                GitAction::Reset { mode, hash },
                            );
                        }
                        LogUiAction::OpenFileHistory(fp) => {
                            if let Some(snap) = &tab.snapshot {
                                tab.is_loading = true;
                                tab.status_message = format!("Loading history for {fp}...");
                                tab.worker.send(WorkerTask::LoadFileHistory {
                                    repo_path: snap.repo_path.clone(),
                                    file_path: fp,
                                });
                            }
                        }
                        LogUiAction::OpenBlame { file_path, rev } => {
                            if let Some(snap) = &tab.snapshot {
                                tab.is_loading = true;
                                tab.status_message = format!("Loading blame for {file_path}...");
                                tab.worker.send(WorkerTask::LoadBlame {
                                    repo_path: snap.repo_path.clone(),
                                    file_path,
                                    rev,
                                });
                            }
                        }
                        LogUiAction::RevealInExplorer(fp) => {
                            if let Some(snap) = &tab.snapshot {
                                crate::git::runner::reveal_in_explorer(&snap.repo_path, &fp);
                            }
                        }
                        LogUiAction::CopyText(t) => {
                            ctx.copy_text(t.clone());
                            tab.status_is_error = false;
                            tab.status_message = "Copied to clipboard".to_string();
                        }
                    }
                }
            }
            ActiveTab::BranchStats => {
                let mut actions = Vec::new();
                if let Some(snap) = &tab.snapshot {
                    render_branch_stats_view(
                        ctx,
                        snap,
                        &mut tab.branch_stats_state,
                        tab.current_diff.as_ref(),
                        &mut self.config.diff_mode,
                        theme,
                        &self.palette,
                        &self.highlighter,
                        &mut tab.diff_state,
                        &mut actions,
                    );
                }
                for act in actions {
                    match act {
                        BranchStatsAction::Analyze {
                            target_branch,
                            base_branch,
                        } => {
                            if let Some(snap) = &tab.snapshot {
                                tab.current_diff = None;
                                tab.worker.send(WorkerTask::LoadBranchStats {
                                    repo_path: snap.repo_path.clone(),
                                    target_branch,
                                    base_branch,
                                });
                            }
                        }
                        BranchStatsAction::SelectFileDiff {
                            target_branch,
                            base_branch,
                            file_path,
                        } => {
                            if let Some(snap) = &tab.snapshot {
                                tab.worker.send(WorkerTask::LoadBranchFileDiff {
                                    repo_path: snap.repo_path.clone(),
                                    target_branch,
                                    base_branch,
                                    file_path,
                                });
                            }
                        }
                        BranchStatsAction::CopyReport(report) => {
                            ctx.copy_text(report);
                            tab.status_is_error = false;
                            tab.status_message = "Copied branch stats report to clipboard".into();
                        }
                    }
                }
            }
            ActiveTab::LocalChanges => {
                let mut actions = Vec::new();
                if let Some(snap) = &tab.snapshot {
                    render_commit_view(
                        ctx,
                        snap,
                        &mut tab.local_state,
                        tab.current_diff.as_ref(),
                        &mut self.config.diff_mode,
                        theme,
                        &self.palette,
                        &self.highlighter,
                        &mut tab.diff_state,
                        &mut actions,
                    );
                }
                for act in actions {
                    match act {
                        CommitUiAction::SelectLocalFile {
                            path,
                            staged,
                            untracked,
                        } => {
                            if let Some(snap) = &tab.snapshot {
                                tab.worker.send(WorkerTask::LoadLocalFileDiff {
                                    repo_path: snap.repo_path.clone(),
                                    file_path: path,
                                    staged,
                                    untracked,
                                });
                            }
                        }
                        CommitUiAction::StageFile(p) => {
                            tab.run_git_action("Stage file", GitAction::StageFile(p));
                        }
                        CommitUiAction::UnstageFile(p) => {
                            tab.run_git_action("Unstage file", GitAction::UnstageFile(p));
                        }
                        CommitUiAction::PromptDiscard { path, untracked } => {
                            tab.discard_confirm_modal = Some((path, untracked));
                        }
                        CommitUiAction::RevealInExplorer(fp) => {
                            if let Some(snap) = &tab.snapshot {
                                crate::git::runner::reveal_in_explorer(&snap.repo_path, &fp);
                            }
                        }
                        CommitUiAction::StageAll => {
                            tab.run_git_action("Stage all", GitAction::StageAll);
                        }
                        CommitUiAction::UnstageAll => {
                            tab.run_git_action("Unstage all", GitAction::UnstageAll);
                        }
                        CommitUiAction::Commit { message, amend } => {
                            tab.run_git_action("Commit", GitAction::Commit { message, amend });
                        }
                        CommitUiAction::StashPush {
                            message,
                            include_untracked,
                        } => {
                            tab.run_git_action(
                                "Stash Push",
                                GitAction::StashPush {
                                    message,
                                    include_untracked,
                                },
                            );
                        }
                        CommitUiAction::OpenFileHistory(fp) => {
                            if let Some(snap) = &tab.snapshot {
                                tab.is_loading = true;
                                tab.worker.send(WorkerTask::LoadFileHistory {
                                    repo_path: snap.repo_path.clone(),
                                    file_path: fp,
                                });
                            }
                        }
                        CommitUiAction::OpenBlame(fp) => {
                            if let Some(snap) = &tab.snapshot {
                                tab.is_loading = true;
                                tab.worker.send(WorkerTask::LoadBlame {
                                    repo_path: snap.repo_path.clone(),
                                    file_path: fp,
                                    rev: None,
                                });
                            }
                        }
                    }
                }
            }
            ActiveTab::Stashes => {
                let mut actions = Vec::new();
                if let Some(snap) = &tab.snapshot {
                    render_stash_view(
                        ctx,
                        snap,
                        &mut tab.selected_stash,
                        tab.current_diff.as_ref(),
                        &mut self.config.diff_mode,
                        theme,
                        &self.palette,
                        &self.highlighter,
                        &mut tab.diff_state,
                        &mut actions,
                    );
                }
                for act in actions {
                    match act {
                        StashUiAction::SelectStash(r) => {
                            if let Some(snap) = &tab.snapshot {
                                tab.worker.send(WorkerTask::LoadStashDiff {
                                    repo_path: snap.repo_path.clone(),
                                    stash_ref: r,
                                });
                            }
                        }
                        StashUiAction::Apply(r) => {
                            tab.run_git_action("Stash Apply", GitAction::StashApply(r));
                        }
                        StashUiAction::Pop(r) => {
                            tab.run_git_action("Stash Pop", GitAction::StashPop(r));
                        }
                        StashUiAction::Drop(r) => {
                            tab.run_git_action("Stash Drop", GitAction::StashDrop(r));
                        }
                    }
                }
            }
            ActiveTab::FileHistory => {
                let mut actions = Vec::new();
                render_file_history_view(
                    ctx,
                    tab.file_history_path.as_deref(),
                    &tab.file_history_commits,
                    &mut tab.file_history_selected,
                    tab.current_diff.as_ref(),
                    &mut self.config.diff_mode,
                    theme,
                    &self.palette,
                    &self.highlighter,
                    &mut tab.diff_state,
                    &mut actions,
                );
                for act in actions {
                    match act {
                        HistoryBlameAction::SelectHistoryCommit { hash, file_path } => {
                            if let Some(snap) = &tab.snapshot {
                                tab.worker.send(WorkerTask::LoadCommitFileDiff {
                                    repo_path: snap.repo_path.clone(),
                                    hash,
                                    file_path,
                                });
                            }
                        }
                        HistoryBlameAction::JumpToCommitInLog(h) => {
                            tab.active_view = ActiveTab::Log;
                            tab.select_commits(vec![h]);
                        }
                    }
                }
            }
            ActiveTab::Blame => {
                let mut actions = Vec::new();
                render_blame_view(
                    ctx,
                    tab.blame_path.as_deref(),
                    &tab.blame_lines,
                    theme,
                    &self.palette,
                    &self.highlighter,
                    &mut actions,
                );
                for act in actions {
                    if let HistoryBlameAction::JumpToCommitInLog(h) = act {
                        tab.active_view = ActiveTab::Log;
                        tab.select_commits(vec![h]);
                    }
                }
            }
        }

        tab.render_new_branch_modal(ctx);

        if self.config.diff_mode != prev_diff_mode {
            self.config.save();
        }
    }
}

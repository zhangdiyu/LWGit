use crate::git::graph::GraphRow;
use crate::git::{
    CommitDetails, CommitInfo, CommitStats, DiffData, FileStatus, MultiCommitSummary, RefKind,
    RepoSnapshot,
};
use crate::state::DiffMode;
use crate::theme::{JbPalette, ThemeMode};
use crate::ui::diff_view::{render_diff_viewer, DiffViewerState, SyntaxHighlighter};
use chrono::{Local, TimeZone};
use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, RichText, Stroke};
use std::collections::HashMap;

pub enum LogUiAction {
    SelectBranchFilter(Option<String>),
    ApplyPathFilter,
    SelectCommits(Vec<String>),
    SelectFile { hash: String, path: String },
    OpenBranchStats(String),
    CheckoutRef(String),
    CherryPick(String),
    PromptNewBranch(String),
    ResetCommit { mode: String, hash: String },
    OpenFileHistory(String),
    OpenBlame { file_path: String, rev: Option<String> },
    RevealInExplorer(String),
    CopyText(String),
}

#[derive(Default)]
pub struct LogFilterState {
    pub search_text: String,
    pub author_filter: String,
    pub path_filter: String,
    pub branch_search: String,
    pub branch_filter: Option<String>,
    pub selected_commits: Vec<String>,
    pub selection_anchor: Option<usize>,
    pub selected_file_path: Option<String>,
}

impl LogFilterState {
    pub fn primary_commit(&self) -> Option<&str> {
        self.selected_commits.first().map(|s| s.as_str())
    }

    pub fn is_selected(&self, hash: &str) -> bool {
        self.selected_commits.iter().any(|h| h == hash)
    }
}

pub fn format_timestamp(ts: i64) -> String {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "-".to_string())
}

pub fn status_color(status: FileStatus, palette: &JbPalette) -> Color32 {
    match status {
        FileStatus::Added => palette.status_added,
        FileStatus::Modified => palette.status_modified,
        FileStatus::Deleted => palette.status_deleted,
        FileStatus::Renamed | FileStatus::Copied => palette.status_renamed,
        FileStatus::Untracked => palette.status_untracked,
        FileStatus::Unknown => palette.text_secondary,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_log_view(
    ctx: &egui::Context,
    snapshot: &RepoSnapshot,
    graph_rows: &[GraphRow],
    commit_stats: &HashMap<String, CommitStats>,
    commit_details: Option<&CommitDetails>,
    multi_summary: Option<&MultiCommitSummary>,
    current_diff: Option<&DiffData>,
    filter: &mut LogFilterState,
    diff_mode: &mut DiffMode,
    theme_mode: ThemeMode,
    palette: &JbPalette,
    highlighter: &SyntaxHighlighter,
    diff_state: &mut DiffViewerState,
    actions: &mut Vec<LogUiAction>,
) {
    // 1. Left Panel: JetBrains Branches & Refs Tree
    egui::SidePanel::left("jb_branches_panel")
        .resizable(true)
        .default_width(220.0)
        .min_width(140.0)
        .max_width(800.0)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_panel)
                .inner_margin(egui::Margin::same(6))
                .stroke(Stroke::new(1.0_f32, palette.border)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Branches").strong().color(palette.text_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if filter.branch_filter.is_some() && ui.small_button("All").clicked() {
                        actions.push(LogUiAction::SelectBranchFilter(None));
                    }
                });
            });
            ui.horizontal(|ui| {
                let has_q = !filter.branch_search.is_empty();
                let w = (ui.available_width() - if has_q { 26.0 } else { 0.0 }).max(80.0);
                ui.add(
                    egui::TextEdit::singleline(&mut filter.branch_search)
                        .hint_text("🔍 Filter branches...")
                        .desired_width(w),
                );
                if has_q && ui.small_button("✕").clicked() {
                    filter.branch_search.clear();
                }
            });
            ui.separator();

            let q_branch = filter.branch_search.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("branches_tree_scroll")
                .show(ui, |ui| {
                    let all_selected = filter.branch_filter.is_none();
                    if ui
                        .selectable_label(all_selected, "★ All Branches (HEAD & Remotes)")
                        .clicked()
                    {
                        actions.push(LogUiAction::SelectBranchFilter(None));
                    }

                    let locals: Vec<_> = snapshot
                        .refs
                        .iter()
                        .filter(|r| {
                            r.kind == RefKind::LocalBranch
                                && (q_branch.is_empty() || r.name.to_lowercase().contains(&q_branch))
                        })
                        .collect();
                    let remotes: Vec<_> = snapshot
                        .refs
                        .iter()
                        .filter(|r| {
                            r.kind == RefKind::RemoteBranch
                                && (q_branch.is_empty() || r.name.to_lowercase().contains(&q_branch))
                        })
                        .collect();
                    let tags: Vec<_> = snapshot
                        .refs
                        .iter()
                        .filter(|r| {
                            r.kind == RefKind::Tag
                                && (q_branch.is_empty() || r.name.to_lowercase().contains(&q_branch))
                        })
                        .collect();

                    egui::CollapsingHeader::new(format!("Local ({})", locals.len()))
                        .default_open(true)
                        .show(ui, |ui| {
                            for r in locals {
                                let selected = filter.branch_filter.as_deref() == Some(&r.name);
                                let mut label = if r.is_current {
                                    format!("● {}", r.name)
                                } else {
                                    format!("  {}", r.name)
                                };
                                if r.ahead > 0 || r.behind > 0 {
                                    label.push_str(&format!("  ↑{} ↓{}", r.ahead, r.behind));
                                }
                                let text = if r.is_current {
                                    RichText::new(label).strong().color(palette.badge_head_bg)
                                } else {
                                    RichText::new(label).color(palette.text_primary)
                                };
                                let resp = ui.selectable_label(selected, text);
                                if resp.clicked() {
                                    actions.push(LogUiAction::SelectBranchFilter(Some(
                                        r.name.clone(),
                                    )));
                                }
                                resp.context_menu(|ui| {
                                    if ui.button("📊 Branch Stats (Lines & Files)...").clicked() {
                                        actions.push(LogUiAction::OpenBranchStats(r.name.clone()));
                                        ui.close_menu();
                                    }
                                    if ui.button("Filter Log by Branch").clicked() {
                                        actions.push(LogUiAction::SelectBranchFilter(Some(
                                            r.name.clone(),
                                        )));
                                        ui.close_menu();
                                    }
                                    if !r.is_current && ui.button("Checkout").clicked() {
                                        actions.push(LogUiAction::CheckoutRef(r.name.clone()));
                                        ui.close_menu();
                                    }
                                    if ui.button("Copy Branch Name").clicked() {
                                        actions.push(LogUiAction::CopyText(r.name.clone()));
                                        ui.close_menu();
                                    }
                                });
                            }
                        });

                    egui::CollapsingHeader::new(format!("Remote ({})", remotes.len()))
                        .default_open(false)
                        .show(ui, |ui| {
                            for r in remotes {
                                let selected = filter.branch_filter.as_deref() == Some(&r.name);
                                let resp = ui.selectable_label(
                                    selected,
                                    RichText::new(&r.name).color(palette.text_secondary),
                                );
                                if resp.clicked() {
                                    actions.push(LogUiAction::SelectBranchFilter(Some(
                                        r.name.clone(),
                                    )));
                                }
                                resp.context_menu(|ui| {
                                    if ui.button("📊 Branch Stats (Lines & Files)...").clicked() {
                                        actions.push(LogUiAction::OpenBranchStats(r.name.clone()));
                                        ui.close_menu();
                                    }
                                    if ui.button("Filter Log by Remote Branch").clicked() {
                                        actions.push(LogUiAction::SelectBranchFilter(Some(
                                            r.name.clone(),
                                        )));
                                        ui.close_menu();
                                    }
                                    if ui.button("Checkout").clicked() {
                                        actions.push(LogUiAction::CheckoutRef(r.name.clone()));
                                        ui.close_menu();
                                    }
                                });
                            }
                        });

                    if !tags.is_empty() {
                        egui::CollapsingHeader::new(format!("Tags ({})", tags.len()))
                            .default_open(false)
                            .show(ui, |ui| {
                                for r in tags {
                                    let selected = filter.branch_filter.as_deref() == Some(&r.name);
                                    if ui
                                        .selectable_label(
                                            selected,
                                            RichText::new(format!("🏷 {}", r.name))
                                                .color(palette.text_secondary),
                                        )
                                        .clicked()
                                    {
                                        actions.push(LogUiAction::SelectBranchFilter(Some(
                                            r.name.clone(),
                                        )));
                                    }
                                }
                            });
                    }
                });
        });

    // 2. Right Panel: 3 Independently Resizable Panes:
    //    Top (Commit Message / Multi-Commit Summary), Middle (Changed Files), Bottom (Diff Viewer)
    egui::SidePanel::right("jb_commit_inspector")
        .resizable(true)
        .default_width(560.0)
        .min_width(240.0)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_panel)
                .inner_margin(egui::Margin::same(0))
                .stroke(Stroke::new(1.0_f32, palette.border)),
        )
        .show(ctx, |ui| {
            let max_top = (ui.available_height() - 160.0).max(80.0);
            egui::TopBottomPanel::top("jb_commit_msg_pane")
                .resizable(true)
                .default_height(135.0)
                .min_height(55.0)
                .max_height(max_top)
                .frame(
                    egui::Frame::new()
                        .fill(palette.bg_panel_alt)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .stroke(Stroke::new(1.0_f32, palette.border)),
                )
                .show_inside(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("commit_msg_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if filter.selected_commits.len() > 1 {
                                render_multi_commit_header(
                                    ui,
                                    &filter.selected_commits,
                                    commit_stats,
                                    multi_summary,
                                    palette,
                                    actions,
                                );
                            } else {
                                render_commit_header_panel(
                                    ui,
                                    snapshot,
                                    commit_details,
                                    filter,
                                    palette,
                                    actions,
                                );
                            }
                        });
                });

            let max_mid = (ui.available_height() - 90.0).max(70.0);
            egui::TopBottomPanel::top("jb_changed_files_pane")
                .resizable(true)
                .default_height(180.0)
                .min_height(70.0)
                .max_height(max_mid)
                .frame(
                    egui::Frame::new()
                        .fill(palette.bg_panel)
                        .inner_margin(egui::Margin::symmetric(0, 4))
                        .stroke(Stroke::new(1.0_f32, palette.border)),
                )
                .show_inside(ui, |ui| {
                    if filter.selected_commits.len() > 1 {
                        render_multi_commit_files(
                            ui,
                            &filter.selected_commits,
                            multi_summary,
                            palette,
                        );
                    } else {
                        render_commit_changed_files(
                            ui,
                            snapshot,
                            commit_details,
                            filter,
                            palette,
                            actions,
                        );
                    }
                });

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(palette.bg_window)
                        .inner_margin(egui::Margin::same(0)),
                )
                .show_inside(ui, |ui| {
                    let mut on_annotate = None;
                    let mut on_history = None;
                    render_diff_viewer(
                        ui,
                        current_diff,
                        diff_mode,
                        theme_mode,
                        palette,
                        highlighter,
                        diff_state,
                        &mut on_annotate,
                        &mut on_history,
                    );
                    if let Some(fp) = on_annotate {
                        actions.push(LogUiAction::OpenBlame {
                            file_path: fp,
                            rev: filter.primary_commit().map(|s| s.to_string()),
                        });
                    }
                    if let Some(fp) = on_history {
                        actions.push(LogUiAction::OpenFileHistory(fp));
                    }
                });
        });

    // 3. Center Panel: Filter Bar + Virtualized Commit Graph & Log Table
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(palette.bg_window)
                .inner_margin(egui::Margin::same(0)),
        )
        .show(ctx, |ui| {
            // JetBrains Log Filter Bar
            egui::Frame::new()
                .fill(palette.bg_toolbar)
                .inner_margin(egui::Margin::symmetric(8, 5))
                .stroke(Stroke::new(1.0_f32, palette.border))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("🔍").color(palette.text_muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut filter.search_text)
                                .hint_text("Filter by message or hash...")
                                .desired_width(175.0),
                        );
                        ui.label(RichText::new("User:").color(palette.text_secondary));
                        ui.add(
                            egui::TextEdit::singleline(&mut filter.author_filter)
                                .hint_text("Author")
                                .desired_width(95.0),
                        );
                        ui.label(RichText::new("Path:").color(palette.text_secondary));
                        let path_resp = ui.add(
                            egui::TextEdit::singleline(&mut filter.path_filter)
                                .hint_text("dir/file (Enter)")
                                .desired_width(120.0),
                        );
                        if path_resp.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            actions.push(LogUiAction::ApplyPathFilter);
                        }
                        if !filter.search_text.is_empty()
                            || !filter.author_filter.is_empty()
                            || !filter.path_filter.is_empty()
                        {
                            if ui.small_button("✕ Clear").clicked() {
                                let had_path = !filter.path_filter.is_empty();
                                filter.search_text.clear();
                                filter.author_filter.clear();
                                filter.path_filter.clear();
                                if had_path {
                                    actions.push(LogUiAction::ApplyPathFilter);
                                }
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let sel_hint = if filter.selected_commits.len() > 1 {
                                format!("{} selected (Ctrl/Shift+Click)", filter.selected_commits.len())
                            } else {
                                "Ctrl/Shift+Click multi-select".to_string()
                            };
                            ui.label(
                                RichText::new(format!(
                                    "{} commits  |  {}",
                                    snapshot.commits.len(),
                                    sel_hint
                                ))
                                .small()
                                .color(palette.text_muted),
                            );
                        });
                    });
                });

            let q_text = filter.search_text.to_lowercase();
            let q_author = filter.author_filter.to_lowercase();
            let filtered_indices: Vec<usize> = snapshot
                .commits
                .iter()
                .enumerate()
                .filter(|(_, c)| {
                    let text_ok = q_text.is_empty()
                        || c.subject.to_lowercase().contains(&q_text)
                        || c.short_hash.to_lowercase().contains(&q_text)
                        || c.hash.to_lowercase().contains(&q_text);
                    let author_ok = q_author.is_empty()
                        || c.author_name.to_lowercase().contains(&q_author)
                        || c.author_email.to_lowercase().contains(&q_author);
                    text_ok && author_ok
                })
                .map(|(i, _)| i)
                .collect();

            let is_unfiltered = q_text.is_empty() && q_author.is_empty();

            // Keyboard Up/Down navigation
            if !filtered_indices.is_empty() && !ui.ctx().wants_keyboard_input() {
                let move_delta: isize = if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                    1
                } else if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                    -1
                } else {
                    0
                };
                if move_delta != 0 {
                    let cur_pos = filter.primary_commit().and_then(|h| {
                        filtered_indices
                            .iter()
                            .position(|&idx| snapshot.commits[idx].hash == h)
                    });
                    let next_pos = match cur_pos {
                        Some(p) => (p as isize + move_delta)
                            .clamp(0, (filtered_indices.len() - 1) as isize)
                            as usize,
                        None => 0,
                    };
                    let next_hash = snapshot.commits[filtered_indices[next_pos]].hash.clone();
                    filter.selection_anchor = Some(next_pos);
                    actions.push(LogUiAction::SelectCommits(vec![next_hash]));
                }
            }

            let row_height = 26.0;
            let graph_col_w = if is_unfiltered {
                let max_lanes = graph_rows
                    .iter()
                    .take(200)
                    .map(|g| g.max_cols)
                    .max()
                    .unwrap_or(1)
                    .clamp(1, 10);
                (max_lanes as f32 * 14.0 + 16.0).clamp(44.0, 150.0)
            } else {
                20.0
            };

            let lines_w = 88.0;
            let author_w = 105.0;
            let date_w = 112.0;
            let hash_w = 60.0;

            // Column Header
            egui::Frame::new()
                .fill(palette.bg_panel_alt)
                .inner_margin(egui::Margin::symmetric(8, 3))
                .stroke(Stroke::new(1.0_f32, palette.border))
                .show(ui, |ui| {
                    let avail = ui.available_width();
                    let msg_w = (avail - graph_col_w - lines_w - author_w - date_w - hash_w - 28.0)
                        .max(150.0);

                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [graph_col_w, 16.0],
                            egui::Label::new(RichText::new("Graph").small().color(palette.text_muted)),
                        );
                        ui.add_sized(
                            [msg_w, 16.0],
                            egui::Label::new(
                                RichText::new("Commit Message").small().color(palette.text_muted),
                            ),
                        );
                        ui.add_sized(
                            [lines_w, 16.0],
                            egui::Label::new(RichText::new("Lines").small().color(palette.text_muted)),
                        );
                        ui.add_sized(
                            [author_w, 16.0],
                            egui::Label::new(RichText::new("Author").small().color(palette.text_muted)),
                        );
                        ui.add_sized(
                            [date_w, 16.0],
                            egui::Label::new(RichText::new("Date").small().color(palette.text_muted)),
                        );
                        ui.add_sized(
                            [hash_w, 16.0],
                            egui::Label::new(RichText::new("Hash").small().color(palette.text_muted)),
                        );
                    });
                });

            // Virtualized commit rows
            egui::ScrollArea::vertical()
                .id_salt("commit_log_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, row_height, filtered_indices.len(), |ui, row_range| {
                    let avail = ui.available_width().max(600.0);
                    let msg_w = (avail - graph_col_w - lines_w - author_w - date_w - hash_w - 28.0)
                        .max(150.0);

                    for display_i in row_range {
                        let commit_idx = filtered_indices[display_i];
                        let commit = &snapshot.commits[commit_idx];
                        let is_selected = filter.is_selected(&commit.hash);

                        let (rect, resp) = ui.allocate_exact_size(
                            egui::vec2(avail, row_height),
                            egui::Sense::click(),
                        );

                        let pill_rect = rect.shrink2(egui::vec2(4.0, 1.0));
                        if is_selected {
                            ui.painter().rect_filled(
                                pill_rect,
                                CornerRadius::same(5),
                                palette.bg_selected,
                            );
                        } else if resp.hovered() {
                            ui.painter().rect_filled(
                                pill_rect,
                                CornerRadius::same(5),
                                palette.bg_hover,
                            );
                        }

                        if resp.clicked() {
                            let mods = ui.input(|i| i.modifiers);
                            if mods.shift {
                                let anchor = filter.selection_anchor.unwrap_or(display_i);
                                let (lo, hi) = if anchor <= display_i {
                                    (anchor, display_i)
                                } else {
                                    (display_i, anchor)
                                };
                                let range_hashes: Vec<String> = (lo..=hi)
                                    .map(|di| snapshot.commits[filtered_indices[di]].hash.clone())
                                    .collect();
                                actions.push(LogUiAction::SelectCommits(range_hashes));
                            } else if mods.ctrl || mods.command {
                                let mut next = filter.selected_commits.clone();
                                if let Some(pos) = next.iter().position(|h| h == &commit.hash) {
                                    if next.len() > 1 {
                                        next.remove(pos);
                                    }
                                } else {
                                    next.push(commit.hash.clone());
                                }
                                filter.selection_anchor = Some(display_i);
                                actions.push(LogUiAction::SelectCommits(next));
                            } else {
                                filter.selection_anchor = Some(display_i);
                                actions.push(LogUiAction::SelectCommits(vec![commit.hash.clone()]));
                            }
                        }

                        resp.context_menu(|ui| {
                            if ui.button("Copy Revision Hash").clicked() {
                                actions.push(LogUiAction::CopyText(commit.hash.clone()));
                                ui.close_menu();
                            }
                            if ui.button("Copy Commit Message").clicked() {
                                actions.push(LogUiAction::CopyText(commit.subject.clone()));
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Checkout Revision").clicked() {
                                actions.push(LogUiAction::CheckoutRef(commit.hash.clone()));
                                ui.close_menu();
                            }
                            if ui.button("New Branch from Here...").clicked() {
                                actions.push(LogUiAction::PromptNewBranch(commit.hash.clone()));
                                ui.close_menu();
                            }
                            if ui.button("Cherry-Pick").clicked() {
                                actions.push(LogUiAction::CherryPick(commit.hash.clone()));
                                ui.close_menu();
                            }
                            ui.separator();
                            ui.menu_button("Reset Current Branch to Here", |ui| {
                                if ui.button("Soft (keep staged & working tree)").clicked() {
                                    actions.push(LogUiAction::ResetCommit {
                                        mode: "--soft".into(),
                                        hash: commit.hash.clone(),
                                    });
                                    ui.close_menu();
                                }
                                if ui.button("Mixed (keep working tree)").clicked() {
                                    actions.push(LogUiAction::ResetCommit {
                                        mode: "--mixed".into(),
                                        hash: commit.hash.clone(),
                                    });
                                    ui.close_menu();
                                }
                                if ui
                                    .button(
                                        RichText::new("Hard (discard all local changes)")
                                            .color(palette.status_untracked),
                                    )
                                    .clicked()
                                {
                                    actions.push(LogUiAction::ResetCommit {
                                        mode: "--hard".into(),
                                        hash: commit.hash.clone(),
                                    });
                                    ui.close_menu();
                                }
                            });
                        });

                        let painter = ui.painter();

                        // Paint DAG commit graph
                        let graph_rect = egui::Rect::from_min_size(
                            rect.min + egui::vec2(6.0, 0.0),
                            egui::vec2(graph_col_w, row_height),
                        );
                        if is_unfiltered {
                            if let Some(grow) = graph_rows.get(commit_idx) {
                                paint_graph_row(painter, graph_rect, grow, palette);
                            }
                        } else {
                            let c = Pos2::new(graph_rect.min.x + 8.0, graph_rect.center().y);
                            painter.circle_filled(c, 3.5, palette.lane_color(0));
                        }

                        // Paint Ref Badges + Commit Subject
                        let msg_x = rect.min.x + 8.0 + graph_col_w;
                        let msg_clip = egui::Rect::from_min_size(
                            Pos2::new(msg_x, rect.min.y),
                            egui::vec2(msg_w, row_height),
                        );
                        let msg_painter = painter.with_clip_rect(msg_clip);
                        let mut cursor_x = msg_x;
                        let center_y = rect.center().y;

                        for badge in &commit.refs {
                            let (bg, fg) = match badge.kind {
                                RefKind::Head => (palette.badge_head_bg, palette.badge_head_fg),
                                RefKind::LocalBranch => {
                                    (palette.badge_local_bg, palette.badge_local_fg)
                                }
                                RefKind::RemoteBranch => {
                                    (palette.badge_remote_bg, palette.badge_remote_fg)
                                }
                                RefKind::Tag => (palette.badge_tag_bg, palette.badge_tag_fg),
                            };
                            let galley = msg_painter.layout_no_wrap(
                                badge.label.clone(),
                                FontId::proportional(11.0),
                                fg,
                            );
                            let pill_w = galley.size().x + 10.0;
                            let pill_h = 16.0;
                            let pill_rect = egui::Rect::from_min_size(
                                Pos2::new(cursor_x, center_y - pill_h * 0.5),
                                egui::vec2(pill_w, pill_h),
                            );
                            msg_painter.rect_filled(pill_rect, CornerRadius::same(3), bg);
                            msg_painter.galley(
                                Pos2::new(cursor_x + 5.0, center_y - galley.size().y * 0.5),
                                galley,
                                fg,
                            );
                            cursor_x += pill_w + 4.0;
                        }

                        let subject_color = if commit.parents.len() > 1 {
                            palette.text_secondary
                        } else {
                            palette.text_primary
                        };
                        msg_painter.text(
                            Pos2::new(cursor_x + 2.0, center_y),
                            egui::Align2::LEFT_CENTER,
                            &commit.subject,
                            FontId::proportional(12.5),
                            subject_color,
                        );

                        // Paint Per-Commit Changed Lines (+add -del)
                        let lines_x = msg_x + msg_w + 6.0;
                        let lines_clip = egui::Rect::from_min_size(
                            Pos2::new(lines_x, rect.min.y),
                            egui::vec2(lines_w, row_height),
                        );
                        let lp = painter.with_clip_rect(lines_clip);
                        if let Some(st) = commit_stats.get(&commit.hash) {
                            let add_txt = format!("+{}", st.additions);
                            let del_txt = format!("-{}", st.deletions);
                            let add_g = lp.layout_no_wrap(
                                add_txt,
                                FontId::monospace(11.0),
                                palette.status_added,
                            );
                            let add_w = add_g.size().x;
                            lp.galley(
                                Pos2::new(lines_x, center_y - add_g.size().y * 0.5),
                                add_g,
                                palette.status_added,
                            );
                            lp.text(
                                Pos2::new(lines_x + add_w + 5.0, center_y),
                                egui::Align2::LEFT_CENTER,
                                del_txt,
                                FontId::monospace(11.0),
                                palette.status_untracked,
                            );
                        } else {
                            lp.text(
                                Pos2::new(lines_x, center_y),
                                egui::Align2::LEFT_CENTER,
                                "…",
                                FontId::monospace(11.0),
                                palette.text_muted,
                            );
                        }

                        // Paint Author
                        let author_x = lines_x + lines_w + 4.0;
                        let author_clip = egui::Rect::from_min_size(
                            Pos2::new(author_x, rect.min.y),
                            egui::vec2(author_w, row_height),
                        );
                        painter.with_clip_rect(author_clip).text(
                            Pos2::new(author_x, center_y),
                            egui::Align2::LEFT_CENTER,
                            &commit.author_name,
                            FontId::proportional(12.0),
                            palette.text_secondary,
                        );

                        // Paint Date
                        let date_x = author_x + author_w + 4.0;
                        painter.text(
                            Pos2::new(date_x, center_y),
                            egui::Align2::LEFT_CENTER,
                            format_timestamp(commit.timestamp),
                            FontId::proportional(11.5),
                            palette.text_muted,
                        );

                        // Paint Short Hash
                        let hash_x = date_x + date_w + 4.0;
                        painter.text(
                            Pos2::new(hash_x, center_y),
                            egui::Align2::LEFT_CENTER,
                            &commit.short_hash,
                            FontId::monospace(11.5),
                            palette.text_muted,
                        );
                    }
                });
        });
}

fn paint_graph_row(painter: &egui::Painter, rect: egui::Rect, row: &GraphRow, palette: &JbPalette) {
    let lane_w = 14.0;
    let cy = rect.center().y;
    let top_y = rect.min.y;
    let bot_y = rect.max.y;

    let col_x = |col: usize| -> f32 { rect.min.x + 8.0 + col as f32 * lane_w };

    for edge in &row.incoming_edges {
        let color = palette.lane_color(edge.color_idx);
        let p0 = Pos2::new(col_x(edge.from_col), top_y);
        let p1 = Pos2::new(col_x(edge.to_col), cy);
        if edge.from_col == edge.to_col {
            painter.line_segment([p0, p1], Stroke::new(1.8_f32, color));
        } else {
            let mid = Pos2::new(p0.x, (top_y + cy) * 0.55);
            painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                [p0, mid, Pos2::new(p1.x, (top_y + cy) * 0.45), p1],
                false,
                Color32::TRANSPARENT,
                Stroke::new(1.8_f32, color),
            ));
        }
    }

    for edge in &row.outgoing_edges {
        let color = palette.lane_color(edge.color_idx);
        let p0 = Pos2::new(col_x(edge.from_col), cy);
        let p1 = Pos2::new(col_x(edge.to_col), bot_y);
        if edge.from_col == edge.to_col {
            painter.line_segment([p0, p1], Stroke::new(1.8_f32, color));
        } else {
            painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                [
                    p0,
                    Pos2::new(p0.x, (cy + bot_y) * 0.55),
                    Pos2::new(p1.x, (cy + bot_y) * 0.45),
                    p1,
                ],
                false,
                Color32::TRANSPARENT,
                Stroke::new(1.8_f32, color),
            ));
        }
    }

    let dot_pos = Pos2::new(col_x(row.commit_col), cy);
    let dot_color = palette.lane_color(row.commit_color);
    painter.circle_filled(dot_pos, 4.2, dot_color);
    painter.circle_stroke(dot_pos, 4.2, Stroke::new(1.2_f32, palette.bg_window));
}

fn render_multi_commit_header(
    ui: &mut egui::Ui,
    selected_hashes: &[String],
    commit_stats: &HashMap<String, CommitStats>,
    multi_summary: Option<&MultiCommitSummary>,
    palette: &JbPalette,
    actions: &mut Vec<LogUiAction>,
) {
    let (total_add, total_del) = match multi_summary {
        Some(ms) if ms.hashes == selected_hashes => (ms.total_additions, ms.total_deletions),
        _ => {
            let mut a = 0;
            let mut d = 0;
            for h in selected_hashes {
                if let Some(st) = commit_stats.get(h) {
                    a += st.additions;
                    d += st.deletions;
                }
            }
            (a, d)
        }
    };
    let total_changed = total_add + total_del;
    let net = total_add as isize - total_del as isize;

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{} Commits Selected", selected_hashes.len()))
                .strong()
                .size(14.0)
                .color(palette.badge_head_bg),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("📋 Copy Stats").clicked() {
                let mut txt = format!(
                    "Selected {} commits: +{} -{} (Total: {}, Net: {:+})\n",
                    selected_hashes.len(),
                    total_add,
                    total_del,
                    total_changed,
                    net
                );
                if let Some(ms) = multi_summary {
                    txt.push_str(&format!("Files touched: {}\n", ms.files.len()));
                    for f in &ms.files {
                        txt.push_str(&format!(
                            "[{}] {} (+{} -{})\n",
                            f.status.badge(),
                            f.path,
                            f.additions,
                            f.deletions
                        ));
                    }
                }
                actions.push(LogUiAction::CopyText(txt));
            }
            if ui.small_button("Keep First Only").clicked() {
                if let Some(first) = selected_hashes.first() {
                    actions.push(LogUiAction::SelectCommits(vec![first.clone()]));
                }
            }
        });
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("+{total_add}"))
                .monospace()
                .strong()
                .color(palette.status_added),
        );
        ui.label(
            RichText::new(format!("-{total_del}"))
                .monospace()
                .strong()
                .color(palette.status_untracked),
        );
        ui.label(
            RichText::new(format!("  Total: {total_changed} lines"))
                .monospace()
                .color(palette.text_primary),
        );
        ui.label(
            RichText::new(format!("  Net: {net:+}"))
                .monospace()
                .color(palette.text_secondary),
        );
    });
}

fn render_multi_commit_files(
    ui: &mut egui::Ui,
    selected_hashes: &[String],
    multi_summary: Option<&MultiCommitSummary>,
    palette: &JbPalette,
) {
    let Some(ms) = multi_summary.filter(|ms| ms.hashes == selected_hashes) else {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.spinner();
            ui.label(
                RichText::new("Aggregating changed files across selected commits...")
                    .color(palette.text_muted),
            );
        });
        return;
    };

    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(
            RichText::new(format!(
                "Aggregated Changed Files ({}) — sorted by lines changed",
                ms.files.len()
            ))
            .small()
            .strong()
            .color(palette.text_secondary),
        );
    });

    egui::ScrollArea::vertical()
        .id_salt("multi_commit_files_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, 21.0, ms.files.len(), |ui, range| {
            for i in range {
                let file = &ms.files[i];
                let col = status_color(file.status, palette);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(file.status.badge())
                            .monospace()
                            .strong()
                            .color(col),
                    );
                    ui.label(RichText::new(&file.path).color(col));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(8.0);
                        if file.deletions > 0 {
                            ui.label(
                                RichText::new(format!("-{}", file.deletions))
                                    .small()
                                    .monospace()
                                    .color(palette.status_untracked),
                            );
                        }
                        if file.additions > 0 {
                            ui.label(
                                RichText::new(format!("+{}", file.additions))
                                    .small()
                                    .monospace()
                                    .color(palette.status_added),
                            );
                        }
                    });
                });
            }
        });
}

fn render_commit_header_panel(
    ui: &mut egui::Ui,
    snapshot: &RepoSnapshot,
    details: Option<&CommitDetails>,
    filter: &LogFilterState,
    palette: &JbPalette,
    actions: &mut Vec<LogUiAction>,
) {
    let selected_commit: Option<&CommitInfo> = filter
        .primary_commit()
        .and_then(|h| snapshot.commits.iter().find(|c| c.hash == h));

    let Some(commit) = selected_commit else {
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new("Select a commit to inspect changed files and diff")
                    .color(palette.text_muted),
            );
        });
        return;
    };

    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(&commit.subject)
                .strong()
                .size(13.5)
                .color(palette.text_primary),
        );
    });
    ui.horizontal_wrapped(|ui| {
        if ui
            .small_button(format!("📋 {}", commit.short_hash))
            .on_hover_text("Copy full commit hash")
            .clicked()
        {
            actions.push(LogUiAction::CopyText(commit.hash.clone()));
        }
        ui.label(
            RichText::new(format!(
                "{} <{}>  •  {}",
                commit.author_name,
                commit.author_email,
                format_timestamp(commit.timestamp)
            ))
            .small()
            .color(palette.text_secondary),
        );
        if let Some(det) = details {
            ui.label(
                RichText::new(format!("  +{}", det.total_additions))
                    .small()
                    .monospace()
                    .strong()
                    .color(palette.status_added),
            );
            ui.label(
                RichText::new(format!("-{}", det.total_deletions))
                    .small()
                    .monospace()
                    .strong()
                    .color(palette.status_untracked),
            );
        }
    });
    if !commit.parents.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Parents:").small().color(palette.text_muted));
            for p in &commit.parents {
                let short: String = p.chars().take(7).collect();
                if ui
                    .small_button(&short)
                    .on_hover_text("Jump to parent commit")
                    .clicked()
                {
                    actions.push(LogUiAction::SelectCommits(vec![p.clone()]));
                }
            }
        });
    }
    if !commit.body.is_empty() {
        ui.add_space(2.0);
        ui.label(
            RichText::new(&commit.body)
                .small()
                .color(palette.text_secondary),
        );
    }
}

fn render_commit_changed_files(
    ui: &mut egui::Ui,
    snapshot: &RepoSnapshot,
    details: Option<&CommitDetails>,
    filter: &LogFilterState,
    palette: &JbPalette,
    actions: &mut Vec<LogUiAction>,
) {
    let selected_commit: Option<&CommitInfo> = filter
        .primary_commit()
        .and_then(|h| snapshot.commits.iter().find(|c| c.hash == h));

    let Some(commit) = selected_commit else {
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new("No commit selected").color(palette.text_muted));
        });
        return;
    };

    let Some(det) = details else {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.spinner();
            ui.label(RichText::new("Loading changed files...").color(palette.text_muted));
        });
        return;
    };

    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(
            RichText::new(format!("Changed Files ({})", det.files.len()))
                .small()
                .strong()
                .color(palette.text_secondary),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!("+{}", det.total_additions))
                .small()
                .monospace()
                .strong()
                .color(palette.status_added),
        );
        ui.label(
            RichText::new(format!("-{}", det.total_deletions))
                .small()
                .monospace()
                .strong()
                .color(palette.status_untracked),
        );
    });
    ui.add_space(2.0);

    egui::ScrollArea::vertical()
        .id_salt("changed_files_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, 24.0, det.files.len(), |ui, range| {
            for i in range {
                let file = &det.files[i];
                let is_sel = filter.selected_file_path.as_deref() == Some(file.path.as_str());
                let col = status_color(file.status, palette);
                let badge_bg = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 38);

                let row_frame = egui::Frame::new()
                    .fill(if is_sel {
                        palette.bg_selected
                    } else {
                        Color32::TRANSPARENT
                    })
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(8, 2));

                let resp = row_frame
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            egui::Frame::new()
                                .fill(badge_bg)
                                .corner_radius(CornerRadius::same(3))
                                .inner_margin(egui::Margin::symmetric(4, 0))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(file.status.badge())
                                            .small()
                                            .monospace()
                                            .strong()
                                            .color(col),
                                    );
                                });
                            let label_text = if let Some(old) = &file.old_path {
                                format!("{}  ←  {}", file.path, old)
                            } else {
                                file.path.clone()
                            };
                            let text_col = if is_sel {
                                Color32::WHITE
                            } else {
                                palette.text_primary
                            };
                            let r = ui
                                .add(
                                    egui::Label::new(RichText::new(label_text).color(text_col))
                                        .truncate()
                                        .selectable(false)
                                        .sense(egui::Sense::click()),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if file.deletions > 0 {
                                    ui.label(
                                        RichText::new(format!("-{}", file.deletions))
                                            .small()
                                            .monospace()
                                            .color(palette.status_untracked),
                                    );
                                }
                                if file.additions > 0 {
                                    ui.label(
                                        RichText::new(format!("+{}", file.additions))
                                            .small()
                                            .monospace()
                                            .color(palette.status_added),
                                    );
                                }
                            });
                            r
                        })
                        .inner
                    })
                    .inner;

                if resp.clicked() {
                    actions.push(LogUiAction::SelectFile {
                        hash: commit.hash.clone(),
                        path: file.path.clone(),
                    });
                }
                resp.context_menu(|ui| {
                    if ui.button("Show History for File").clicked() {
                        actions.push(LogUiAction::OpenFileHistory(file.path.clone()));
                        ui.close_menu();
                    }
                    if ui.button("Annotate (Git Blame)").clicked() {
                        actions.push(LogUiAction::OpenBlame {
                            file_path: file.path.clone(),
                            rev: Some(commit.hash.clone()),
                        });
                        ui.close_menu();
                    }
                    if ui.button("Reveal in Explorer").clicked() {
                        actions.push(LogUiAction::RevealInExplorer(file.path.clone()));
                        ui.close_menu();
                    }
                    if ui.button("Copy File Path").clicked() {
                        actions.push(LogUiAction::CopyText(file.path.clone()));
                        ui.close_menu();
                    }
                });
            }
        });
}

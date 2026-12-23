use crate::git::{DiffData, FileStatus, RepoSnapshot};
use crate::state::DiffMode;
use crate::theme::{JbPalette, ThemeMode};
use crate::ui::diff_view::{render_diff_viewer, DiffViewerState, SyntaxHighlighter};
use crate::ui::log_view::status_color;
use eframe::egui::{self, RichText, Stroke};

pub enum CommitUiAction {
    SelectLocalFile {
        path: String,
        staged: bool,
        untracked: bool,
    },
    StageFile(String),
    UnstageFile(String),
    PromptDiscard {
        path: String,
        untracked: bool,
    },
    RevealInExplorer(String),
    StageAll,
    UnstageAll,
    Commit {
        message: String,
        amend: bool,
    },
    StashPush {
        message: String,
        include_untracked: bool,
    },
    OpenFileHistory(String),
    OpenBlame(String),
}

#[derive(Default)]
pub struct LocalCommitState {
    pub selected_path: Option<String>,
    pub selected_staged: bool,
    pub commit_message: String,
    pub amend: bool,
    pub stash_message: String,
    pub stash_untracked: bool,
}

pub fn render_commit_view(
    ctx: &egui::Context,
    snapshot: &RepoSnapshot,
    local_state: &mut LocalCommitState,
    current_diff: Option<&DiffData>,
    diff_mode: &mut DiffMode,
    theme_mode: ThemeMode,
    palette: &JbPalette,
    highlighter: &SyntaxHighlighter,
    diff_state: &mut DiffViewerState,
    actions: &mut Vec<CommitUiAction>,
) {
    // Left Panel: Staged & Unstaged Changes + Resizable Commit/Stash Box
    egui::SidePanel::left("jb_local_changes_panel")
        .resizable(true)
        .default_width(340.0)
        .min_width(220.0)
        .max_width(900.0)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_panel)
                .inner_margin(egui::Margin::same(0))
                .stroke(Stroke::new(1.0, palette.border)),
        )
        .show(ctx, |ui| {
            let staged_files: Vec<_> = snapshot.local_changes.iter().filter(|c| c.staged).collect();
            let unstaged_files: Vec<_> = snapshot
                .local_changes
                .iter()
                .filter(|c| c.unstaged)
                .collect();

            let max_bot = (ui.available_height() - 100.0).max(110.0);
            egui::TopBottomPanel::bottom("jb_commit_box_pane")
                .resizable(true)
                .default_height(195.0)
                .min_height(110.0)
                .max_height(max_bot)
                .frame(
                    egui::Frame::new()
                        .fill(palette.bg_panel_alt)
                        .inner_margin(egui::Margin::same(8))
                        .stroke(Stroke::new(1.0, palette.border)),
                )
                .show_inside(ui, |ui| {
                    // Commit message box
                    ui.label(
                        RichText::new("Commit Message")
                            .small()
                            .color(palette.text_secondary),
                    );
                    let text_h = (ui.available_height() - 78.0).max(40.0);
                    egui::ScrollArea::vertical()
                        .id_salt("commit_msg_edit_scroll")
                        .max_height(text_h)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut local_state.commit_message)
                                    .desired_rows(3)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("Summary of your changes..."),
                            );
                        });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut local_state.amend, "Amend");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let can_commit = !local_state.commit_message.trim().is_empty()
                                && (!staged_files.is_empty() || local_state.amend);
                            if ui
                                .add_enabled(can_commit, egui::Button::new("Commit"))
                                .clicked()
                            {
                                actions.push(CommitUiAction::Commit {
                                    message: local_state.commit_message.clone(),
                                    amend: local_state.amend,
                                });
                            }
                        });
                    });

                    ui.separator();

                    // Quick Shelve / Stash box
                    ui.horizontal(|ui| {
                        let stash_w = (ui.available_width() - 105.0).max(80.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut local_state.stash_message)
                                .hint_text("Stash / Shelve message...")
                                .desired_width(stash_w),
                        );
                        ui.checkbox(&mut local_state.stash_untracked, "-u")
                            .on_hover_text("Include untracked files");
                        if ui
                            .add_enabled(
                                !snapshot.local_changes.is_empty(),
                                egui::Button::new("Stash"),
                            )
                            .clicked()
                        {
                            actions.push(CommitUiAction::StashPush {
                                message: local_state.stash_message.clone(),
                                include_untracked: local_state.stash_untracked,
                            });
                        }
                    });
                });

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(palette.bg_panel)
                        .inner_margin(egui::Margin::same(8)),
                )
                .show_inside(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Local Changes ({})",
                                snapshot.local_changes.len()
                            ))
                            .strong()
                            .color(palette.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Unstage All").clicked() {
                                actions.push(CommitUiAction::UnstageAll);
                            }
                            if ui.small_button("Stage All").clicked() {
                                actions.push(CommitUiAction::StageAll);
                            }
                        });
                    });
                    ui.separator();

                    egui::ScrollArea::vertical()
                        .id_salt("local_changes_list")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            egui::CollapsingHeader::new(format!("Staged ({})", staged_files.len()))
                                .default_open(true)
                                .show(ui, |ui| {
                                    if staged_files.is_empty() {
                                        ui.label(
                                            RichText::new("No staged files")
                                                .small()
                                                .color(palette.text_muted),
                                        );
                                    }
                                    for item in &staged_files {
                                        let is_sel = local_state.selected_path.as_deref()
                                            == Some(item.path.as_str())
                                            && local_state.selected_staged;
                                        let col = status_color(item.status, palette);
                                        ui.horizontal(|ui| {
                                            if ui
                                                .small_button("−")
                                                .on_hover_text("Unstage file")
                                                .clicked()
                                            {
                                                actions.push(CommitUiAction::UnstageFile(
                                                    item.path.clone(),
                                                ));
                                            }
                                            ui.label(
                                                RichText::new(item.status.badge())
                                                    .monospace()
                                                    .strong()
                                                    .color(col),
                                            );
                                            let r = ui.selectable_label(
                                                is_sel,
                                                RichText::new(&item.path).color(col),
                                            );
                                            if r.clicked() {
                                                local_state.selected_path = Some(item.path.clone());
                                                local_state.selected_staged = true;
                                                actions.push(CommitUiAction::SelectLocalFile {
                                                    path: item.path.clone(),
                                                    staged: true,
                                                    untracked: false,
                                                });
                                            }
                                            r.context_menu(|ui| {
                                                if ui.button("Unstage File").clicked() {
                                                    actions.push(CommitUiAction::UnstageFile(
                                                        item.path.clone(),
                                                    ));
                                                    ui.close_menu();
                                                }
                                                if ui.button("Reveal in Explorer").clicked() {
                                                    actions.push(CommitUiAction::RevealInExplorer(
                                                        item.path.clone(),
                                                    ));
                                                    ui.close_menu();
                                                }
                                                if ui.button("Show File History").clicked() {
                                                    actions.push(CommitUiAction::OpenFileHistory(
                                                        item.path.clone(),
                                                    ));
                                                    ui.close_menu();
                                                }
                                                if ui.button("Annotate (Git Blame)").clicked() {
                                                    actions.push(CommitUiAction::OpenBlame(
                                                        item.path.clone(),
                                                    ));
                                                    ui.close_menu();
                                                }
                                            });
                                        });
                                    }
                                });

                            ui.add_space(6.0);

                            egui::CollapsingHeader::new(format!(
                                "Changes / Unstaged ({})",
                                unstaged_files.len()
                            ))
                            .default_open(true)
                            .show(ui, |ui| {
                                if unstaged_files.is_empty() {
                                    ui.label(
                                        RichText::new("Working tree clean")
                                            .small()
                                            .color(palette.text_muted),
                                    );
                                }
                                for item in &unstaged_files {
                                    let is_sel = local_state.selected_path.as_deref()
                                        == Some(item.path.as_str())
                                        && !local_state.selected_staged;
                                    let col = status_color(item.status, palette);
                                    let is_untracked = item.status == FileStatus::Untracked;
                                    ui.horizontal(|ui| {
                                        if ui
                                            .small_button("+")
                                            .on_hover_text("Stage file")
                                            .clicked()
                                        {
                                            actions.push(CommitUiAction::StageFile(
                                                item.path.clone(),
                                            ));
                                        }
                                        ui.label(
                                            RichText::new(item.status.badge())
                                                .monospace()
                                                .strong()
                                                .color(col),
                                        );
                                        let r = ui.selectable_label(
                                            is_sel,
                                            RichText::new(&item.path).color(col),
                                        );
                                        if r.clicked() {
                                            local_state.selected_path = Some(item.path.clone());
                                            local_state.selected_staged = false;
                                            actions.push(CommitUiAction::SelectLocalFile {
                                                path: item.path.clone(),
                                                staged: false,
                                                untracked: is_untracked,
                                            });
                                        }
                                        r.context_menu(|ui| {
                                            if ui.button("Stage File").clicked() {
                                                actions.push(CommitUiAction::StageFile(
                                                    item.path.clone(),
                                                ));
                                                ui.close_menu();
                                            }
                                            if ui.button("Reveal in Explorer").clicked() {
                                                actions.push(CommitUiAction::RevealInExplorer(
                                                    item.path.clone(),
                                                ));
                                                ui.close_menu();
                                            }
                                            if !is_untracked {
                                                if ui.button("Show File History").clicked() {
                                                    actions.push(CommitUiAction::OpenFileHistory(
                                                        item.path.clone(),
                                                    ));
                                                    ui.close_menu();
                                                }
                                                if ui.button("Annotate (Git Blame)").clicked() {
                                                    actions.push(CommitUiAction::OpenBlame(
                                                        item.path.clone(),
                                                    ));
                                                    ui.close_menu();
                                                }
                                            }
                                            ui.separator();
                                            if ui
                                                .button(
                                                    RichText::new(if is_untracked {
                                                        "Delete Untracked File..."
                                                    } else {
                                                        "Discard Changes..."
                                                    })
                                                    .color(palette.status_untracked),
                                                )
                                                .clicked()
                                            {
                                                actions.push(CommitUiAction::PromptDiscard {
                                                    path: item.path.clone(),
                                                    untracked: is_untracked,
                                                });
                                                ui.close_menu();
                                            }
                                        });
                                    });
                                }
                            });
                        });
                });
        });

    // Center Panel: Diff Viewer for selected local file
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(palette.bg_window))
        .show(ctx, |ui| {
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
                actions.push(CommitUiAction::OpenBlame(fp));
            }
            if let Some(fp) = on_history {
                actions.push(CommitUiAction::OpenFileHistory(fp));
            }
        });
}

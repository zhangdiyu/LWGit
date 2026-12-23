use crate::git::{BranchStatsMode, BranchStatsResult, DiffData, RefKind, RepoSnapshot};
use crate::state::DiffMode;
use crate::theme::{JbPalette, ThemeMode};
use crate::ui::diff_view::{render_diff_viewer, DiffViewerState, SyntaxHighlighter};
use crate::ui::log_view::status_color;
use eframe::egui::{self, CornerRadius, RichText, Stroke};

pub enum BranchStatsAction {
    Analyze {
        target_branch: String,
        base_branch: Option<String>,
    },
    SelectFileDiff {
        target_branch: String,
        base_branch: Option<String>,
        file_path: String,
    },
    CopyReport(String),
}

pub struct BranchStatsUiState {
    pub target_branch: String,
    pub base_branch: String,
    pub mode: BranchStatsMode,
    pub file_filter: String,
    pub selected_file: Option<String>,
    pub result: Option<BranchStatsResult>,
    pub is_loading: bool,
}

impl Default for BranchStatsUiState {
    fn default() -> Self {
        Self {
            target_branch: String::new(),
            base_branch: String::new(),
            mode: BranchStatsMode::CompareToBase,
            file_filter: String::new(),
            selected_file: None,
            result: None,
            is_loading: false,
        }
    }
}

impl BranchStatsUiState {
    pub fn ensure_defaults(&mut self, snapshot: &RepoSnapshot) {
        if self.target_branch.is_empty() && !snapshot.current_branch.is_empty() {
            self.target_branch = snapshot.current_branch.clone();
        }
        if self.base_branch.is_empty() {
            let candidates = ["main", "master", "develop", "origin/main", "origin/master"];
            for c in candidates {
                if snapshot.refs.iter().any(|r| r.name == c) {
                    self.base_branch = c.to_string();
                    break;
                }
            }
            if self.base_branch.is_empty() {
                if let Some(first) = snapshot
                    .refs
                    .iter()
                    .find(|r| matches!(r.kind, RefKind::LocalBranch | RefKind::RemoteBranch))
                {
                    self.base_branch = first.name.clone();
                }
            }
        }
    }
}

pub fn render_branch_stats_view(
    ctx: &egui::Context,
    snapshot: &RepoSnapshot,
    state: &mut BranchStatsUiState,
    current_diff: Option<&DiffData>,
    diff_mode: &mut DiffMode,
    theme_mode: ThemeMode,
    palette: &JbPalette,
    highlighter: &SyntaxHighlighter,
    diff_state: &mut DiffViewerState,
    actions: &mut Vec<BranchStatsAction>,
) {
    state.ensure_defaults(snapshot);

    let branch_names: Vec<String> = snapshot
        .refs
        .iter()
        .filter(|r| matches!(r.kind, RefKind::LocalBranch | RefKind::RemoteBranch))
        .map(|r| r.name.clone())
        .collect();

    // Top control bar
    egui::TopBottomPanel::top("jb_branch_stats_controls")
        .frame(
            egui::Frame::new()
                .fill(palette.bg_panel)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .stroke(Stroke::new(1.0_f32, palette.border)),
        )
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Target Branch:")
                        .strong()
                        .color(palette.text_primary),
                );
                egui::ComboBox::from_id_salt("branch_stats_target")
                    .selected_text(&state.target_branch)
                    .width(190.0)
                    .show_ui(ui, |ui| {
                        for b in &branch_names {
                            ui.selectable_value(&mut state.target_branch, b.clone(), b);
                        }
                    });

                ui.separator();

                ui.selectable_value(
                    &mut state.mode,
                    BranchStatsMode::CompareToBase,
                    "Compare vs Base",
                );
                ui.selectable_value(
                    &mut state.mode,
                    BranchStatsMode::FullBranch,
                    "Full Branch (All Lines)",
                );

                if state.mode == BranchStatsMode::CompareToBase {
                    ui.label(RichText::new("Base:").color(palette.text_secondary));
                    egui::ComboBox::from_id_salt("branch_stats_base")
                        .selected_text(&state.base_branch)
                        .width(180.0)
                        .show_ui(ui, |ui| {
                            for b in &branch_names {
                                ui.selectable_value(&mut state.base_branch, b.clone(), b);
                            }
                        });
                }

                ui.separator();

                let can_run = !state.target_branch.is_empty()
                    && (state.mode == BranchStatsMode::FullBranch || !state.base_branch.is_empty());
                if ui
                    .add_enabled(can_run, egui::Button::new("▶ Analyze Branch"))
                    .clicked()
                {
                    let base = match state.mode {
                        BranchStatsMode::CompareToBase => Some(state.base_branch.clone()),
                        BranchStatsMode::FullBranch => None,
                    };
                    state.is_loading = true;
                    state.selected_file = None;
                    actions.push(BranchStatsAction::Analyze {
                        target_branch: state.target_branch.clone(),
                        base_branch: base,
                    });
                }

                if state.is_loading {
                    ui.spinner();
                }

                if let Some(res) = &state.result {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("📋 Copy Report").clicked() {
                            let mut report = String::new();
                            let header = match &res.base_branch {
                                Some(b) => format!("Branch Stats: {} (vs {})", res.target_branch, b),
                                None => format!("Branch Stats: {} (Full Branch)", res.target_branch),
                            };
                            report.push_str(&format!("{header}\n"));
                            let total = res.total_additions + res.total_deletions;
                            let net = res.total_additions as isize - res.total_deletions as isize;
                            report.push_str(&format!(
                                "Commits: {} | Files: {} | +{} -{} | Total: {} | Net: {:+}\n\n",
                                res.commit_count,
                                res.files.len(),
                                res.total_additions,
                                res.total_deletions,
                                total,
                                net
                            ));
                            for f in &res.files {
                                report.push_str(&format!(
                                    "[{}] {} (+{} -{})\n",
                                    f.status.badge(),
                                    f.path,
                                    f.additions,
                                    f.deletions
                                ));
                            }
                            actions.push(BranchStatsAction::CopyReport(report));
                        }
                    });
                }
            });

            // Summary KPI strip
            if let Some(res) = &state.result {
                ui.add_space(6.0);
                let total_changed = res.total_additions + res.total_deletions;
                let net_lines = res.total_additions as isize - res.total_deletions as isize;
                ui.horizontal_wrapped(|ui| {
                    kpi_pill(
                        ui,
                        "Commits",
                        &res.commit_count.to_string(),
                        palette.text_primary,
                        palette,
                    );
                    kpi_pill(
                        ui,
                        "Files Changed",
                        &res.files.len().to_string(),
                        palette.status_modified,
                        palette,
                    );
                    kpi_pill(
                        ui,
                        "Additions",
                        &format!("+{}", res.total_additions),
                        palette.status_added,
                        palette,
                    );
                    kpi_pill(
                        ui,
                        "Deletions",
                        &format!("-{}", res.total_deletions),
                        palette.status_untracked,
                        palette,
                    );
                    kpi_pill(
                        ui,
                        "Total Changed",
                        &total_changed.to_string(),
                        palette.badge_head_bg,
                        palette,
                    );
                    kpi_pill(
                        ui,
                        "Net Lines",
                        &format!("{net_lines:+}"),
                        if net_lines >= 0 {
                            palette.status_added
                        } else {
                            palette.status_untracked
                        },
                        palette,
                    );
                });
            }
        });

    // Left Panel: Changed Files List
    egui::SidePanel::left("jb_branch_stats_files")
        .resizable(true)
        .default_width(430.0)
        .min_width(280.0)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_panel)
                .inner_margin(egui::Margin::same(8))
                .stroke(Stroke::new(1.0_f32, palette.border)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Changed Files").strong().color(palette.text_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.file_filter)
                            .hint_text("Filter files...")
                            .desired_width(170.0),
                    );
                });
            });
            ui.separator();

            let Some(res) = &state.result else {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new("Select a target branch and click 'Analyze Branch'")
                            .color(palette.text_muted),
                    );
                });
                return;
            };

            let q = state.file_filter.to_lowercase();
            let filtered: Vec<_> = res
                .files
                .iter()
                .filter(|f| q.is_empty() || f.path.to_lowercase().contains(&q))
                .collect();

            ui.label(
                RichText::new(format!("Showing {} / {} files (sorted by lines changed)", filtered.len(), res.files.len()))
                    .small()
                    .color(palette.text_muted),
            );
            ui.add_space(4.0);

            egui::ScrollArea::vertical()
                .id_salt("branch_stats_files_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, 22.0, filtered.len(), |ui, range| {
                    for i in range {
                        let file = filtered[i];
                        let is_sel = state.selected_file.as_deref() == Some(file.path.as_str());
                        let col = status_color(file.status, palette);

                        let resp = ui
                            .horizontal(|ui| {
                                ui.label(
                                    RichText::new(file.status.badge())
                                        .monospace()
                                        .strong()
                                        .color(col),
                                );
                                let r = ui.selectable_label(
                                    is_sel,
                                    RichText::new(&file.path).color(col),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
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
                                    },
                                );
                                r
                            })
                            .inner;

                        if resp.clicked() {
                            state.selected_file = Some(file.path.clone());
                            actions.push(BranchStatsAction::SelectFileDiff {
                                target_branch: res.target_branch.clone(),
                                base_branch: res.base_branch.clone(),
                                file_path: file.path.clone(),
                            });
                        }
                    }
                });
        });

    // Right Panel: Diff Viewer
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(palette.bg_window))
        .show(ctx, |ui| {
            let mut ignore_a = None;
            let mut ignore_h = None;
            render_diff_viewer(
                ui,
                current_diff,
                diff_mode,
                theme_mode,
                palette,
                highlighter,
                diff_state,
                &mut ignore_a,
                &mut ignore_h,
            );
        });
}

fn kpi_pill(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    value_color: egui::Color32,
    palette: &JbPalette,
) {
    egui::Frame::new()
        .fill(palette.bg_panel_alt)
        .corner_radius(CornerRadius::same(4))
        .stroke(Stroke::new(1.0_f32, palette.border))
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{label}:")).small().color(palette.text_muted));
                ui.label(RichText::new(value).strong().monospace().color(value_color));
            });
        });
}

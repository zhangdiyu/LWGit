use crate::git::{DiffData, RepoSnapshot};
use crate::state::DiffMode;
use crate::theme::{JbPalette, ThemeMode};
use crate::ui::diff_view::{render_diff_viewer, DiffViewerState, SyntaxHighlighter};
use eframe::egui::{self, RichText, Stroke};

pub enum StashUiAction {
    SelectStash(String),
    Apply(String),
    Pop(String),
    Drop(String),
}

pub fn render_stash_view(
    ctx: &egui::Context,
    snapshot: &RepoSnapshot,
    selected_stash: &mut Option<String>,
    current_diff: Option<&DiffData>,
    diff_mode: &mut DiffMode,
    theme_mode: ThemeMode,
    palette: &JbPalette,
    highlighter: &SyntaxHighlighter,
    diff_state: &mut DiffViewerState,
    actions: &mut Vec<StashUiAction>,
) {
    egui::SidePanel::left("jb_stash_list")
        .resizable(true)
        .default_width(340.0)
        .min_width(240.0)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_panel)
                .inner_margin(egui::Margin::same(8))
                .stroke(Stroke::new(1.0, palette.border)),
        )
        .show(ctx, |ui| {
            ui.label(
                RichText::new(format!("Stashes / Shelves ({})", snapshot.stashes.len()))
                    .strong()
                    .color(palette.text_primary),
            );
            ui.separator();

            if snapshot.stashes.is_empty() {
                ui.label(
                    RichText::new("No stashes in this repository")
                        .color(palette.text_muted),
                );
                return;
            }

            egui::ScrollArea::vertical()
                .id_salt("stash_entries_scroll")
                .show(ui, |ui| {
                    for s in &snapshot.stashes {
                        let is_sel = selected_stash.as_deref() == Some(s.reference.as_str());
                        egui::Frame::new()
                            .fill(if is_sel {
                                palette.bg_selected
                            } else {
                                palette.bg_panel_alt
                            })
                            .inner_margin(egui::Margin::same(6))
                            .corner_radius(egui::CornerRadius::same(4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&s.reference)
                                            .monospace()
                                            .strong()
                                            .color(palette.badge_head_bg),
                                    );
                                    if !s.branch.is_empty() {
                                        ui.label(
                                            RichText::new(format!("({})", s.branch))
                                                .small()
                                                .color(palette.text_secondary),
                                        );
                                    }
                                });
                                let resp = ui.selectable_label(
                                    is_sel,
                                    RichText::new(&s.message).color(palette.text_primary),
                                );
                                if resp.clicked() {
                                    *selected_stash = Some(s.reference.clone());
                                    actions.push(StashUiAction::SelectStash(s.reference.clone()));
                                }
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&s.date).small().color(palette.text_muted),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .small_button(
                                                    RichText::new("Drop")
                                                        .color(palette.status_untracked),
                                                )
                                                .clicked()
                                            {
                                                actions.push(StashUiAction::Drop(
                                                    s.reference.clone(),
                                                ));
                                            }
                                            if ui.small_button("Pop").clicked() {
                                                actions
                                                    .push(StashUiAction::Pop(s.reference.clone()));
                                            }
                                            if ui.small_button("Apply").clicked() {
                                                actions.push(StashUiAction::Apply(
                                                    s.reference.clone(),
                                                ));
                                            }
                                        },
                                    );
                                });
                            });
                        ui.add_space(4.0);
                    }
                });
        });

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

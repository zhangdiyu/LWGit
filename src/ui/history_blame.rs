use crate::git::{BlameLine, CommitInfo, DiffData};
use crate::state::DiffMode;
use crate::theme::{JbPalette, ThemeMode};
use crate::ui::diff_view::{render_diff_viewer, DiffViewerState, SyntaxHighlighter};
use crate::ui::log_view::format_timestamp;
use eframe::egui::{self, Color32, FontId, RichText, Stroke};

pub enum HistoryBlameAction {
    SelectHistoryCommit { hash: String, file_path: String },
    JumpToCommitInLog(String),
}

pub fn render_file_history_view(
    ctx: &egui::Context,
    file_path: Option<&str>,
    commits: &[CommitInfo],
    selected_hash: &mut Option<String>,
    current_diff: Option<&DiffData>,
    diff_mode: &mut DiffMode,
    theme_mode: ThemeMode,
    palette: &JbPalette,
    highlighter: &SyntaxHighlighter,
    diff_state: &mut DiffViewerState,
    actions: &mut Vec<HistoryBlameAction>,
) {
    let Some(fp) = file_path else {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new("Right-click any file in Git Log and choose 'Show History for File'")
                        .color(palette.text_muted),
                );
            });
        });
        return;
    };

    egui::SidePanel::left("jb_file_history_list")
        .resizable(true)
        .default_width(420.0)
        .min_width(280.0)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_panel)
                .inner_margin(egui::Margin::same(8))
                .stroke(Stroke::new(1.0, palette.border)),
        )
        .show(ctx, |ui| {
            ui.label(
                RichText::new(format!("History: {fp} ({} commits)", commits.len()))
                    .strong()
                    .color(palette.text_primary),
            );
            ui.separator();

            egui::ScrollArea::vertical()
                .id_salt("file_history_scroll")
                .show(ui, |ui| {
                    for c in commits {
                        let is_sel = selected_hash.as_deref() == Some(c.hash.as_str());
                        let resp = ui.selectable_label(
                            is_sel,
                            format!(
                                "{}  {}  •  {} ({})",
                                c.short_hash,
                                c.subject,
                                c.author_name,
                                format_timestamp(c.timestamp)
                            ),
                        );
                        if resp.clicked() {
                            *selected_hash = Some(c.hash.clone());
                            actions.push(HistoryBlameAction::SelectHistoryCommit {
                                hash: c.hash.clone(),
                                file_path: fp.to_string(),
                            });
                        }
                        resp.context_menu(|ui| {
                            if ui.button("Jump to Commit in Git Log").clicked() {
                                actions.push(HistoryBlameAction::JumpToCommitInLog(c.hash.clone()));
                                ui.close_menu();
                            }
                        });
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

pub fn render_blame_view(
    ctx: &egui::Context,
    file_path: Option<&str>,
    blame_lines: &[BlameLine],
    theme_mode: ThemeMode,
    palette: &JbPalette,
    highlighter: &SyntaxHighlighter,
    actions: &mut Vec<HistoryBlameAction>,
) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(palette.bg_window))
        .show(ctx, |ui| {
            let Some(fp) = file_path else {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new("Right-click any file in Git Log and choose 'Annotate (Git Blame)'")
                            .color(palette.text_muted),
                    );
                });
                return;
            };

            egui::Frame::new()
                .fill(palette.bg_toolbar)
                .inner_margin(egui::Margin::symmetric(10, 5))
                .stroke(Stroke::new(1.0, palette.border))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Annotate (Blame): {fp}"))
                                .strong()
                                .color(palette.text_primary),
                        );
                        ui.label(
                            RichText::new(format!("  •  {} lines (click gutter to jump to commit)", blame_lines.len()))
                                .small()
                                .color(palette.text_muted),
                        );
                    });
                });

            let row_height = 19.0;
            let gutter_w = 275.0;

            egui::ScrollArea::both()
                .id_salt("blame_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, row_height, blame_lines.len(), |ui, row_range| {
                    let avail_w = ui.available_width().max(900.0);
                    for idx in row_range {
                        let line = &blame_lines[idx];
                        let (rect, resp) = ui.allocate_exact_size(
                            egui::vec2(avail_w, row_height),
                            egui::Sense::click(),
                        );

                        // Deterministic subtle color stripe per commit hash
                        let hash_seed: usize = line
                            .short_hash
                            .bytes()
                            .fold(0usize, |acc, b| acc.wrapping_add(b as usize));
                        let stripe_col = palette.lane_color(hash_seed);
                        let gutter_rect = egui::Rect::from_min_size(
                            rect.min,
                            egui::vec2(gutter_w, row_height),
                        );
                        let tint = Color32::from_rgba_unmultiplied(
                            stripe_col.r(),
                            stripe_col.g(),
                            stripe_col.b(),
                            28,
                        );
                        ui.painter().rect_filled(gutter_rect, 0.0, tint);
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(rect.min, egui::vec2(3.0, row_height)),
                            0.0,
                            stripe_col,
                        );

                        let author_short: String = line.author.chars().take(12).collect();
                        let date_str = format_timestamp(line.timestamp);
                        let date_short: String = date_str.chars().take(10).collect();
                        let meta = format!(
                            "{} {:<12} {} {:>4}",
                            line.short_hash, author_short, date_short, line.lineno
                        );
                        ui.painter().text(
                            rect.min + egui::vec2(8.0, 2.0),
                            egui::Align2::LEFT_TOP,
                            meta,
                            FontId::monospace(11.5),
                            palette.text_secondary,
                        );

                        let job = highlighter.highlight_line(
                            fp,
                            &line.content,
                            theme_mode,
                            palette.text_primary,
                        );
                        let galley = ui.painter().layout_job(job);
                        ui.painter().galley(
                            rect.min + egui::vec2(gutter_w + 8.0, 2.0),
                            galley,
                            palette.text_primary,
                        );

                        if resp.clicked() {
                            actions.push(HistoryBlameAction::JumpToCommitInLog(line.hash.clone()));
                        }
                    }
                });
        });
}

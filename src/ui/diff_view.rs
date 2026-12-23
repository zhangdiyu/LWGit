use crate::git::{DiffData, DiffLineKind};
use crate::state::DiffMode;
use crate::theme::{JbPalette, ThemeMode};
use eframe::egui::{self, Color32, FontId, RichText, Stroke};
use std::path::Path;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::parsing::SyntaxSet;

pub struct SyntaxHighlighter {
    ps: SyntaxSet,
    ts: ThemeSet,
}

impl Default for SyntaxHighlighter {
    fn default() -> Self {
        Self {
            ps: SyntaxSet::load_defaults_newlines(),
            ts: ThemeSet::load_defaults(),
        }
    }
}

impl SyntaxHighlighter {
    fn theme_for(&self, mode: ThemeMode) -> &Theme {
        match mode {
            ThemeMode::Dark => self
                .ts
                .themes
                .get("base16-ocean.dark")
                .unwrap_or_else(|| self.ts.themes.values().next().unwrap()),
            ThemeMode::Light => self
                .ts
                .themes
                .get("InspiredGitHub")
                .unwrap_or_else(|| self.ts.themes.values().next().unwrap()),
        }
    }

    pub fn highlight_line(
        &self,
        file_path: &str,
        line: &str,
        mode: ThemeMode,
        fallback_color: Color32,
    ) -> egui::text::LayoutJob {
        let mut job = egui::text::LayoutJob::default();
        let font = FontId::monospace(12.5);

        let ext = Path::new(file_path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("");

        if let Some(syntax) = self.ps.find_syntax_by_extension(ext) {
            let mut h = HighlightLines::new(syntax, self.theme_for(mode));
            if let Ok(ranges) = h.highlight_line(line, &self.ps) {
                for (style, text) in ranges {
                    let fg = Color32::from_rgb(
                        style.foreground.r,
                        style.foreground.g,
                        style.foreground.b,
                    );
                    job.append(
                        text,
                        0.0,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: fg,
                            ..Default::default()
                        },
                    );
                }
                return job;
            }
        }

        job.append(
            line,
            0.0,
            egui::TextFormat {
                font_id: font,
                color: fallback_color,
                ..Default::default()
            },
        );
        job
    }
}

pub struct DiffViewerState {
    pub current_hunk: usize,
    pub scroll_to_row: Option<usize>,
    pub sbs_split_ratio: f32,
}

impl Default for DiffViewerState {
    fn default() -> Self {
        Self {
            current_hunk: 0,
            scroll_to_row: None,
            sbs_split_ratio: 0.5,
        }
    }
}

pub fn render_diff_viewer(
    ui: &mut egui::Ui,
    diff: Option<&DiffData>,
    mode: &mut DiffMode,
    theme_mode: ThemeMode,
    palette: &JbPalette,
    highlighter: &SyntaxHighlighter,
    state: &mut DiffViewerState,
    on_annotate: &mut Option<String>,
    on_history: &mut Option<String>,
) {
    // Header bar (JetBrains Diff toolbar — right controls first so long filenames truncate cleanly)
    egui::Frame::new()
        .fill(palette.bg_toolbar)
        .inner_margin(egui::Margin::symmetric(8, 5))
        .stroke(Stroke::new(1.0, palette.border))
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;

                let mode_pill = |ui: &mut egui::Ui, active: bool, text: &str| {
                    let (fill, fg) = if active {
                        (palette.accent, Color32::WHITE)
                    } else {
                        (Color32::TRANSPARENT, palette.text_secondary)
                    };
                    ui.add(
                        egui::Button::new(RichText::new(text).small().color(fg))
                            .fill(fill)
                            .corner_radius(egui::CornerRadius::same(5)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                };

                if mode_pill(ui, *mode == DiffMode::Unified, "Unified").clicked() {
                    *mode = DiffMode::Unified;
                }
                if mode_pill(ui, *mode == DiffMode::SideBySide, "Side-by-Side").clicked() {
                    *mode = DiffMode::SideBySide;
                }

                ui.separator();

                if let Some(d) = diff {
                    let hunk_count = match *mode {
                        DiffMode::SideBySide => d.sbs_hunk_indices.len(),
                        DiffMode::Unified => d.hunk_indices.len(),
                    };

                    if ui
                        .small_button("▼ Next")
                        .on_hover_text("Next change hunk (F7)")
                        .clicked()
                        && hunk_count > 0
                    {
                        state.current_hunk = (state.current_hunk + 1) % hunk_count;
                        state.scroll_to_row = match *mode {
                            DiffMode::SideBySide => {
                                d.sbs_hunk_indices.get(state.current_hunk).copied()
                            }
                            DiffMode::Unified => d.hunk_indices.get(state.current_hunk).copied(),
                        };
                    }
                    if ui
                        .small_button("▲ Prev")
                        .on_hover_text("Previous change hunk (Shift+F7)")
                        .clicked()
                        && hunk_count > 0
                    {
                        state.current_hunk = if state.current_hunk == 0 {
                            hunk_count - 1
                        } else {
                            state.current_hunk - 1
                        };
                        state.scroll_to_row = match *mode {
                            DiffMode::SideBySide => {
                                d.sbs_hunk_indices.get(state.current_hunk).copied()
                            }
                            DiffMode::Unified => d.hunk_indices.get(state.current_hunk).copied(),
                        };
                    }

                    if !d.file_path.starts_with("stash@{") {
                        ui.separator();
                        if ui.small_button("Blame").clicked() {
                            *on_annotate = Some(d.file_path.clone());
                        }
                        if ui.small_button("History").clicked() {
                            *on_history = Some(d.file_path.clone());
                        }
                    }
                }

                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if let Some(d) = diff {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&d.file_path)
                                    .strong()
                                    .color(palette.text_primary),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&d.file_path);
                    } else {
                        ui.label(RichText::new("Diff Viewer").color(palette.text_muted));
                    }
                });
            });
        });

    let Some(diff) = diff else {
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new("Select a file to inspect its diff")
                    .color(palette.text_muted),
            );
        });
        return;
    };

    if diff.is_binary {
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new("Binary file changed (no text diff)").color(palette.text_secondary));
        });
        return;
    }

    if diff.lines.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new("No textual changes in this file").color(palette.text_muted));
        });
        return;
    }

    let row_height = 19.0;
    let scroll_target = state.scroll_to_row.take();

    match *mode {
        DiffMode::Unified => {
            let total_rows = diff.lines.len();
            let mut scroll = egui::ScrollArea::both()
                .id_salt("diff_unified_scroll")
                .auto_shrink([false, false]);
            if let Some(target_idx) = scroll_target {
                scroll = scroll.vertical_scroll_offset(target_idx as f32 * row_height);
            }
            scroll.show_rows(ui, row_height, total_rows, |ui, row_range| {
                for idx in row_range {
                    let line = &diff.lines[idx];
                    let (bg, gutter_bg, marker) = match line.kind {
                        DiffLineKind::Added => (palette.diff_add_bg, palette.diff_add_gutter, "+"),
                        DiffLineKind::Deleted => (palette.diff_del_bg, palette.diff_del_gutter, "-"),
                        DiffLineKind::HunkHeader => (palette.diff_hunk_bg, palette.diff_hunk_bg, "@"),
                        DiffLineKind::Context => (Color32::TRANSPARENT, Color32::TRANSPARENT, " "),
                    };

                    let avail_w = ui.available_width().max(800.0);
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(avail_w, row_height),
                        egui::Sense::hover(),
                    );
                    if bg != Color32::TRANSPARENT {
                        ui.painter().rect_filled(rect, 0.0, bg);
                    }
                    let gutter_rect = egui::Rect::from_min_size(rect.min, egui::vec2(96.0, row_height));
                    if gutter_bg != Color32::TRANSPARENT {
                        ui.painter().rect_filled(gutter_rect, 0.0, gutter_bg);
                    }

                    let old_s = line
                        .old_lineno
                        .map(|n| format!("{n:>4}"))
                        .unwrap_or_else(|| "    ".into());
                    let new_s = line
                        .new_lineno
                        .map(|n| format!("{n:>4}"))
                        .unwrap_or_else(|| "    ".into());
                    let gutter_text = format!("{old_s} {new_s} {marker}");
                    ui.painter().text(
                        rect.min + egui::vec2(4.0, 2.0),
                        egui::Align2::LEFT_TOP,
                        gutter_text,
                        FontId::monospace(12.0),
                        palette.text_muted,
                    );

                    if line.kind == DiffLineKind::HunkHeader {
                        ui.painter().text(
                            rect.min + egui::vec2(102.0, 2.0),
                            egui::Align2::LEFT_TOP,
                            &line.text,
                            FontId::monospace(12.0),
                            palette.status_modified,
                        );
                    } else {
                        let job = highlighter.highlight_line(
                            &diff.file_path,
                            &line.text,
                            theme_mode,
                            palette.text_primary,
                        );
                        let galley = ui.painter().layout_job(job);
                        ui.painter()
                            .galley(rect.min + egui::vec2(102.0, 2.0), galley, palette.text_primary);
                    }
                }
            });
        }
        DiffMode::SideBySide => {
            let total_rows = diff.side_by_side.len();
            let viewport_rect = ui.available_rect_before_wrap();
            let total_w = viewport_rect.width().max(600.0);
            let split_ratio = state.sbs_split_ratio.clamp(0.15, 0.85);
            let left_w = ((total_w - 2.0) * split_ratio).max(120.0);
            let right_w = (total_w - 2.0 - left_w).max(120.0);

            let mut scroll = egui::ScrollArea::both()
                .id_salt("diff_sbs_scroll")
                .auto_shrink([false, false]);
            if let Some(target_idx) = scroll_target {
                scroll = scroll.vertical_scroll_offset(target_idx as f32 * row_height);
            }
            let scroll_out = scroll.show_rows(ui, row_height, total_rows, |ui, row_range| {
                let gutter_w = 46.0;

                for idx in row_range {
                    let row = &diff.side_by_side[idx];
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(total_w, row_height),
                        egui::Sense::hover(),
                    );

                    if row.is_hunk_header {
                        ui.painter().rect_filled(rect, 0.0, palette.diff_hunk_bg);
                        ui.painter().text(
                            rect.min + egui::vec2(8.0, 2.0),
                            egui::Align2::LEFT_TOP,
                            &row.left_text,
                            FontId::monospace(12.0),
                            palette.status_modified,
                        );
                        continue;
                    }

                    let left_rect =
                        egui::Rect::from_min_size(rect.min, egui::vec2(left_w, row_height));
                    let right_rect = egui::Rect::from_min_size(
                        egui::pos2(rect.min.x + left_w + 2.0, rect.min.y),
                        egui::vec2(right_w, row_height),
                    );

                    // Left pane (old)
                    let left_bg = match row.left_kind {
                        Some(DiffLineKind::Deleted) => palette.diff_del_bg,
                        None => palette.diff_empty_bg,
                        _ => Color32::TRANSPARENT,
                    };
                    if left_bg != Color32::TRANSPARENT {
                        ui.painter().rect_filled(left_rect, 0.0, left_bg);
                    }
                    if let Some(ln) = row.left_lineno {
                        ui.painter().text(
                            left_rect.min + egui::vec2(4.0, 2.0),
                            egui::Align2::LEFT_TOP,
                            format!("{ln:>4}"),
                            FontId::monospace(11.5),
                            palette.text_muted,
                        );
                    }
                    if !row.left_text.is_empty() {
                        let left_clip = egui::Rect::from_min_max(
                            egui::pos2(left_rect.min.x + gutter_w, left_rect.min.y),
                            left_rect.max,
                        );
                        let job = highlighter.highlight_line(
                            &diff.file_path,
                            &row.left_text,
                            theme_mode,
                            palette.text_primary,
                        );
                        let galley = ui.painter().layout_job(job);
                        ui.painter().with_clip_rect(left_clip).galley(
                            left_clip.min + egui::vec2(4.0, 2.0),
                            galley,
                            palette.text_primary,
                        );
                    }

                    // Center divider
                    ui.painter().line_segment(
                        [
                            egui::pos2(rect.min.x + left_w + 1.0, rect.min.y),
                            egui::pos2(rect.min.x + left_w + 1.0, rect.max.y),
                        ],
                        Stroke::new(1.0, palette.border),
                    );

                    // Right pane (new)
                    let right_bg = match row.right_kind {
                        Some(DiffLineKind::Added) => palette.diff_add_bg,
                        None => palette.diff_empty_bg,
                        _ => Color32::TRANSPARENT,
                    };
                    if right_bg != Color32::TRANSPARENT {
                        ui.painter().rect_filled(right_rect, 0.0, right_bg);
                    }
                    if let Some(ln) = row.right_lineno {
                        ui.painter().text(
                            right_rect.min + egui::vec2(4.0, 2.0),
                            egui::Align2::LEFT_TOP,
                            format!("{ln:>4}"),
                            FontId::monospace(11.5),
                            palette.text_muted,
                        );
                    }
                    if !row.right_text.is_empty() {
                        let right_clip = egui::Rect::from_min_max(
                            egui::pos2(right_rect.min.x + gutter_w, right_rect.min.y),
                            right_rect.max,
                        );
                        let job = highlighter.highlight_line(
                            &diff.file_path,
                            &row.right_text,
                            theme_mode,
                            palette.text_primary,
                        );
                        let galley = ui.painter().layout_job(job);
                        ui.painter().with_clip_rect(right_clip).galley(
                            right_clip.min + egui::vec2(4.0, 2.0),
                            galley,
                            palette.text_primary,
                        );
                    }
                }
            });

            // Interactive draggable center splitter between Old and New diff columns
            let divider_x = scroll_out.inner_rect.min.x + left_w + 1.0 - scroll_out.state.offset.x;
            if divider_x >= scroll_out.inner_rect.min.x
                && divider_x <= scroll_out.inner_rect.max.x
            {
                let splitter_rect = egui::Rect::from_min_max(
                    egui::pos2(divider_x - 4.0, scroll_out.inner_rect.min.y),
                    egui::pos2(divider_x + 4.0, scroll_out.inner_rect.max.y),
                );
                let resp = ui.interact(
                    splitter_rect,
                    ui.id().with("diff_sbs_splitter"),
                    egui::Sense::click_and_drag(),
                );
                if resp.hovered() || resp.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    ui.painter().line_segment(
                        [
                            egui::pos2(divider_x, scroll_out.inner_rect.min.y),
                            egui::pos2(divider_x, scroll_out.inner_rect.max.y),
                        ],
                        Stroke::new(2.0, palette.badge_head_bg),
                    );
                }
                if resp.dragged() {
                    let delta = resp.drag_delta().x;
                    state.sbs_split_ratio =
                        ((state.sbs_split_ratio * total_w + delta) / total_w).clamp(0.15, 0.85);
                }
                if resp.double_clicked() {
                    state.sbs_split_ratio = 0.5;
                }
            }
        }
    }
}

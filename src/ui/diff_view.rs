use crate::git::{DiffData, DiffLineKind};
use crate::state::DiffMode;
use crate::theme::{JbPalette, ThemeMode};
use eframe::egui::{self, Color32, FontId, RichText, Stroke};
use std::ops::Range;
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
        self.highlight_line_annotated(file_path, line, mode, fallback_color, &[])
    }

    pub fn highlight_line_annotated(
        &self,
        file_path: &str,
        line: &str,
        mode: ThemeMode,
        fallback_color: Color32,
        bg_spans: &[(Range<usize>, Color32)],
    ) -> egui::text::LayoutJob {
        let mut job = egui::text::LayoutJob::default();
        let font = FontId::monospace(12.5);

        let ext = Path::new(file_path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("");

        // Collect syntax-colored segments as (byte_start, byte_end, fg_color)
        let mut tokens: Vec<(usize, usize, Color32)> = Vec::new();
        if let Some(syntax) = self.ps.find_syntax_by_extension(ext) {
            let mut h = HighlightLines::new(syntax, self.theme_for(mode));
            if let Ok(ranges) = h.highlight_line(line, &self.ps) {
                let mut offset = 0usize;
                for (style, text) in ranges {
                    let end = offset + text.len();
                    let fg = Color32::from_rgb(
                        style.foreground.r,
                        style.foreground.g,
                        style.foreground.b,
                    );
                    tokens.push((offset, end, fg));
                    offset = end;
                }
            }
        }
        if tokens.is_empty() && !line.is_empty() {
            tokens.push((0, line.len(), fallback_color));
        }

        if bg_spans.is_empty() {
            for (start, end, fg) in tokens {
                if let Some(slice) = line.get(start..end) {
                    job.append(
                        slice,
                        0.0,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: fg,
                            ..Default::default()
                        },
                    );
                }
            }
            return job;
        }

        // Split tokens at every background span boundary so word-diff & search highlights align cleanly
        for (tok_start, tok_end, fg) in tokens {
            let mut cuts = vec![tok_start, tok_end];
            for (r, _) in bg_spans {
                if r.start > tok_start && r.start < tok_end && line.is_char_boundary(r.start) {
                    cuts.push(r.start);
                }
                if r.end > tok_start && r.end < tok_end && line.is_char_boundary(r.end) {
                    cuts.push(r.end);
                }
            }
            cuts.sort_unstable();
            cuts.dedup();

            for w in cuts.windows(2) {
                let (s, e) = (w[0], w[1]);
                if s >= e {
                    continue;
                }
                let mut bg = Color32::TRANSPARENT;
                for (r, col) in bg_spans {
                    if s >= r.start && e <= r.end {
                        bg = *col;
                    }
                }
                if let Some(slice) = line.get(s..e) {
                    job.append(
                        slice,
                        0.0,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: fg,
                            background: bg,
                            ..Default::default()
                        },
                    );
                }
            }
        }

        job
    }
}

/// Computes character-boundary changed ranges between a deleted line and its paired added line.
fn compute_inline_diff_ranges(left: &str, right: &str) -> (Option<Range<usize>>, Option<Range<usize>>) {
    if left.is_empty() || right.is_empty() || left == right {
        return (None, None);
    }
    let l_chars: Vec<(usize, char)> = left.char_indices().collect();
    let r_chars: Vec<(usize, char)> = right.char_indices().collect();

    let mut prefix = 0usize;
    while prefix < l_chars.len()
        && prefix < r_chars.len()
        && l_chars[prefix].1 == r_chars[prefix].1
    {
        prefix += 1;
    }

    let mut suffix = 0usize;
    while prefix + suffix < l_chars.len()
        && prefix + suffix < r_chars.len()
        && l_chars[l_chars.len() - 1 - suffix].1 == r_chars[r_chars.len() - 1 - suffix].1
    {
        suffix += 1;
    }

    // If the entire line changed with zero shared context, skip word-level highlight to avoid noise.
    if prefix == 0 && suffix == 0 {
        return (None, None);
    }

    let l_start = if prefix < l_chars.len() {
        l_chars[prefix].0
    } else {
        left.len()
    };
    let l_end = if suffix == 0 {
        left.len()
    } else {
        l_chars[l_chars.len() - suffix].0
    };

    let r_start = if prefix < r_chars.len() {
        r_chars[prefix].0
    } else {
        right.len()
    };
    let r_end = if suffix == 0 {
        right.len()
    } else {
        r_chars[r_chars.len() - suffix].0
    };

    let l_range = (l_start < l_end).then_some(l_start..l_end);
    let r_range = (r_start < r_end).then_some(r_start..r_end);
    (l_range, r_range)
}

fn find_search_spans(text: &str, query_lower: &str, color: Color32, out: &mut Vec<(Range<usize>, Color32)>) {
    if query_lower.is_empty() || text.is_empty() {
        return;
    }
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        // Fallback when case folding changes byte length
        if lower.contains(query_lower) {
            out.push((0..text.len(), color));
        }
        return;
    }
    let mut start = 0;
    while let Some(pos) = lower[start..].find(query_lower) {
        let abs_start = start + pos;
        let abs_end = abs_start + query_lower.len();
        if text.is_char_boundary(abs_start) && text.is_char_boundary(abs_end) {
            out.push((abs_start..abs_end, color));
        }
        start = abs_end.max(abs_start + 1);
        if start >= lower.len() {
            break;
        }
    }
}

fn format_full_diff_text(diff: &DiffData) -> String {
    let mut out = String::new();
    for l in &diff.lines {
        match l.kind {
            DiffLineKind::Added => {
                out.push('+');
                out.push_str(&l.text);
            }
            DiffLineKind::Deleted => {
                out.push('-');
                out.push_str(&l.text);
            }
            DiffLineKind::Context => {
                out.push(' ');
                out.push_str(&l.text);
            }
            DiffLineKind::HunkHeader => {
                out.push_str(&l.text);
            }
        }
        out.push('\n');
    }
    out
}

pub struct DiffViewerState {
    pub current_hunk: usize,
    pub scroll_to_row: Option<usize>,
    pub sbs_split_ratio: f32,
    pub search_open: bool,
    pub search_query: String,
    pub search_match_idx: usize,
    pub focus_search: bool,
}

impl Default for DiffViewerState {
    fn default() -> Self {
        Self {
            current_hunk: 0,
            scroll_to_row: None,
            sbs_split_ratio: 0.5,
            search_open: false,
            search_query: String::new(),
            search_match_idx: 0,
            focus_search: false,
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
    // Ctrl+F toggles/focuses diff search bar
    if diff.is_some()
        && ui.input(|i| (i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(egui::Key::F))
    {
        state.search_open = true;
        state.focus_search = true;
    }

    // Header bar (JetBrains Diff toolbar — fixed single-row height so it never consumes diff area)
    egui::Frame::new()
        .fill(palette.bg_toolbar)
        .inner_margin(egui::Margin::symmetric(8, 5))
        .stroke(Stroke::new(1.0, palette.border))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 24.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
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
                    if ui
                        .small_button("🔍")
                        .on_hover_text("Find in diff (Ctrl+F)")
                        .clicked()
                    {
                        state.search_open = !state.search_open;
                        if state.search_open {
                            state.focus_search = true;
                        }
                    }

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

    // Inline Ctrl+F Search Bar
    let query_lower = if state.search_open {
        state.search_query.trim().to_lowercase()
    } else {
        String::new()
    };

    if state.search_open {
        let matched_rows: Vec<usize> = if query_lower.is_empty() {
            Vec::new()
        } else {
            match *mode {
                DiffMode::Unified => diff
                    .lines
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| l.text.to_lowercase().contains(&query_lower))
                    .map(|(i, _)| i)
                    .collect(),
                DiffMode::SideBySide => diff
                    .side_by_side
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| {
                        r.left_text.to_lowercase().contains(&query_lower)
                            || r.right_text.to_lowercase().contains(&query_lower)
                    })
                    .map(|(i, _)| i)
                    .collect(),
            }
        };

        egui::Frame::new()
            .fill(palette.bg_panel_alt)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .stroke(Stroke::new(1.0, palette.border))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("🔍").small().color(palette.text_muted));
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut state.search_query)
                            .hint_text("Find in diff...")
                            .desired_width(200.0),
                    );
                    if state.focus_search {
                        resp.request_focus();
                        state.focus_search = false;
                    }
                    if resp.changed() {
                        state.search_match_idx = 0;
                        if let Some(&first_row) = matched_rows.first() {
                            state.scroll_to_row = Some(first_row);
                        }
                    }

                    let enter_next = resp.has_focus()
                        && ui.input(|i| !i.modifiers.shift && i.key_pressed(egui::Key::Enter));
                    let enter_prev = resp.has_focus()
                        && ui.input(|i| i.modifiers.shift && i.key_pressed(egui::Key::Enter));
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        state.search_open = false;
                    }

                    if !matched_rows.is_empty() {
                        if state.search_match_idx >= matched_rows.len() {
                            state.search_match_idx = 0;
                        }
                        ui.label(
                            RichText::new(format!(
                                "{} / {}",
                                state.search_match_idx + 1,
                                matched_rows.len()
                            ))
                            .small()
                            .monospace()
                            .color(palette.text_secondary),
                        );
                        if ui.small_button("▲").clicked() || enter_prev {
                            state.search_match_idx = if state.search_match_idx == 0 {
                                matched_rows.len() - 1
                            } else {
                                state.search_match_idx - 1
                            };
                            state.scroll_to_row = Some(matched_rows[state.search_match_idx]);
                        }
                        if ui.small_button("▼").clicked() || enter_next {
                            state.search_match_idx =
                                (state.search_match_idx + 1) % matched_rows.len();
                            state.scroll_to_row = Some(matched_rows[state.search_match_idx]);
                        }
                    } else if !query_lower.is_empty() {
                        ui.label(
                            RichText::new("No matches")
                                .small()
                                .color(palette.status_untracked),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("✕").clicked() {
                            state.search_open = false;
                        }
                    });
                });
            });
    }

    if diff.is_binary {
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new("Binary file changed (no text diff)").color(palette.text_secondary),
            );
        });
        return;
    }

    if diff.lines.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new("No textual changes in this file").color(palette.text_muted));
        });
        return;
    }

    let search_hl = Color32::from_rgba_unmultiplied(235, 190, 40, 120);
    let word_add_hl = match theme_mode {
        ThemeMode::Dark => Color32::from_rgba_unmultiplied(68, 155, 88, 115),
        ThemeMode::Light => Color32::from_rgba_unmultiplied(120, 215, 140, 130),
    };
    let word_del_hl = match theme_mode {
        ThemeMode::Dark => Color32::from_rgba_unmultiplied(185, 72, 82, 120),
        ThemeMode::Light => Color32::from_rgba_unmultiplied(245, 145, 155, 140),
    };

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
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(avail_w, row_height),
                        egui::Sense::click(),
                    );
                    if bg != Color32::TRANSPARENT {
                        ui.painter().rect_filled(rect, 0.0, bg);
                    }
                    let gutter_rect =
                        egui::Rect::from_min_size(rect.min, egui::vec2(96.0, row_height));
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
                        let mut spans = Vec::new();
                        find_search_spans(&line.text, &query_lower, search_hl, &mut spans);
                        let job = highlighter.highlight_line_annotated(
                            &diff.file_path,
                            &line.text,
                            theme_mode,
                            palette.text_primary,
                            &spans,
                        );
                        let galley = ui.painter().layout_job(job);
                        ui.painter().galley(
                            rect.min + egui::vec2(102.0, 2.0),
                            galley,
                            palette.text_primary,
                        );
                    }

                    resp.context_menu(|ui| {
                        if ui.button("Copy Line").clicked() {
                            ui.ctx().copy_text(line.text.clone());
                            ui.close_menu();
                        }
                        if ui.button("Copy File Path").clicked() {
                            ui.ctx().copy_text(diff.file_path.clone());
                            ui.close_menu();
                        }
                        if ui.button("Copy Full Diff").clicked() {
                            ui.ctx().copy_text(format_full_diff_text(diff));
                            ui.close_menu();
                        }
                    });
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
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(total_w, row_height),
                        egui::Sense::click(),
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

                    let (left_word_range, right_word_range) =
                        if row.left_kind == Some(DiffLineKind::Deleted)
                            && row.right_kind == Some(DiffLineKind::Added)
                        {
                            compute_inline_diff_ranges(&row.left_text, &row.right_text)
                        } else {
                            (None, None)
                        };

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
                        let mut spans = Vec::new();
                        if let Some(r) = left_word_range {
                            spans.push((r, word_del_hl));
                        }
                        find_search_spans(&row.left_text, &query_lower, search_hl, &mut spans);
                        let job = highlighter.highlight_line_annotated(
                            &diff.file_path,
                            &row.left_text,
                            theme_mode,
                            palette.text_primary,
                            &spans,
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
                        let mut spans = Vec::new();
                        if let Some(r) = right_word_range {
                            spans.push((r, word_add_hl));
                        }
                        find_search_spans(&row.right_text, &query_lower, search_hl, &mut spans);
                        let job = highlighter.highlight_line_annotated(
                            &diff.file_path,
                            &row.right_text,
                            theme_mode,
                            palette.text_primary,
                            &spans,
                        );
                        let galley = ui.painter().layout_job(job);
                        ui.painter().with_clip_rect(right_clip).galley(
                            right_clip.min + egui::vec2(4.0, 2.0),
                            galley,
                            palette.text_primary,
                        );
                    }

                    resp.context_menu(|ui| {
                        if !row.right_text.is_empty() && ui.button("Copy New Line").clicked() {
                            ui.ctx().copy_text(row.right_text.clone());
                            ui.close_menu();
                        }
                        if !row.left_text.is_empty() && ui.button("Copy Old Line").clicked() {
                            ui.ctx().copy_text(row.left_text.clone());
                            ui.close_menu();
                        }
                        if ui.button("Copy File Path").clicked() {
                            ui.ctx().copy_text(diff.file_path.clone());
                            ui.close_menu();
                        }
                        if ui.button("Copy Full Diff").clicked() {
                            ui.ctx().copy_text(format_full_diff_text(diff));
                            ui.close_menu();
                        }
                    });
                }
            });

            // Interactive draggable center splitter between Old and New diff columns
            let divider_x = scroll_out.inner_rect.min.x + left_w + 1.0 - scroll_out.state.offset.x;
            if divider_x >= scroll_out.inner_rect.min.x && divider_x <= scroll_out.inner_rect.max.x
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
                        Stroke::new(2.0, palette.accent),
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

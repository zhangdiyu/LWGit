use eframe::egui::{self, Color32, CornerRadius, Stroke, Style, Visuals};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    Dark,
    Light,
}

/// JetBrains New UI (Islands Dark / Light) inspired color palette.
#[derive(Debug, Clone)]
pub struct JbPalette {
    pub bg_window: Color32,
    pub bg_header: Color32,
    pub bg_panel: Color32,
    pub bg_panel_alt: Color32,
    pub bg_toolbar: Color32,
    pub bg_selected: Color32,
    pub bg_hover: Color32,
    pub border: Color32,
    pub accent: Color32,

    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,

    // Git file status colors (JetBrains exact conventions)
    pub status_added: Color32,
    pub status_modified: Color32,
    pub status_deleted: Color32,
    pub status_renamed: Color32,
    pub status_untracked: Color32,

    // Diff line backgrounds & gutter
    pub diff_add_bg: Color32,
    pub diff_add_gutter: Color32,
    pub diff_del_bg: Color32,
    pub diff_del_gutter: Color32,
    pub diff_hunk_bg: Color32,
    pub diff_empty_bg: Color32,

    // Ref badges (HEAD, local, remote, tag)
    pub badge_head_bg: Color32,
    pub badge_head_fg: Color32,
    pub badge_local_bg: Color32,
    pub badge_local_fg: Color32,
    pub badge_remote_bg: Color32,
    pub badge_remote_fg: Color32,
    pub badge_tag_bg: Color32,
    pub badge_tag_fg: Color32,

    // Commit graph lane colors (JetBrains Git Log palette)
    pub lane_colors: [Color32; 8],
}

impl JbPalette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    pub fn dark() -> Self {
        Self {
            bg_window: Color32::from_rgb(30, 31, 34),      // #1E1F22
            bg_header: Color32::from_rgb(24, 25, 28),      // #18191C
            bg_panel: Color32::from_rgb(43, 45, 48),       // #2B2D30
            bg_panel_alt: Color32::from_rgb(35, 37, 40),   // #232528
            bg_toolbar: Color32::from_rgb(43, 45, 48),     // #2B2D30
            bg_selected: Color32::from_rgb(46, 67, 110),   // #2E436E
            bg_hover: Color32::from_rgb(54, 57, 63),       // #36393F
            border: Color32::from_rgb(57, 59, 64),         // #393B40
            accent: Color32::from_rgb(53, 116, 240),       // #3574F0 (JetBrains Blue)

            text_primary: Color32::from_rgb(223, 225, 229),   // #DFE1E5
            text_secondary: Color32::from_rgb(154, 160, 170), // #9AA0AA
            text_muted: Color32::from_rgb(111, 115, 122),     // #6F737A

            status_added: Color32::from_rgb(106, 171, 115),    // #6AAB73
            status_modified: Color32::from_rgb(214, 163, 76),  // #D6A34C (warm amber badge)
            status_deleted: Color32::from_rgb(138, 141, 147),  // #8A8D93
            status_renamed: Color32::from_rgb(179, 136, 235),  // #B388EB
            status_untracked: Color32::from_rgb(224, 108, 117), // #E06C75

            diff_add_bg: Color32::from_rgb(33, 56, 40),
            diff_add_gutter: Color32::from_rgb(41, 77, 51),
            diff_del_bg: Color32::from_rgb(61, 36, 39),
            diff_del_gutter: Color32::from_rgb(92, 47, 52),
            diff_hunk_bg: Color32::from_rgb(37, 44, 56),
            diff_empty_bg: Color32::from_rgb(33, 35, 38),

            badge_head_bg: Color32::from_rgb(53, 116, 240),    // #3574F0
            badge_head_fg: Color32::WHITE,
            badge_local_bg: Color32::from_rgb(51, 82, 130),    // #335282
            badge_local_fg: Color32::from_rgb(224, 235, 255),
            badge_remote_bg: Color32::from_rgb(86, 67, 133),   // #564385
            badge_remote_fg: Color32::from_rgb(235, 228, 252),
            badge_tag_bg: Color32::from_rgb(112, 82, 38),      // #705226
            badge_tag_fg: Color32::from_rgb(252, 231, 186),

            lane_colors: [
                Color32::from_rgb(84, 157, 245),  // Blue
                Color32::from_rgb(106, 189, 114), // Green
                Color32::from_rgb(224, 168, 72),  // Amber
                Color32::from_rgb(183, 128, 242), // Purple
                Color32::from_rgb(229, 108, 119), // Coral
                Color32::from_rgb(77, 196, 196),  // Teal
                Color32::from_rgb(232, 138, 84),  // Orange
                Color32::from_rgb(152, 195, 121), // Lime
            ],
        }
    }

    pub fn light() -> Self {
        Self {
            bg_window: Color32::from_rgb(247, 248, 250),
            bg_header: Color32::from_rgb(235, 238, 243),
            bg_panel: Color32::from_rgb(255, 255, 255),
            bg_panel_alt: Color32::from_rgb(242, 244, 247),
            bg_toolbar: Color32::from_rgb(247, 248, 250),
            bg_selected: Color32::from_rgb(212, 226, 255),
            bg_hover: Color32::from_rgb(235, 239, 245),
            border: Color32::from_rgb(216, 220, 226),
            accent: Color32::from_rgb(53, 116, 240),

            text_primary: Color32::from_rgb(29, 31, 35),
            text_secondary: Color32::from_rgb(90, 96, 106),
            text_muted: Color32::from_rgb(138, 144, 155),

            status_added: Color32::from_rgb(31, 130, 56),
            status_modified: Color32::from_rgb(23, 98, 204),
            status_deleted: Color32::from_rgb(115, 120, 128),
            status_renamed: Color32::from_rgb(123, 62, 199),
            status_untracked: Color32::from_rgb(184, 58, 43),

            diff_add_bg: Color32::from_rgb(228, 247, 232),
            diff_add_gutter: Color32::from_rgb(191, 235, 200),
            diff_del_bg: Color32::from_rgb(252, 232, 234),
            diff_del_gutter: Color32::from_rgb(244, 199, 204),
            diff_hunk_bg: Color32::from_rgb(235, 242, 252),
            diff_empty_bg: Color32::from_rgb(245, 246, 248),

            badge_head_bg: Color32::from_rgb(235, 179, 42),
            badge_head_fg: Color32::from_rgb(24, 24, 24),
            badge_local_bg: Color32::from_rgb(46, 138, 72),
            badge_local_fg: Color32::WHITE,
            badge_remote_bg: Color32::from_rgb(115, 86, 184),
            badge_remote_fg: Color32::WHITE,
            badge_tag_bg: Color32::from_rgb(220, 224, 230),
            badge_tag_fg: Color32::from_rgb(40, 44, 52),

            lane_colors: [
                Color32::from_rgb(38, 114, 219),
                Color32::from_rgb(44, 153, 69),
                Color32::from_rgb(207, 133, 22),
                Color32::from_rgb(138, 72, 214),
                Color32::from_rgb(209, 64, 79),
                Color32::from_rgb(24, 148, 156),
                Color32::from_rgb(209, 102, 42),
                Color32::from_rgb(90, 148, 48),
            ],
        }
    }

    pub fn lane_color(&self, idx: usize) -> Color32 {
        self.lane_colors[idx % self.lane_colors.len()]
    }

    pub fn apply_to_ctx(&self, ctx: &egui::Context, mode: ThemeMode) {
        let mut style = Style::default();
        let mut visuals = match mode {
            ThemeMode::Dark => Visuals::dark(),
            ThemeMode::Light => Visuals::light(),
        };

        visuals.window_fill = self.bg_window;
        visuals.panel_fill = self.bg_panel;
        visuals.faint_bg_color = self.bg_panel_alt;
        visuals.extreme_bg_color = self.bg_window;
        visuals.selection.bg_fill = self.bg_selected;
        visuals.selection.stroke = Stroke::new(1.0, self.accent);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.border);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, self.text_primary);
        visuals.widgets.inactive.bg_fill = self.bg_panel_alt;
        visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, self.text_primary);
        visuals.widgets.hovered.bg_fill = self.bg_hover;
        visuals.widgets.hovered.weak_bg_fill = self.bg_hover;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, self.border);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, self.text_primary);
        visuals.widgets.active.bg_fill = self.bg_selected;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0, self.accent);
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
        visuals.widgets.active.corner_radius = CornerRadius::same(6);
        visuals.window_corner_radius = CornerRadius::same(8);
        visuals.window_stroke = Stroke::new(1.0, self.border);

        style.visuals = visuals;
        style.spacing.item_spacing = egui::vec2(6.0, 5.0);
        style.spacing.button_padding = egui::vec2(9.0, 4.5);
        style.spacing.indent = 16.0;
        ctx.set_style(style);
    }
}

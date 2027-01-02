use super::*;

pub const THEMES: [(Theme, &str, &str); 17] = [
    (Theme::System, "System", "Follows the operating system"),
    (Theme::Light, "Light", "Soft violet daylight"),
    (Theme::Dark, "Dark", "Refined near-black"),
    (Theme::Midnight, "Midnight", "Indigo after hours"),
    (Theme::Dracula, "Dracula", "Purple night"),
    (Theme::Nord, "Nord", "Arctic slate"),
    (Theme::Gruvbox, "Gruvbox", "Warm retro"),
    (Theme::Solarized, "Solarized", "Precision dark"),
    (Theme::Phosphor, "Phosphor", "Terminal green"),
    (Theme::TokyoNight, "Tokyo Night", "Neon city"),
    (Theme::Catppuccin, "Catppuccin Mocha", "Pastel coffee"),
    (Theme::OneDark, "One Dark", "Editor classic"),
    (Theme::Monokai, "Monokai", "Vivid contrast"),
    (Theme::RosePine, "Rosé Pine", "Muted rose"),
    (Theme::Everforest, "Everforest", "Forest calm"),
    (Theme::Synthwave, "Synthwave '84", "Neon dusk"),
    (Theme::AyuDark, "Ayu Dark", "Warm night"),
];

/// The Centola design tokens for one theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    pub canvas: Color32,
    pub panel: Color32,
    pub elevated: Color32,
    pub overlay: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub text_faint: Color32,
    pub accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
}

impl Palette {
    pub fn accent_soft(&self) -> Color32 {
        self.accent
            .gamma_multiply(if self.dark { 0.22 } else { 0.14 })
    }

    pub fn accent_faint(&self) -> Color32 {
        self.accent
            .gamma_multiply(if self.dark { 0.12 } else { 0.08 })
    }

    pub fn on_accent(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(10, 12, 16)
        } else {
            Color32::WHITE
        }
    }

    pub fn on_danger(&self) -> Color32 {
        Color32::WHITE
    }

    /// Background fill for idle controls and text fields.
    ///
    /// Kept a step away from every surface (`elevated` doubles as the dialog
    /// overlay in many palettes), so a control never disappears into the
    /// surface behind it.
    pub fn control(&self) -> Color32 {
        self.elevated.lerp_to_gamma(self.border_strong, 0.85)
    }

    /// Background fill for a hovered control, one clear step above [`Self::control`].
    pub fn control_hover(&self) -> Color32 {
        self.control().lerp_to_gamma(self.text_faint, 0.16)
    }

    /// Background for the selected tab.
    ///
    /// Tints the raised surface with the theme accent so the selected tab stays
    /// visible when `elevated` sits close to the tab bar (`panel`) or window
    /// (`overlay`), as it does in Phosphor or Monokai.
    pub fn tab_selected(&self) -> Color32 {
        let tint = if self.dark { 0.30 } else { 0.20 };
        self.elevated.lerp_to_gamma(self.accent, tint)
    }

    /// Background for a tab close button on hover.
    ///
    /// A translucent tint of the text color, so the button reads as a highlight
    /// on both the selected and inactive tab fills instead of a dark block.
    pub fn tab_close_hover(&self) -> Color32 {
        self.text
            .gamma_multiply(if self.dark { 0.12 } else { 0.06 })
    }

    pub fn shadow(&self) -> Color32 {
        if self.dark {
            Color32::from_rgba_unmultiplied(0, 0, 0, 140)
        } else {
            Color32::from_rgba_unmultiplied(20, 32, 48, 38)
        }
    }

    /// Semantic colors for the coder conversation and its shared widgets.
    pub fn conversation(&self) -> ConversationPalette {
        ConversationPalette::from(self)
    }
}

/// Theme-derived colors for coder conversation elements, shared by the
/// desktop conversation and the coder web UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConversationPalette {
    /// Agent prose, headings, and table text.
    pub body_text: Color32,
    /// Strong translucent tint used for filled surfaces such as the user turn bubble.
    pub user_bubble_fill: Color32,
    pub user_bubble_stroke: Color32,
    /// "You" / "You answered" role label.
    pub user_role: Color32,
    /// Agent prose role label.
    pub agent_role: Color32,
    /// Agent question role label.
    pub question_role: Color32,
    /// Question card surface, border, and option states.
    pub question_fill: Color32,
    pub question_stroke: Color32,
    pub question_option_fill: Color32,
    pub question_option_hover: Color32,
    pub question_option_stroke: Color32,
    pub question_option_hover_stroke: Color32,
    pub question_label: Color32,
    pub question_description: Color32,
    /// Tool call header, divider, monospace tool name, and identifying argument.
    pub tool_header: Color32,
    pub tool_divider: Color32,
    pub tool_name: Color32,
    pub tool_arg: Color32,
    /// TO-DO status marks and text.
    pub todo_pending: Color32,
    pub todo_in_progress: Color32,
    pub todo_done: Color32,
    pub todo_text: Color32,
    /// Session status marks and the running halo.
    pub status_question: Color32,
    pub status_question_text: Color32,
    pub status_running: Color32,
    pub status_running_halo: Color32,
    pub status_changes: Color32,
    pub status_idle: Color32,
    /// Markdown links and code surfaces.
    pub link: Color32,
    pub code_fill: Color32,
    pub code_inline_fill: Color32,
    pub table_header_fill: Color32,
    pub quote_stroke: Color32,
    pub marker: Color32,
    /// Diff add/delete/hunk text and tinted surfaces.
    pub diff_add_text: Color32,
    pub diff_add_fill: Color32,
    pub diff_add_word: Color32,
    pub diff_del_text: Color32,
    pub diff_del_fill: Color32,
    pub diff_del_word: Color32,
    pub diff_hunk_text: Color32,
    pub diff_hunk_fill: Color32,
}

impl ConversationPalette {
    pub fn from(palette: &Palette) -> Self {
        Self {
            body_text: palette.text,
            user_bubble_fill: palette.accent_soft(),
            user_bubble_stroke: palette.accent_tint(),
            user_role: palette.accent,
            agent_role: palette.text_muted,
            question_role: palette.warning,
            question_fill: palette.elevated,
            question_stroke: palette.accent_tint(),
            question_option_fill: palette.control(),
            question_option_hover: palette.control_hover(),
            question_option_stroke: palette.border,
            question_option_hover_stroke: palette.accent,
            question_label: palette.text,
            question_description: palette.text_muted,
            tool_header: palette.text_muted,
            tool_divider: palette.border,
            tool_name: palette.accent,
            tool_arg: palette.text_muted,
            todo_pending: palette.text_faint,
            todo_in_progress: palette.warning,
            todo_done: palette.success,
            todo_text: palette.text_muted,
            status_question: palette.accent,
            status_question_text: palette.on_accent(),
            status_running: palette.success,
            status_running_halo: palette.tint(palette.success, 0.19),
            status_changes: palette.warning,
            status_idle: palette.text_muted,
            link: palette.accent,
            code_fill: palette.elevated,
            code_inline_fill: palette.control(),
            table_header_fill: palette.hover,
            quote_stroke: palette.border_strong,
            marker: palette.text_muted,
            diff_add_text: palette.success,
            diff_add_fill: palette.tint(palette.success, if palette.dark { 0.13 } else { 0.11 }),
            diff_add_word: palette.tint(palette.success, if palette.dark { 0.30 } else { 0.22 }),
            diff_del_text: palette.danger,
            diff_del_fill: palette.tint(palette.danger, if palette.dark { 0.15 } else { 0.11 }),
            diff_del_word: palette.tint(palette.danger, if palette.dark { 0.32 } else { 0.22 }),
            diff_hunk_text: palette.accent,
            diff_hunk_fill: palette.tint(palette.accent, if palette.dark { 0.10 } else { 0.08 }),
        }
    }
}

impl Palette {
    /// Translucent tint of the theme accent, used for accent-colored borders.
    pub fn accent_tint(&self) -> Color32 {
        self.tint(self.accent, if self.dark { 0.55 } else { 0.45 })
    }

    /// An unmultiplied translucent color with `alpha` (0..=1) alpha.
    pub fn tint(&self, color: Color32, alpha: f32) -> Color32 {
        Color32::from_rgba_unmultiplied(
            color.r(),
            color.g(),
            color.b(),
            (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
        )
    }
}

pub const DARK: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(13, 16, 20),
    panel: Color32::from_rgb(18, 22, 28),
    elevated: Color32::from_rgb(23, 28, 36),
    overlay: Color32::from_rgb(29, 36, 48),
    hover: Color32::from_rgb(35, 42, 53),
    border: Color32::from_rgb(30, 36, 46),
    border_strong: Color32::from_rgb(58, 70, 86),
    text: Color32::from_rgb(232, 236, 242),
    text_muted: Color32::from_rgb(166, 176, 191),
    text_faint: Color32::from_rgb(118, 129, 144),
    accent: Color32::from_rgb(106, 162, 255),
    success: Color32::from_rgb(76, 195, 138),
    warning: Color32::from_rgb(229, 180, 84),
    danger: Color32::from_rgb(242, 109, 120),
};

pub const LIGHT: Palette = Palette {
    dark: false,
    canvas: Color32::from_rgb(246, 245, 251),
    panel: Color32::from_rgb(255, 255, 255),
    elevated: Color32::from_rgb(241, 238, 250),
    overlay: Color32::from_rgb(243, 241, 251),
    hover: Color32::from_rgb(236, 232, 250),
    border: Color32::from_rgb(238, 235, 247),
    border_strong: Color32::from_rgb(207, 199, 230),
    text: Color32::from_rgb(28, 23, 48),
    text_muted: Color32::from_rgb(91, 84, 120),
    text_faint: Color32::from_rgb(115, 108, 140),
    accent: Color32::from_rgb(124, 58, 237),
    success: Color32::from_rgb(5, 150, 105),
    warning: Color32::from_rgb(180, 83, 9),
    danger: Color32::from_rgb(225, 29, 72),
};

pub const MIDNIGHT: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(13, 11, 22),
    panel: Color32::from_rgb(22, 18, 37),
    elevated: Color32::from_rgb(29, 24, 48),
    overlay: Color32::from_rgb(31, 26, 51),
    hover: Color32::from_rgb(36, 29, 61),
    border: Color32::from_rgb(35, 29, 54),
    border_strong: Color32::from_rgb(59, 49, 89),
    text: Color32::from_rgb(236, 233, 245),
    text_muted: Color32::from_rgb(164, 157, 192),
    text_faint: Color32::from_rgb(128, 122, 155),
    accent: Color32::from_rgb(167, 139, 250),
    success: Color32::from_rgb(52, 211, 153),
    warning: Color32::from_rgb(251, 191, 36),
    danger: Color32::from_rgb(251, 113, 133),
};

pub const DRACULA: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(33, 34, 44),
    panel: Color32::from_rgb(40, 42, 54),
    elevated: Color32::from_rgb(52, 55, 70),
    overlay: Color32::from_rgb(52, 55, 70),
    hover: Color32::from_rgb(61, 64, 85),
    border: Color32::from_rgb(51, 53, 68),
    border_strong: Color32::from_rgb(86, 90, 117),
    text: Color32::from_rgb(248, 248, 242),
    text_muted: Color32::from_rgb(189, 192, 208),
    text_faint: Color32::from_rgb(140, 144, 165),
    accent: Color32::from_rgb(189, 147, 249),
    success: Color32::from_rgb(80, 250, 123),
    warning: Color32::from_rgb(241, 250, 140),
    danger: Color32::from_rgb(255, 85, 85),
};

pub const NORD: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(36, 41, 51),
    panel: Color32::from_rgb(46, 52, 64),
    elevated: Color32::from_rgb(59, 66, 82),
    overlay: Color32::from_rgb(59, 66, 82),
    hover: Color32::from_rgb(67, 76, 94),
    border: Color32::from_rgb(54, 61, 76),
    border_strong: Color32::from_rgb(85, 97, 122),
    text: Color32::from_rgb(236, 239, 244),
    text_muted: Color32::from_rgb(182, 192, 208),
    text_faint: Color32::from_rgb(146, 156, 173),
    accent: Color32::from_rgb(136, 192, 208),
    success: Color32::from_rgb(163, 190, 140),
    warning: Color32::from_rgb(235, 203, 139),
    danger: Color32::from_rgb(191, 97, 106),
};

pub const GRUVBOX: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(29, 32, 33),
    panel: Color32::from_rgb(40, 40, 40),
    elevated: Color32::from_rgb(50, 48, 47),
    overlay: Color32::from_rgb(60, 56, 54),
    hover: Color32::from_rgb(66, 62, 60),
    border: Color32::from_rgb(49, 47, 46),
    border_strong: Color32::from_rgb(80, 73, 69),
    text: Color32::from_rgb(235, 219, 178),
    text_muted: Color32::from_rgb(189, 174, 147),
    text_faint: Color32::from_rgb(155, 140, 122),
    accent: Color32::from_rgb(215, 153, 33),
    success: Color32::from_rgb(184, 187, 38),
    warning: Color32::from_rgb(250, 189, 47),
    danger: Color32::from_rgb(251, 73, 52),
};

pub const SOLARIZED: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(0, 33, 41),
    panel: Color32::from_rgb(0, 43, 54),
    elevated: Color32::from_rgb(7, 54, 66),
    overlay: Color32::from_rgb(7, 54, 66),
    hover: Color32::from_rgb(13, 67, 81),
    border: Color32::from_rgb(8, 51, 62),
    border_strong: Color32::from_rgb(23, 80, 95),
    text: Color32::from_rgb(238, 232, 213),
    text_muted: Color32::from_rgb(147, 161, 161),
    text_faint: Color32::from_rgb(127, 144, 147),
    accent: Color32::from_rgb(38, 139, 210),
    success: Color32::from_rgb(133, 153, 0),
    warning: Color32::from_rgb(181, 137, 0),
    danger: Color32::from_rgb(220, 50, 47),
};

pub const PHOSPHOR: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(0, 0, 0),
    panel: Color32::from_rgb(7, 16, 9),
    elevated: Color32::from_rgb(10, 26, 14),
    overlay: Color32::from_rgb(12, 32, 16),
    hover: Color32::from_rgb(16, 48, 26),
    border: Color32::from_rgb(12, 34, 18),
    border_strong: Color32::from_rgb(27, 87, 48),
    text: Color32::from_rgb(184, 255, 184),
    text_muted: Color32::from_rgb(110, 224, 110),
    text_faint: Color32::from_rgb(63, 143, 74),
    accent: Color32::from_rgb(53, 255, 109),
    success: Color32::from_rgb(57, 255, 136),
    warning: Color32::from_rgb(212, 255, 63),
    danger: Color32::from_rgb(255, 95, 86),
};

pub const TOKYO_NIGHT: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(26, 27, 38),
    panel: Color32::from_rgb(31, 35, 53),
    elevated: Color32::from_rgb(41, 46, 66),
    overlay: Color32::from_rgb(41, 46, 66),
    hover: Color32::from_rgb(52, 59, 88),
    border: Color32::from_rgb(36, 40, 60),
    border_strong: Color32::from_rgb(59, 66, 97),
    text: Color32::from_rgb(192, 202, 245),
    text_muted: Color32::from_rgb(154, 165, 206),
    text_faint: Color32::from_rgb(127, 137, 179),
    accent: Color32::from_rgb(122, 162, 247),
    success: Color32::from_rgb(158, 206, 106),
    warning: Color32::from_rgb(224, 175, 104),
    danger: Color32::from_rgb(247, 118, 142),
};

pub const CATPPUCCIN: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(24, 24, 37),
    panel: Color32::from_rgb(30, 30, 46),
    elevated: Color32::from_rgb(49, 50, 68),
    overlay: Color32::from_rgb(49, 50, 68),
    hover: Color32::from_rgb(69, 71, 90),
    border: Color32::from_rgb(39, 39, 56),
    border_strong: Color32::from_rgb(69, 71, 90),
    text: Color32::from_rgb(205, 214, 244),
    text_muted: Color32::from_rgb(166, 173, 200),
    text_faint: Color32::from_rgb(129, 134, 158),
    accent: Color32::from_rgb(203, 166, 247),
    success: Color32::from_rgb(166, 227, 161),
    warning: Color32::from_rgb(249, 226, 175),
    danger: Color32::from_rgb(243, 139, 168),
};

pub const ONE_DARK: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(33, 37, 43),
    panel: Color32::from_rgb(40, 44, 52),
    elevated: Color32::from_rgb(51, 56, 66),
    overlay: Color32::from_rgb(51, 56, 66),
    hover: Color32::from_rgb(59, 64, 72),
    border: Color32::from_rgb(49, 53, 61),
    border_strong: Color32::from_rgb(75, 82, 99),
    text: Color32::from_rgb(179, 186, 199),
    text_muted: Color32::from_rgb(160, 167, 180),
    text_faint: Color32::from_rgb(140, 147, 160),
    accent: Color32::from_rgb(97, 175, 239),
    success: Color32::from_rgb(152, 195, 121),
    warning: Color32::from_rgb(229, 192, 123),
    danger: Color32::from_rgb(224, 108, 117),
};

pub const MONOKAI: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(30, 31, 28),
    panel: Color32::from_rgb(39, 40, 34),
    elevated: Color32::from_rgb(62, 64, 53),
    overlay: Color32::from_rgb(62, 64, 53),
    hover: Color32::from_rgb(73, 75, 64),
    border: Color32::from_rgb(49, 51, 43),
    border_strong: Color32::from_rgb(85, 88, 74),
    text: Color32::from_rgb(248, 248, 242),
    text_muted: Color32::from_rgb(197, 200, 190),
    text_faint: Color32::from_rgb(146, 143, 127),
    accent: Color32::from_rgb(249, 38, 114),
    success: Color32::from_rgb(166, 226, 46),
    warning: Color32::from_rgb(230, 219, 116),
    danger: Color32::from_rgb(249, 38, 114),
};

pub const ROSE_PINE: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(25, 23, 36),
    panel: Color32::from_rgb(31, 29, 46),
    elevated: Color32::from_rgb(38, 35, 58),
    overlay: Color32::from_rgb(38, 35, 58),
    hover: Color32::from_rgb(64, 61, 82),
    border: Color32::from_rgb(37, 34, 56),
    border_strong: Color32::from_rgb(64, 61, 82),
    text: Color32::from_rgb(224, 222, 244),
    text_muted: Color32::from_rgb(144, 140, 170),
    text_faint: Color32::from_rgb(135, 132, 158),
    accent: Color32::from_rgb(196, 167, 231),
    success: Color32::from_rgb(156, 207, 216),
    warning: Color32::from_rgb(246, 193, 119),
    danger: Color32::from_rgb(235, 111, 146),
};

pub const EVERFOREST: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(35, 42, 46),
    panel: Color32::from_rgb(43, 51, 57),
    elevated: Color32::from_rgb(50, 60, 65),
    overlay: Color32::from_rgb(50, 60, 65),
    hover: Color32::from_rgb(58, 70, 76),
    border: Color32::from_rgb(50, 60, 66),
    border_strong: Color32::from_rgb(79, 91, 88),
    text: Color32::from_rgb(211, 198, 170),
    text_muted: Color32::from_rgb(157, 169, 160),
    text_faint: Color32::from_rgb(153, 155, 138),
    accent: Color32::from_rgb(167, 192, 128),
    success: Color32::from_rgb(167, 192, 128),
    warning: Color32::from_rgb(219, 188, 127),
    danger: Color32::from_rgb(230, 126, 128),
};

pub const SYNTHWAVE: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(36, 27, 47),
    panel: Color32::from_rgb(38, 35, 53),
    elevated: Color32::from_rgb(52, 41, 79),
    overlay: Color32::from_rgb(52, 41, 79),
    hover: Color32::from_rgb(63, 51, 89),
    border: Color32::from_rgb(48, 39, 70),
    border_strong: Color32::from_rgb(74, 59, 104),
    text: Color32::from_rgb(255, 255, 255),
    text_muted: Color32::from_rgb(182, 176, 208),
    text_faint: Color32::from_rgb(132, 139, 189),
    accent: Color32::from_rgb(255, 126, 219),
    success: Color32::from_rgb(114, 241, 184),
    warning: Color32::from_rgb(254, 222, 93),
    danger: Color32::from_rgb(254, 68, 80),
};

pub const AYU_DARK: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(10, 14, 20),
    panel: Color32::from_rgb(13, 16, 23),
    elevated: Color32::from_rgb(31, 36, 48),
    overlay: Color32::from_rgb(31, 36, 48),
    hover: Color32::from_rgb(39, 48, 64),
    border: Color32::from_rgb(26, 31, 42),
    border_strong: Color32::from_rgb(46, 56, 70),
    text: Color32::from_rgb(179, 177, 173),
    text_muted: Color32::from_rgb(138, 145, 153),
    text_faint: Color32::from_rgb(117, 124, 132),
    accent: Color32::from_rgb(255, 180, 84),
    success: Color32::from_rgb(170, 217, 76),
    warning: Color32::from_rgb(255, 209, 115),
    danger: Color32::from_rgb(240, 113, 120),
};

pub const ACCENT: Color32 = DARK.accent;
pub const SUCCESS: Color32 = DARK.success;
pub const WARNING: Color32 = DARK.warning;
pub const DANGER: Color32 = DARK.danger;

pub fn palette(theme: Theme, system_dark: bool) -> &'static Palette {
    match theme {
        Theme::System => {
            if system_dark {
                &DARK
            } else {
                &LIGHT
            }
        }
        Theme::Light => &LIGHT,
        Theme::Dark => &DARK,
        Theme::Midnight => &MIDNIGHT,
        Theme::Dracula => &DRACULA,
        Theme::Nord => &NORD,
        Theme::Gruvbox => &GRUVBOX,
        Theme::Solarized => &SOLARIZED,
        Theme::Phosphor => &PHOSPHOR,
        Theme::TokyoNight => &TOKYO_NIGHT,
        Theme::Catppuccin => &CATPPUCCIN,
        Theme::OneDark => &ONE_DARK,
        Theme::Monokai => &MONOKAI,
        Theme::RosePine => &ROSE_PINE,
        Theme::Everforest => &EVERFOREST,
        Theme::Synthwave => &SYNTHWAVE,
        Theme::AyuDark => &AYU_DARK,
    }
}

pub(super) const ACTIVE_THEME_KEY: &str = "centola.active-theme";

pub fn active_theme(ctx: &egui::Context) -> Theme {
    ctx.data(|data| data.get_temp::<Theme>(egui::Id::unique(ACTIVE_THEME_KEY)))
        .unwrap_or_else(|| {
            if ctx.global_style().visuals.dark_mode {
                Theme::Dark
            } else {
                Theme::Light
            }
        })
}

pub fn active_palette(ui: &egui::Ui) -> &'static Palette {
    palette(active_theme(ui.ctx()), ui.visuals().dark_mode)
}

pub fn accent_for(theme: Theme) -> Color32 {
    palette(theme, false).accent
}

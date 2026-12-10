use std::collections::BTreeMap;
use std::sync::Arc;

use eframe::egui::style::{WidgetVisuals, Widgets};
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Visuals};
use git_centola_backend::Theme;

/// Curated themes shown in Settings. The first entry mirrors the system theme.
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

    pub fn success_soft(&self) -> Color32 {
        self.success
            .gamma_multiply(if self.dark { 0.18 } else { 0.12 })
    }

    pub fn warning_soft(&self) -> Color32 {
        self.warning
            .gamma_multiply(if self.dark { 0.18 } else { 0.12 })
    }

    pub fn danger_soft(&self) -> Color32 {
        self.danger
            .gamma_multiply(if self.dark { 0.18 } else { 0.12 })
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
}

pub const DARK: Palette = Palette {
    dark: true,
    canvas: Color32::from_rgb(13, 16, 20),
    panel: Color32::from_rgb(18, 22, 28),
    elevated: Color32::from_rgb(23, 28, 36),
    overlay: Color32::from_rgb(29, 36, 48),
    hover: Color32::from_rgb(35, 42, 53),
    border: Color32::from_rgb(42, 51, 64),
    border_strong: Color32::from_rgb(58, 70, 86),
    text: Color32::from_rgb(232, 236, 242),
    text_muted: Color32::from_rgb(166, 176, 191),
    text_faint: Color32::from_rgb(107, 118, 134),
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
    border: Color32::from_rgb(226, 221, 240),
    border_strong: Color32::from_rgb(207, 199, 230),
    text: Color32::from_rgb(28, 23, 48),
    text_muted: Color32::from_rgb(91, 84, 120),
    text_faint: Color32::from_rgb(139, 132, 166),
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
    border: Color32::from_rgb(43, 36, 66),
    border_strong: Color32::from_rgb(59, 49, 89),
    text: Color32::from_rgb(236, 233, 245),
    text_muted: Color32::from_rgb(164, 157, 192),
    text_faint: Color32::from_rgb(111, 104, 140),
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
    border: Color32::from_rgb(68, 71, 90),
    border_strong: Color32::from_rgb(86, 90, 117),
    text: Color32::from_rgb(248, 248, 242),
    text_muted: Color32::from_rgb(189, 192, 208),
    text_faint: Color32::from_rgb(123, 127, 153),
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
    border: Color32::from_rgb(67, 76, 94),
    border_strong: Color32::from_rgb(85, 97, 122),
    text: Color32::from_rgb(236, 239, 244),
    text_muted: Color32::from_rgb(182, 192, 208),
    text_faint: Color32::from_rgb(125, 136, 156),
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
    border: Color32::from_rgb(60, 56, 54),
    border_strong: Color32::from_rgb(80, 73, 69),
    text: Color32::from_rgb(235, 219, 178),
    text_muted: Color32::from_rgb(189, 174, 147),
    text_faint: Color32::from_rgb(146, 131, 116),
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
    border: Color32::from_rgb(14, 63, 75),
    border_strong: Color32::from_rgb(23, 80, 95),
    text: Color32::from_rgb(238, 232, 213),
    text_muted: Color32::from_rgb(147, 161, 161),
    text_faint: Color32::from_rgb(101, 123, 131),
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
    border: Color32::from_rgb(18, 58, 30),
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
    border: Color32::from_rgb(41, 46, 66),
    border_strong: Color32::from_rgb(59, 66, 97),
    text: Color32::from_rgb(192, 202, 245),
    text_muted: Color32::from_rgb(154, 165, 206),
    text_faint: Color32::from_rgb(86, 95, 137),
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
    border: Color32::from_rgb(49, 50, 68),
    border_strong: Color32::from_rgb(69, 71, 90),
    text: Color32::from_rgb(205, 214, 244),
    text_muted: Color32::from_rgb(166, 173, 200),
    text_faint: Color32::from_rgb(108, 112, 134),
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
    border: Color32::from_rgb(59, 64, 72),
    border_strong: Color32::from_rgb(75, 82, 99),
    text: Color32::from_rgb(179, 186, 199),
    text_muted: Color32::from_rgb(138, 145, 158),
    text_faint: Color32::from_rgb(92, 99, 112),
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
    border: Color32::from_rgb(62, 64, 53),
    border_strong: Color32::from_rgb(85, 88, 74),
    text: Color32::from_rgb(248, 248, 242),
    text_muted: Color32::from_rgb(197, 200, 190),
    text_faint: Color32::from_rgb(117, 113, 94),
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
    border: Color32::from_rgb(38, 35, 58),
    border_strong: Color32::from_rgb(64, 61, 82),
    text: Color32::from_rgb(224, 222, 244),
    text_muted: Color32::from_rgb(144, 140, 170),
    text_faint: Color32::from_rgb(110, 106, 134),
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
    border: Color32::from_rgb(58, 70, 76),
    border_strong: Color32::from_rgb(79, 91, 88),
    text: Color32::from_rgb(211, 198, 170),
    text_muted: Color32::from_rgb(157, 169, 160),
    text_faint: Color32::from_rgb(122, 132, 120),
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
    border: Color32::from_rgb(52, 41, 79),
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
    border: Color32::from_rgb(31, 36, 48),
    border_strong: Color32::from_rgb(46, 56, 70),
    text: Color32::from_rgb(179, 177, 173),
    text_muted: Color32::from_rgb(138, 145, 153),
    text_faint: Color32::from_rgb(92, 103, 115),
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

const ACTIVE_THEME_KEY: &str = "centola.active-theme";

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

const NAME_MEDIUM: &str = "inter-medium";
const NAME_SEMIBOLD: &str = "inter-semibold";
const NAME_MONO: &str = "jetbrains-mono";

pub fn medium_family() -> FontFamily {
    FontFamily::Name(NAME_MEDIUM.into())
}

pub fn semibold_family() -> FontFamily {
    FontFamily::Name(NAME_SEMIBOLD.into())
}

pub fn monospace_family() -> FontFamily {
    FontFamily::Monospace
}

/// Font size shared by the top-bar controls: logo, menus, buttons, and search.
pub const CONTROL_FONT_SIZE: f32 = 13.0;

/// Font size shared by every status-bar message, chip, and control.
pub const STATUS_FONT_SIZE: f32 = 12.0;

/// Font shared by the top-bar controls, so they render at one weight and size.
pub fn control_font() -> FontId {
    FontId::new(CONTROL_FONT_SIZE, medium_family())
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let proportional = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let monospace = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    fonts.font_data.insert(
        "inter-regular".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "inter-medium".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Medium.ttf"
        ))),
    );
    fonts.font_data.insert(
        "inter-semibold".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-SemiBold.ttf"
        ))),
    );
    fonts.font_data.insert(
        NAME_MONO.to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/JetBrainsMono-Regular.ttf"
        ))),
    );

    let mut body = vec!["inter-regular".to_owned()];
    body.extend(proportional.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Proportional, body.clone());

    let mut medium = vec!["inter-medium".to_owned()];
    medium.extend(proportional.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Name(NAME_MEDIUM.into()), medium);

    let mut semibold = vec!["inter-semibold".to_owned()];
    semibold.extend(proportional.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Name(NAME_SEMIBOLD.into()), semibold);

    let mut mono = vec![NAME_MONO.to_owned()];
    mono.extend(monospace.iter().cloned());
    fonts.families.insert(FontFamily::Monospace, mono);

    ctx.set_fonts(fonts);
}

pub fn visuals_for(theme: Theme, system_dark: bool) -> Visuals {
    visuals_from(palette(theme, system_dark))
}

pub fn visuals(dark: bool) -> Visuals {
    visuals_from(if dark { &DARK } else { &LIGHT })
}

pub fn visuals_from(palette: &Palette) -> Visuals {
    let mut visuals = if palette.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.dark_mode = palette.dark;
    visuals.panel_fill = palette.canvas;
    visuals.window_fill = palette.overlay;
    visuals.window_stroke = Stroke::NONE;
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 4,
        color: palette.shadow(),
    };
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 2,
        color: palette.shadow(),
    };
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.extreme_bg_color = palette.canvas;
    // Text fields sit on the dialog surface (`overlay`), which equals `elevated`
    // in many palettes, so use the control fill to keep them visible.
    visuals.text_edit_bg_color = Some(palette.control());
    visuals.faint_bg_color = palette.elevated;
    visuals.code.bg_color = palette.elevated;
    visuals.code.stroke = Stroke::NONE;
    visuals.code.corner_radius = CornerRadius::same(5);
    visuals.selection.bg_fill = palette.accent_soft();
    // Selected widgets (selectable labels, buttons) take their text color from
    // `selection.stroke`, so it must be visible against `selection.bg_fill`.
    visuals.selection.stroke = Stroke::new(1.0, palette.text);
    visuals.hyperlink_color = palette.accent;
    visuals.warn_fg_color = palette.warning;
    visuals.error_fg_color = palette.danger;
    visuals.weak_text_color = Some(palette.text_muted);
    visuals.widgets = widget_visuals(palette);
    visuals
}

fn widget_visuals(palette: &Palette) -> Widgets {
    let corner = CornerRadius::same(6);
    Widgets {
        noninteractive: WidgetVisuals {
            bg_fill: palette.panel,
            weak_bg_fill: palette.panel,
            bg_stroke: Stroke::NONE,
            corner_radius: corner,
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
        inactive: WidgetVisuals {
            bg_fill: palette.control(),
            weak_bg_fill: palette.control(),
            bg_stroke: Stroke::NONE,
            corner_radius: corner,
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
        hovered: WidgetVisuals {
            bg_fill: palette.control_hover(),
            weak_bg_fill: palette.control_hover(),
            bg_stroke: Stroke::NONE,
            corner_radius: corner,
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
        active: WidgetVisuals {
            bg_fill: palette.accent_soft(),
            weak_bg_fill: palette.accent_soft(),
            bg_stroke: Stroke::NONE,
            corner_radius: corner,
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
        open: WidgetVisuals {
            bg_fill: palette.elevated,
            weak_bg_fill: palette.elevated,
            bg_stroke: Stroke::NONE,
            corner_radius: corner,
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
    }
}

pub fn text_styles() -> BTreeMap<TextStyle, FontId> {
    [
        (TextStyle::Small, FontId::proportional(11.5)),
        (TextStyle::Body, FontId::proportional(13.0)),
        (TextStyle::Button, FontId::new(13.0, medium_family())),
        (TextStyle::Heading, FontId::new(18.0, semibold_family())),
        (TextStyle::Monospace, FontId::monospace(12.5)),
    ]
    .into_iter()
    .collect()
}

/// Minimum width shared by every popup and context menu.
pub const MENU_WIDTH: f32 = 240.0;

pub(crate) fn menu_style(style: &mut egui::Style) {
    egui::containers::menu::menu_style(style);
    style.spacing.button_padding = egui::vec2(12.0, 4.0);
    style.spacing.menu_margin = egui::Margin::symmetric(10, 7);
}

/// Shared configuration for menu buttons, including nested submenus.
pub fn menu_config() -> egui::containers::menu::MenuConfig {
    egui::containers::menu::MenuConfig::new().style(menu_style)
}

/// Shows a menu button whose popup uses the shared menu sizing and padding.
pub fn menu_button<'a, R>(
    ui: &mut egui::Ui,
    title: impl egui::IntoAtoms<'a>,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let (response, inner) = egui::containers::menu::MenuButton::new(title)
        .config(menu_config())
        .ui(ui, |ui| {
            ui.set_min_width(MENU_WIDTH);
            add_contents(ui)
        });
    egui::InnerResponse::new(inner.map(|inner| inner.inner), response)
}

/// Shows a menu button drawn as three vertical dots, using the shared menu styling.
pub fn dots_menu_button<R>(
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let palette = active_palette(ui);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect.shrink(2.0), egui::CornerRadius::same(6), palette.hover);
    }
    let color = if response.hovered() || response.has_focus() {
        palette.text
    } else {
        palette.text_muted
    };
    let center = rect.center();
    for offset in [-5.0_f32, 0.0, 5.0] {
        ui.painter()
            .circle_filled(center + egui::vec2(0.0, offset), 1.8, color);
    }

    let inner = egui::Popup::menu(&response).style(menu_style).show(|ui| {
        ui.set_min_width(MENU_WIDTH);
        add_contents(ui)
    });
    egui::InnerResponse::new(inner.map(|inner| inner.inner), response)
}

/// Draws the heading shown at the top of a context menu, e.g. `Commit abc123`.
pub fn menu_title(ui: &mut egui::Ui, title: impl Into<String>) {
    let title = title.into();
    ui.scope(|ui| {
        ui.set_max_width(MENU_WIDTH);
        ui.add(
            egui::Label::new(egui::RichText::new(title).monospace().strong())
                .truncate()
                .selectable(false),
        );
    });
    ui.add_space(8.0);
}

/// Shows a context menu with the shared menu sizing and padding.
pub fn context_menu(
    response: &egui::Response,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> Option<egui::InnerResponse<()>> {
    egui::Popup::context_menu(response)
        .style(menu_style)
        .show(|ui| {
            ui.set_min_width(MENU_WIDTH);
            add_contents(ui);
        })
}

pub fn apply(ctx: &egui::Context, theme: Theme) {
    install_fonts(ctx);
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique(ACTIVE_THEME_KEY), theme));
    let preference = match theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Light => egui::ThemePreference::Light,
        _ => egui::ThemePreference::Dark,
    };
    ctx.set_theme(preference);

    let (dark, light) = match theme {
        Theme::System => (&DARK, &LIGHT),
        Theme::Light => (&LIGHT, &LIGHT),
        other => {
            let palette = palette(other, false);
            (palette, palette)
        }
    };
    for (egui_theme, palette) in [(egui::Theme::Dark, dark), (egui::Theme::Light, light)] {
        ctx.style_mut_of(egui_theme, |style| {
            style.visuals = visuals_from(palette);
            style.text_styles = text_styles();
            style.spacing.item_spacing = egui::vec2(8.0, 6.0);
            style.spacing.button_padding = egui::vec2(10.0, 5.0);
            style.spacing.interact_size.y = style.spacing.interact_size.y.max(26.0);
            style.spacing.menu_margin = egui::Margin::same(6);
            style.spacing.window_margin = egui::Margin::same(16);
            style.spacing.indent = 18.0;
            style.visuals.indent_has_left_vline = true;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_palettes() -> [Palette; 16] {
        [
            DARK,
            LIGHT,
            MIDNIGHT,
            DRACULA,
            NORD,
            GRUVBOX,
            SOLARIZED,
            PHOSPHOR,
            TOKYO_NIGHT,
            CATPPUCCIN,
            ONE_DARK,
            MONOKAI,
            ROSE_PINE,
            EVERFOREST,
            SYNTHWAVE,
            AYU_DARK,
        ]
    }

    #[test]
    fn maps_explicit_themes() {
        assert!(!visuals_for(Theme::Light, true).dark_mode);
        assert!(visuals_for(Theme::Dark, false).dark_mode);
        assert!(visuals_for(Theme::Midnight, false).dark_mode);
        assert!(visuals_for(Theme::Dracula, false).dark_mode);
        assert!(visuals_for(Theme::Nord, false).dark_mode);
        assert!(visuals_for(Theme::Gruvbox, false).dark_mode);
        assert!(visuals_for(Theme::Solarized, false).dark_mode);
        assert!(visuals_for(Theme::Phosphor, false).dark_mode);
        assert!(visuals_for(Theme::TokyoNight, false).dark_mode);
        assert!(visuals_for(Theme::Catppuccin, false).dark_mode);
        assert!(visuals_for(Theme::OneDark, false).dark_mode);
        assert!(visuals_for(Theme::Monokai, false).dark_mode);
        assert!(visuals_for(Theme::RosePine, false).dark_mode);
        assert!(visuals_for(Theme::Everforest, false).dark_mode);
        assert!(visuals_for(Theme::Synthwave, false).dark_mode);
        assert!(visuals_for(Theme::AyuDark, false).dark_mode);
    }

    #[test]
    fn follows_system_theme() {
        assert!(!visuals_for(Theme::System, false).dark_mode);
        assert!(visuals_for(Theme::System, true).dark_mode);
    }

    #[test]
    fn text_styles_are_scaled_for_readability() {
        let styles = text_styles();
        assert!(styles[&TextStyle::Body].size > styles[&TextStyle::Small].size);
        assert!(styles[&TextStyle::Heading].size > styles[&TextStyle::Body].size);
        assert_eq!(styles[&TextStyle::Monospace].family, FontFamily::Monospace);
        assert_eq!(styles[&TextStyle::Heading].family, semibold_family());
    }

    #[test]
    fn settings_lists_every_curated_theme() {
        let listed: Vec<Theme> = THEMES.iter().map(|(theme, _, _)| *theme).collect();
        assert_eq!(listed, Theme::ALL.to_vec());
    }

    #[test]
    fn curated_themes_have_distinct_accents() {
        let accents: std::collections::BTreeSet<_> = all_palettes()
            .iter()
            .map(|palette| (palette.accent.r(), palette.accent.g(), palette.accent.b()))
            .collect();
        assert_eq!(accents.len(), all_palettes().len());
    }

    #[test]
    fn every_palette_keeps_text_readable() {
        for palette in all_palettes() {
            let contrast = contrast_ratio(palette.text, palette.canvas);
            assert!(
                contrast >= 7.0,
                "text/canvas contrast {contrast} too low for {:?}",
                palette
            );
            let muted = contrast_ratio(palette.text_muted, palette.panel);
            assert!(
                muted >= 4.0,
                "muted text contrast {muted} too low for {:?}",
                palette
            );
        }
    }

    #[test]
    fn selected_text_stays_readable_in_every_palette() {
        for palette in all_palettes() {
            let visuals = visuals_from(&palette);
            assert_ne!(visuals.selection.stroke.color, Color32::TRANSPARENT);
            let background = over(palette.accent_soft(), palette.panel);
            let contrast = contrast_ratio(visuals.selection.stroke.color, background);
            assert!(
                contrast >= 4.5,
                "selected text contrast {contrast} too low for {:?}",
                palette
            );
        }
    }

    fn over(top: Color32, bottom: Color32) -> Color32 {
        let alpha = f32::from(top.a()) / 255.0;
        let blend = |top: u8, bottom: u8| {
            (f32::from(top) * alpha + f32::from(bottom) * (1.0 - alpha)).round() as u8
        };
        Color32::from_rgb(
            blend(top.r(), bottom.r()),
            blend(top.g(), bottom.g()),
            blend(top.b(), bottom.b()),
        )
    }

    #[test]
    fn every_palette_distinguishes_surfaces() {
        for palette in all_palettes() {
            assert_ne!(palette.canvas, palette.panel);
            assert_ne!(palette.panel, palette.elevated);
            assert_ne!(palette.border, palette.panel);
        }
    }

    #[test]
    fn idle_controls_stand_out_from_every_surface() {
        for palette in all_palettes() {
            let widgets = visuals_from(&palette).widgets;
            let idle = widgets.inactive.weak_bg_fill;
            let hovered = widgets.hovered.weak_bg_fill;
            assert_ne!(idle, Color32::TRANSPARENT);
            assert_ne!(idle, hovered);
            for surface in [palette.canvas, palette.panel, palette.overlay] {
                let contrast = contrast_ratio(idle, surface);
                assert!(
                    contrast >= 1.2,
                    "idle control contrast {contrast} too low against {surface:?} for {palette:?}"
                );
            }
        }
    }

    #[test]
    fn text_fields_stand_out_from_every_surface() {
        for palette in all_palettes() {
            let field = visuals_from(&palette).text_edit_bg_color();
            assert_ne!(field, Color32::TRANSPARENT);
            for surface in [
                palette.canvas,
                palette.panel,
                palette.elevated,
                palette.overlay,
            ] {
                let contrast = contrast_ratio(field, surface);
                assert!(
                    contrast >= 1.2,
                    "text field contrast {contrast} too low against {surface:?} for {palette:?}"
                );
            }
        }
    }

    #[test]
    fn selected_tabs_stand_out_from_every_surface() {
        for palette in all_palettes() {
            let tab = palette.tab_selected();
            for surface in [
                palette.canvas,
                palette.panel,
                palette.elevated,
                palette.overlay,
            ] {
                let contrast = contrast_ratio(tab, surface);
                assert!(
                    contrast >= 1.2,
                    "selected tab contrast {contrast} too low against {surface:?} for {palette:?}"
                );
            }
        }
    }

    #[test]
    fn tab_close_hover_is_a_translucent_overlay() {
        for palette in all_palettes() {
            let fill = palette.tab_close_hover();
            assert!(
                fill.a() < 255,
                "tab close hover should tint the tab, not paint over it, for {palette:?}"
            );
        }
    }

    fn contrast_ratio(a: Color32, b: Color32) -> f32 {
        let la = luminance(a);
        let lb = luminance(b);
        let (light, dark) = if la > lb { (la, lb) } else { (lb, la) };
        (light + 0.05) / (dark + 0.05)
    }

    fn luminance(color: Color32) -> f32 {
        let channel = |value: u8| {
            let value = f32::from(value) / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }
}

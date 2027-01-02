use std::collections::BTreeMap;
use std::sync::Arc;

use eframe::egui::style::{WidgetVisuals, Widgets};
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Visuals};
use git_centola_backend::Theme;

/// Curated themes shown in Settings. The first entry mirrors the system theme.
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

mod fonts;
mod menu;
mod palettes;
#[cfg(test)]
mod tests;
mod visuals;
mod web;

pub use fonts::*;
pub use menu::*;
pub use palettes::*;
pub use visuals::*;
pub(crate) use web::web_theme;

use fonts::install_fonts;
pub(crate) use menu::menu_style;

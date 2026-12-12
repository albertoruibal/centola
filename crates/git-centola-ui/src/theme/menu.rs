use super::*;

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

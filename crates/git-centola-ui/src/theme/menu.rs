use super::*;

/// Minimum width shared by every popup and context menu.
pub const MENU_WIDTH: f32 = 240.0;

pub(crate) fn menu_style(style: &mut egui::Style) {
    egui::containers::menu::menu_style(style);
    style.spacing.button_padding = egui::vec2(12.0, 4.0);
    style.spacing.menu_margin = egui::Margin::symmetric(10, 7);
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

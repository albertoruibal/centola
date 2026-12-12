use super::*;

pub(super) fn theme_card(
    ui: &mut egui::Ui,
    theme: Theme,
    label: &str,
    selected: bool,
    description: &str,
) -> egui::Response {
    let system_dark = ui.visuals().dark_mode;
    let palette = crate::theme::palette(theme, system_dark);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(180.0, 60.0), egui::Sense::click());
    let painter = ui.painter();
    let fill = if selected {
        palette.accent_soft()
    } else if response.hovered() {
        palette.hover
    } else {
        palette.panel
    };
    painter.rect_filled(rect, egui::CornerRadius::same(8), fill);
    painter.text(
        rect.left_top() + egui::vec2(12.0, 11.0),
        egui::Align2::LEFT_TOP,
        label,
        egui::FontId::new(12.5, crate::theme::semibold_family()),
        palette.text,
    );
    for (index, color) in [
        palette.accent,
        palette.success,
        palette.warning,
        palette.danger,
    ]
    .into_iter()
    .enumerate()
    {
        painter.circle_filled(
            egui::pos2(
                rect.left() + 16.0 + index as f32 * 13.0,
                rect.bottom() - 15.0,
            ),
            3.6,
            color,
        );
    }
    painter.text(
        egui::pos2(rect.right() - 10.0, rect.bottom() - 15.5),
        egui::Align2::RIGHT_CENTER,
        if selected { "\u{2713}" } else { "" },
        egui::FontId::new(12.0, crate::theme::semibold_family()),
        palette.accent,
    );
    response.on_hover_text(description)
}

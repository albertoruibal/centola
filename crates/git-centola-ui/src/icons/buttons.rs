use super::*;

pub fn button(ui: &mut egui::Ui, icon: Icon, tooltip: &str, enabled: bool) -> Response {
    button_sized_visible(ui, icon, tooltip, enabled, vec2(30.0, 28.0), true)
}

pub fn small_button(ui: &mut egui::Ui, icon: Icon, tooltip: &str, enabled: bool) -> Response {
    button_sized_visible(ui, icon, tooltip, enabled, vec2(16.0, 16.0), true)
}

pub fn small_button_visible(
    ui: &mut egui::Ui,
    icon: Icon,
    tooltip: &str,
    enabled: bool,
    visible: bool,
) -> Response {
    button_sized_visible(ui, icon, tooltip, enabled, vec2(16.0, 16.0), visible)
}

pub fn compact_button(ui: &mut egui::Ui, icon: Icon, tooltip: &str, enabled: bool) -> Response {
    button_sized_visible(ui, icon, tooltip, enabled, vec2(24.0, 24.0), true)
}

/// Size of an icon-only button in the window title bar. It matches the height
/// of the other title bar buttons (tabs, window controls) so it is as easy to
/// hit as they are.
pub const TITLE_BAR_BUTTON_SIZE: Vec2 = vec2(30.0, 30.0);

/// Glyph box inside a title bar button, matching the toolbar icons that share
/// the same row.
const TITLE_BAR_GLYPH_SIZE: f32 = 24.0;

pub fn title_bar_button(ui: &mut egui::Ui, icon: Icon, tooltip: &str, enabled: bool) -> Response {
    button_with_glyph(
        ui,
        icon,
        tooltip,
        enabled,
        TITLE_BAR_BUTTON_SIZE,
        Vec2::splat(TITLE_BAR_GLYPH_SIZE),
        true,
    )
}

pub(super) fn button_sized_visible(
    ui: &mut egui::Ui,
    icon: Icon,
    tooltip: &str,
    enabled: bool,
    size: Vec2,
    visible: bool,
) -> Response {
    button_with_glyph(ui, icon, tooltip, enabled, size, size, visible)
}

/// Shared icon button. The hit area is `size`; the glyph is painted inside a
/// centered box of `glyph` so larger hit areas do not bloat the icon.
fn button_with_glyph(
    ui: &mut egui::Ui,
    icon: Icon,
    tooltip: &str,
    enabled: bool,
    size: Vec2,
    glyph: Vec2,
    visible: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let visuals = ui.style().interact(&response);
    if visible {
        if enabled && (response.hovered() || response.has_focus()) {
            ui.painter()
                .rect_filled(rect.shrink(2.0), 4.0, visuals.bg_fill);
        }
        let color = if enabled {
            visuals.fg_stroke.color
        } else {
            ui.visuals().weak_text_color()
        };
        let icon_rect = Rect::from_center_size(rect.center(), glyph.min(size));
        paint(ui.painter(), icon_rect, icon, color);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tooltip));
    response.on_hover_text(tooltip)
}

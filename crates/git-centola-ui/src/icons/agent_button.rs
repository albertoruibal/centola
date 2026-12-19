use super::*;

pub(super) const MARK_BUTTON_HEIGHT: f32 = 28.0;
pub(super) const MARK_SIZE: f32 = 24.0;
pub(super) const AGENT_SPINNER_SIZE: f32 = 16.0;
pub(super) const BUTTON_PADDING: f32 = 6.0;
pub(super) const LABEL_GAP: f32 = 6.0;

/// Toolbar button for the Centola window: the mark followed by its name.
pub fn logo_button(ui: &mut egui::Ui, tooltip: &str, compact: bool) -> Response {
    labeled_button(ui, paint_logo, "Centola", false, tooltip, compact)
}

/// Toolbar button for the Centola Coder window (green mark).
pub fn coder_button(ui: &mut egui::Ui, busy: bool, tooltip: &str, compact: bool) -> Response {
    labeled_button(ui, paint_coder_logo, "Coder", busy, tooltip, compact)
}

/// Toolbar button for the Centola Reviewer window (blue glasses mark).
pub fn reviewer_button(ui: &mut egui::Ui, busy: bool, tooltip: &str, compact: bool) -> Response {
    labeled_button(ui, paint_reviewer_logo, "Reviewer", busy, tooltip, compact)
}

/// Toolbar button for the Centola Auditor window (amber inspection mark).
pub fn auditor_button(ui: &mut egui::Ui, busy: bool, tooltip: &str, compact: bool) -> Response {
    labeled_button(ui, paint_auditor_logo, "Auditor", busy, tooltip, compact)
}

/// Backwards-compatible alias for the reviewer button.
pub fn agent_button(ui: &mut egui::Ui, busy: bool, tooltip: &str, compact: bool) -> Response {
    reviewer_button(ui, busy, tooltip, compact)
}

/// Width taken by a labeled toolbar button, with or without its text label.
pub fn labeled_button_width(ui: &egui::Ui, label: &str, compact: bool) -> f32 {
    let base = BUTTON_PADDING * 2.0 + MARK_SIZE;
    if compact {
        base
    } else {
        base + LABEL_GAP + label_galley(ui, label).size().x
    }
}

fn label_galley(ui: &egui::Ui, label: &str) -> std::sync::Arc<egui::Galley> {
    let font = egui::FontId::new(theme::CONTROL_FONT_SIZE, theme::semibold_family());
    ui.painter()
        .layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER)
}

/// Toolbar button with a Centola mark and a text label. The spinner takes the
/// mark's place while work is running, so the label never shifts.
fn labeled_button(
    ui: &mut egui::Ui,
    paint: fn(&egui::Painter, Rect),
    label: &str,
    busy: bool,
    tooltip: &str,
    compact: bool,
) -> Response {
    let galley = label_galley(ui, label);
    let width = labeled_button_width(ui, label, compact);
    let (rect, response) = ui.allocate_exact_size(vec2(width, MARK_BUTTON_HEIGHT), Sense::click());
    let visuals = *ui.style().interact(&response);
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect.shrink(2.0), 4.0, visuals.bg_fill);
    }
    let mark_rect = if compact {
        compact_button_layout(rect)
    } else {
        labeled_button_layout(rect, galley.size()).0
    };
    if busy {
        ui.place(
            spinner_rect(mark_rect),
            egui::Spinner::new()
                .size(AGENT_SPINNER_SIZE)
                .color(visuals.fg_stroke.color),
        );
    } else {
        paint(ui.painter(), mark_rect);
    }
    if !compact {
        let (_, label_rect) = labeled_button_layout(rect, galley.size());
        ui.painter()
            .galley(label_rect.left_top(), galley, visuals.fg_stroke.color);
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response.on_hover_text(tooltip)
}

/// The mark rect of a compact button, centered in its square hit area.
pub(super) fn compact_button_layout(rect: Rect) -> Rect {
    Rect::from_center_size(rect.center(), Vec2::splat(MARK_SIZE))
}

/// Splits a labeled button into its mark and label rectangles.
pub(super) fn labeled_button_layout(rect: Rect, text_size: Vec2) -> (Rect, Rect) {
    let mark_rect = Rect::from_center_size(
        pos2(
            rect.left() + BUTTON_PADDING + MARK_SIZE / 2.0,
            rect.center().y,
        ),
        Vec2::splat(MARK_SIZE),
    );
    let label_rect = Rect::from_min_size(
        pos2(
            mark_rect.right() + LABEL_GAP,
            rect.center().y - text_size.y / 2.0,
        ),
        text_size,
    );
    (mark_rect, label_rect)
}

pub(super) fn spinner_rect(mark_rect: Rect) -> Rect {
    Rect::from_center_size(mark_rect.center(), Vec2::splat(AGENT_SPINNER_SIZE))
}

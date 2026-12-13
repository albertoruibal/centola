use super::*;

pub(super) const MARK_BUTTON_WIDTH: f32 = 30.0;
pub(super) const MARK_BUTTON_HEIGHT: f32 = 28.0;
pub(super) const MARK_SIZE: f32 = 24.0;
pub(super) const AGENT_SPINNER_SIZE: f32 = 16.0;
pub(super) const AGENT_ICON_GAP: f32 = 4.0;
pub(super) const WORDMARK: &str = "Centola";
pub(super) const WORDMARK_GAP: f32 = 6.0;
pub(super) const LOGO_BUTTON_PADDING: f32 = 4.0;
/// Space after the wordmark button so the logo, coder, and reviewer marks keep
/// an equal step. Session buttons reserve room for a spinner after the mark,
/// so the wordmark needs a wider lead-in to match them.
pub const LOGO_SESSION_GAP: f32 = MARK_BUTTON_WIDTH + AGENT_ICON_GAP + AGENT_SPINNER_SIZE
    - (LOGO_BUTTON_PADDING + MARK_SIZE / 2.0)
    - MARK_BUTTON_WIDTH / 2.0;

/// Toolbar button for the Centola wordmark and plain mark. The text and mark
/// share one click target, so either opens About, and both highlight together.
pub fn logo_button(ui: &mut egui::Ui, tooltip: &str) -> Response {
    let font = egui::FontId::new(theme::CONTROL_FONT_SIZE, theme::semibold_family());
    let galley = ui
        .painter()
        .layout_no_wrap(WORDMARK.to_owned(), font, Color32::PLACEHOLDER);
    let width = LOGO_BUTTON_PADDING * 2.0 + galley.size().x + WORDMARK_GAP + MARK_SIZE;
    let (rect, response) = ui.allocate_exact_size(vec2(width, MARK_BUTTON_HEIGHT), Sense::click());
    let visuals = ui.style().interact(&response);
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect.shrink(2.0), 4.0, visuals.bg_fill);
    }
    let (text_rect, mark_rect) = logo_layout(rect, galley.size());
    ui.painter()
        .galley(text_rect.left_top(), galley, visuals.fg_stroke.color);
    paint_logo(ui.painter(), mark_rect);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, WORDMARK));
    response.on_hover_text(tooltip)
}

/// Splits the wordmark button into its text and mark rectangles.
pub(super) fn logo_layout(rect: Rect, text_size: Vec2) -> (Rect, Rect) {
    let text_rect = Rect::from_min_size(
        pos2(
            rect.left() + LOGO_BUTTON_PADDING,
            rect.center().y - text_size.y / 2.0,
        ),
        text_size,
    );
    let mark_rect = Rect::from_center_size(
        pos2(
            rect.right() - LOGO_BUTTON_PADDING - MARK_SIZE / 2.0,
            rect.center().y,
        ),
        Vec2::splat(MARK_SIZE),
    );
    (text_rect, mark_rect)
}

/// Toolbar button for a session window. Reserves room for the spinner next to
/// the mark so running work never replaces or shifts the mark. Hover and click
/// feedback stays on the mark, matching the other toolbar buttons.
pub fn session_button(
    ui: &mut egui::Ui,
    paint: fn(&egui::Painter, Rect),
    busy: bool,
    tooltip: &str,
) -> Response {
    let width = MARK_BUTTON_WIDTH + AGENT_ICON_GAP + AGENT_SPINNER_SIZE;
    let (rect, allocated) = ui.allocate_exact_size(vec2(width, MARK_BUTTON_HEIGHT), Sense::hover());
    let button_rect = agent_button_rect(rect);
    let response = ui.interact(button_rect, allocated.id.with("button"), Sense::click());
    let (_, spinner_rect) = agent_button_layout(rect, busy);
    let visuals = paint_mark_button(ui, button_rect, &response, paint);
    if let Some(spinner_rect) = spinner_rect {
        ui.place(
            spinner_rect,
            egui::Spinner::new()
                .size(AGENT_SPINNER_SIZE)
                .color(visuals.fg_stroke.color),
        );
    }
    let response = response.on_hover_text(tooltip);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));

    response
}

/// Toolbar button for the Centola Coder window (green mark).
pub fn coder_button(ui: &mut egui::Ui, busy: bool, tooltip: &str) -> Response {
    session_button(ui, paint_coder_logo, busy, tooltip)
}

/// Toolbar button for the Centola Reviewer window (blue glasses mark).
pub fn reviewer_button(ui: &mut egui::Ui, busy: bool, tooltip: &str) -> Response {
    session_button(ui, paint_reviewer_logo, busy, tooltip)
}

/// Backwards-compatible alias for the reviewer button.
pub fn agent_button(ui: &mut egui::Ui, busy: bool, tooltip: &str) -> Response {
    reviewer_button(ui, busy, tooltip)
}

/// Paints the shared mark button chrome (hover fill, centered mark, hover
/// cursor) used by both the plain and agent marks.
pub(super) fn paint_mark_button(
    ui: &mut egui::Ui,
    button_rect: Rect,
    response: &Response,
    paint: impl FnOnce(&egui::Painter, Rect),
) -> egui::style::WidgetVisuals {
    let visuals = ui.style().interact(response);
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(button_rect.shrink(2.0), 4.0, visuals.bg_fill);
    }
    paint(
        ui.painter(),
        Rect::from_center_size(button_rect.center(), Vec2::splat(MARK_SIZE)),
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    *visuals
}

pub(super) fn agent_button_rect(rect: Rect) -> Rect {
    Rect::from_min_size(rect.min, vec2(MARK_BUTTON_WIDTH, rect.height()))
}

pub(super) fn agent_button_layout(rect: Rect, busy: bool) -> (Rect, Option<Rect>) {
    let button_rect = agent_button_rect(rect);
    let logo_rect = Rect::from_center_size(button_rect.center(), Vec2::splat(MARK_SIZE));
    let spinner_rect = busy.then(|| {
        Rect::from_center_size(
            pos2(
                button_rect.right() + AGENT_ICON_GAP + AGENT_SPINNER_SIZE / 2.0,
                rect.center().y,
            ),
            Vec2::splat(AGENT_SPINNER_SIZE),
        )
    });
    (logo_rect, spinner_rect)
}

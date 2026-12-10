use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Rect, Response, RichText, Sense, Stroke,
    Vec2, pos2, vec2,
};

use crate::icons::{self, Icon};
use crate::theme::{self, Palette, active_palette, control_font, medium_family, semibold_family};

pub fn primary_button(ui: &mut egui::Ui, text: impl Into<String>) -> Response {
    let palette = active_palette(ui);
    ui.add(
        egui::Button::new(
            RichText::new(text.into())
                .color(palette.on_accent())
                .font(control_font()),
        )
        .fill(palette.accent)
        .corner_radius(CornerRadius::same(6))
        .min_size(vec2(0.0, 28.0)),
    )
}

pub fn secondary_button(ui: &mut egui::Ui, text: impl Into<String>) -> Response {
    let palette = active_palette(ui);
    ui.add(
        egui::Button::new(
            RichText::new(text.into())
                .color(palette.text)
                .font(control_font()),
        )
        .fill(palette.control())
        .corner_radius(CornerRadius::same(6))
        .min_size(vec2(0.0, 28.0)),
    )
}

/// A secondary dialog button with a leading icon.
pub fn secondary_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
) -> Response {
    let palette = active_palette(ui);
    let font = control_font();
    let text_color = if enabled {
        palette.text
    } else {
        palette.text_faint
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, text_color);
    let icon_size = 14.0;
    let padding = 10.0;
    let gap = 6.0;
    let size = vec2(padding * 2.0 + icon_size + gap + galley.size().x, 28.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let hovered = enabled && (response.hovered() || response.has_focus());
    let fill = if hovered {
        palette.control_hover()
    } else {
        palette.control()
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + padding + icon_size / 2.0, rect.center().y),
        Vec2::splat(icon_size),
    );
    icons::paint(ui.painter(), icon_rect, icon, text_color);
    ui.painter().galley(
        pos2(
            rect.left() + padding + icon_size + gap,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        text_color,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response.on_hover_text(tooltip)
}

pub fn danger_button(ui: &mut egui::Ui, text: impl Into<String>) -> Response {
    let palette = active_palette(ui);
    ui.add(
        egui::Button::new(
            RichText::new(text.into())
                .color(palette.on_danger())
                .font(control_font()),
        )
        .fill(palette.danger)
        .corner_radius(CornerRadius::same(6))
        .min_size(vec2(0.0, 28.0)),
    )
}

pub fn ghost_button(ui: &mut egui::Ui, text: impl Into<String>) -> Response {
    let palette = active_palette(ui);
    ui.add(egui::Button::new(
        RichText::new(text.into())
            .color(palette.text_muted)
            .font(control_font()),
    ))
}

pub fn chip(ui: &mut egui::Ui, text: &str, color: Color32) -> Response {
    chip_sized(ui, text, color, 11.0)
}

pub fn chip_sized(ui: &mut egui::Ui, text: &str, color: Color32, font_size: f32) -> Response {
    let font = FontId::new(font_size, medium_family());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let height = (font_size + 9.0).max(20.0);
    let size = vec2(galley.size().x + 14.0, height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius::same((height / 2.0) as u8),
        color.gamma_multiply(0.14),
    );
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    response
}

pub fn card_frame(ui: &egui::Ui) -> egui::Frame {
    let palette = active_palette(ui);
    egui::Frame::new()
        .fill(palette.elevated)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(12)
}

pub fn card<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    card_frame(ui).show(ui, add_contents).inner
}

pub fn section_header(ui: &mut egui::Ui, title: &str) {
    let palette = active_palette(ui);
    ui.label(
        RichText::new(title)
            .font(FontId::new(10.5, semibold_family()))
            .color(palette.text_faint),
    );
}

pub fn divider(ui: &mut egui::Ui) {
    let palette = active_palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, palette.border);
}

pub fn accent_bar(ui: &mut egui::Ui, color: Color32, add_contents: impl FnOnce(&mut egui::Ui)) {
    let palette = active_palette(ui);
    card_frame(ui).fill(palette.elevated).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(3.0, 20.0), Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(2), color);
            ui.add_space(2.0);
            ui.vertical(add_contents);
        });
    });
}

#[derive(Debug)]
pub struct TabResponse {
    pub response: Response,
    pub clicked: bool,
    pub close_clicked: bool,
}

/// Width reserved by [`view_tab`] for `label`, so a tab strip can measure its
/// content before rendering it.
pub fn tab_width(ui: &mut egui::Ui, label: &str, closable: bool) -> f32 {
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), control_font(), Color32::PLACEHOLDER);
    let icon_size = 14.0;
    let padding = 10.0;
    let gap = 6.0;
    let close_size = if closable { 16.0 } else { 0.0 };
    padding * 2.0
        + icon_size
        + gap
        + galley.size().x
        + if closable { gap + close_size } else { 0.0 }
}

pub const TAB_SCROLL_ARROW_WIDTH: f32 = 22.0;

/// A small chevron used to move an overflowing tab strip.
pub fn tab_scroll_arrow(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: Rect,
    icon: Icon,
    label: &str,
    enabled: bool,
) -> Response {
    let palette = active_palette(ui);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    let hovered = enabled && response.hovered();
    if hovered {
        ui.painter()
            .rect_filled(rect.shrink(2.0), CornerRadius::same(5), palette.hover);
    }
    let color = if !enabled {
        palette.text_faint
    } else if hovered {
        palette.text
    } else {
        palette.text_muted
    };
    icons::paint(ui.painter(), rect, icon, color);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn strip_offset(content_width: f32, inner_width: f32, offset: f32) -> (f32, f32) {
    let max = (content_width - inner_width).max(0.0);
    (max, offset.clamp(0.0, max))
}

/// Renders a horizontal tab strip that replaces its scroll bar with chevron
/// buttons when the content does not fit. `content_width` must match the width
/// of what `add_contents` lays out.
pub fn arrow_scroll_strip(
    ui: &mut egui::Ui,
    id: egui::Id,
    content_width: f32,
    height: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let available = ui.available_width().max(0.0);
    if content_width <= available + 0.5 || available <= TAB_SCROLL_ARROW_WIDTH * 2.0 {
        if available > 0.0 {
            ui.allocate_ui_with_layout(
                vec2(available, height),
                Layout::left_to_right(Align::Center),
                add_contents,
            );
        } else {
            ui.horizontal(add_contents);
        }
        return;
    }

    let arrow = TAB_SCROLL_ARROW_WIDTH;
    let inner_width = (available - arrow * 2.0).max(1.0);
    let (max_offset, mut offset) = strip_offset(
        content_width,
        inner_width,
        ui.ctx()
            .data(|data| data.get_temp::<f32>(id))
            .unwrap_or(0.0),
    );
    let step = (inner_width * 0.8).max(arrow);

    let (row_rect, _) = ui.allocate_exact_size(vec2(available, height), Sense::hover());
    let left_rect = Rect::from_min_size(row_rect.min, vec2(arrow, height));
    let right_rect = Rect::from_min_size(
        pos2(row_rect.right() - arrow, row_rect.top()),
        vec2(arrow, height),
    );
    let scroller_rect = Rect::from_min_max(
        pos2(left_rect.right(), row_rect.top()),
        pos2(right_rect.left(), row_rect.bottom()),
    );

    if tab_scroll_arrow(
        ui,
        id.with("left"),
        left_rect,
        Icon::ChevronLeft,
        "Scroll tabs left",
        offset > 0.5,
    )
    .clicked()
    {
        offset = (offset - step).max(0.0);
    }
    if tab_scroll_arrow(
        ui,
        id.with("right"),
        right_rect,
        Icon::ChevronRight,
        "Scroll tabs right",
        offset < max_offset - 0.5,
    )
    .clicked()
    {
        offset = (offset + step).min(max_offset);
    }
    offset = strip_offset(content_width, inner_width, offset).1;

    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(scroller_rect)
            .layout(Layout::left_to_right(Align::Center))
            .id_salt(id.with("scroll-ui")),
    );
    let output = egui::ScrollArea::horizontal()
        .id_salt(id.with("scroll"))
        .auto_shrink([false, false])
        .max_height(height)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .horizontal_scroll_offset(offset)
        .show(&mut child, |ui| {
            ui.horizontal(add_contents);
        });
    let (_, scrolled) = strip_offset(content_width, inner_width, output.state.clamped_offset().x);
    ui.ctx().data_mut(|data| data.insert_temp(id, scrolled));
}

pub fn view_tab(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    active: bool,
    closable: bool,
    busy: bool,
) -> TabResponse {
    let palette = active_palette(ui);
    let text_color = if active {
        palette.text
    } else {
        palette.text_muted
    };
    let font = control_font();
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, text_color);
    let icon_size = 14.0;
    let padding = 10.0;
    let gap = 6.0;
    let close_size = if closable { 16.0 } else { 0.0 };
    let width = tab_width(ui, label, closable);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    let painter = ui.painter().clone();

    if active {
        painter.rect_filled(rect, CornerRadius::same(7), palette.tab_selected());
    } else if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(7), palette.hover);
    }

    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + padding + icon_size / 2.0, rect.center().y),
        vec2(icon_size, icon_size),
    );
    let icon_color = if active {
        palette.accent
    } else if response.hovered() {
        palette.text
    } else {
        palette.text_faint
    };
    if busy {
        ui.place(
            icon_rect,
            egui::Spinner::new().size(icon_size).color(icon_color),
        );
    } else {
        icons::paint(&painter, icon_rect, icon, icon_color);
    }

    painter.galley(
        pos2(
            rect.left() + padding + icon_size + gap,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        text_color,
    );

    let mut close_clicked = false;
    if closable && (active || response.hovered()) {
        let close_rect = Rect::from_center_size(
            pos2(rect.right() - padding - close_size / 2.0, rect.center().y),
            vec2(close_size, close_size),
        );
        let close_response = ui.interact(close_rect, response.id.with("close"), Sense::click());
        if close_response.hovered() {
            painter.rect_filled(close_rect, CornerRadius::same(4), palette.hover);
        }
        let color = if close_response.hovered() {
            palette.text
        } else {
            palette.text_faint
        };
        let inset = close_rect.shrink(5.0);
        painter.add(egui::Shape::line(
            vec![inset.left_top(), inset.right_bottom()],
            Stroke::new(1.4, color),
        ));
        painter.add(egui::Shape::line(
            vec![inset.right_top(), inset.left_bottom()],
            Stroke::new(1.4, color),
        ));
        close_clicked = close_response.clicked();
    }

    let clicked = response.clicked() && !close_clicked;
    TabResponse {
        response,
        clicked,
        close_clicked,
    }
}

pub fn empty_state(ui: &mut egui::Ui, title: &str, body: &str, action: Option<&str>) -> bool {
    let palette = active_palette(ui);
    let mut clicked = false;
    let height = ui.available_height();
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), height),
        Layout::top_down(Align::Center),
        |ui| {
            ui.add_space((height * 0.24).max(24.0));
            let (logo_rect, _) = ui.allocate_exact_size(vec2(76.0, 76.0), Sense::hover());
            icons::paint_logo(ui.painter(), logo_rect);
            ui.add_space(14.0);
            ui.label(
                RichText::new(title)
                    .font(FontId::new(20.0, semibold_family()))
                    .color(palette.text),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(body)
                    .font(FontId::proportional(13.0))
                    .color(palette.text_muted),
            );
            if let Some(action) = action {
                ui.add_space(14.0);
                if primary_button(ui, action).clicked() {
                    clicked = true;
                }
            }
        },
    );
    clicked
}

pub fn toolbar_icon(ui: &mut egui::Ui, icon: Icon, tooltip: &str, enabled: bool) -> Response {
    icons::button(ui, icon, tooltip, enabled)
}

pub fn toolbar_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
) -> Response {
    let palette = active_palette(ui);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let font = control_font();
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, palette.text_muted);
    let icon_size = 24.0;
    let padding = 8.0;
    let gap = 6.0;
    let size = vec2(padding * 2.0 + icon_size + gap + galley.size().x, 30.0);
    let (rect, response) = ui.allocate_exact_size(size, sense);

    let hovered = enabled && (response.hovered() || response.has_focus());
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), palette.hover);
    }
    let color = if !enabled {
        palette.text_faint
    } else if hovered {
        palette.text
    } else {
        palette.text_muted
    };
    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + padding + icon_size / 2.0, rect.center().y),
        Vec2::splat(icon_size),
    );
    icons::paint(ui.painter(), icon_rect, icon, color);
    ui.painter().galley(
        pos2(
            rect.left() + padding + icon_size + gap,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
    response.on_hover_text(tooltip)
}

pub fn compact_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
) -> Response {
    let palette = active_palette(ui);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let font = control_font();
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, palette.text_muted);
    let icon_size = 14.0;
    let padding = 7.0;
    let gap = 5.0;
    let size = vec2(padding * 2.0 + icon_size + gap + galley.size().x, 22.0);
    let (rect, response) = ui.allocate_exact_size(size, sense);

    let visuals = if enabled {
        ui.style().interact(&response)
    } else {
        &ui.style().visuals.widgets.inactive
    };
    ui.painter().rect_filled(
        rect.expand(visuals.expansion),
        visuals.corner_radius,
        visuals.weak_bg_fill,
    );
    let color = if enabled {
        visuals.fg_stroke.color
    } else {
        ui.visuals().weak_text_color()
    };
    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + padding + icon_size / 2.0, rect.center().y),
        Vec2::splat(icon_size),
    );
    icons::paint(ui.painter(), icon_rect, icon, color);
    ui.painter().galley(
        pos2(
            rect.left() + padding + icon_size + gap,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response.on_hover_text(tooltip)
}

/// A flush title-bar button for minimize, maximize/restore, and close.
///
/// The close button gets the danger treatment so it reads as destructive
/// even when the rest of the title bar is themed lightly.
pub fn window_control(ui: &mut egui::Ui, icon: Icon, tooltip: &str, danger: bool) -> Response {
    let palette = active_palette(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(36.0, 30.0), Sense::click());
    if response.hovered() || response.has_focus() {
        let fill = if danger {
            palette.danger
        } else {
            palette.hover
        };
        ui.painter()
            .rect_filled(rect.shrink2(vec2(2.0, 1.0)), CornerRadius::same(4), fill);
    }
    let color = if (response.hovered() || response.has_focus()) && danger {
        palette.on_danger()
    } else if response.hovered() || response.has_focus() {
        palette.text
    } else {
        palette.text_muted
    };
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(20.0));
    icons::paint(ui.painter(), icon_rect, icon, color);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    response.on_hover_text(tooltip)
}

pub fn palette(ui: &egui::Ui) -> &'static Palette {
    active_palette(ui)
}

pub fn dim(ui: &mut egui::Ui, text: &str) -> Response {
    let palette = active_palette(ui);
    ui.label(RichText::new(text).color(palette.text_muted))
}

pub fn key_hint(ui: &mut egui::Ui, text: &str) -> Response {
    let palette = active_palette(ui);
    let font = FontId::new(10.5, theme::monospace_family());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, palette.text_muted);
    let size = vec2(galley.size().x + 10.0, 18.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(4), palette.elevated);
    painter.galley(
        rect.center() - galley.size() / 2.0,
        galley,
        palette.text_muted,
    );
    response
}

pub fn icon_label(ui: &mut egui::Ui, icon: Icon, text: &str, muted: bool) -> Response {
    let palette = active_palette(ui);
    let color = if muted {
        palette.text_muted
    } else {
        palette.text
    };
    ui.horizontal(|ui| {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
        icons::paint(ui.painter(), rect, icon, color);
        ui.label(RichText::new(text).color(color));
        response
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::{strip_offset, window_control};
    use crate::icons::Icon;

    #[test]
    fn offsets_stay_inside_the_overflow_range() {
        assert_eq!(strip_offset(80.0, 120.0, 0.0), (0.0, 0.0));
        assert_eq!(strip_offset(200.0, 120.0, 40.0), (80.0, 40.0));
    }

    #[test]
    fn offsets_clamp_at_both_ends() {
        assert_eq!(strip_offset(200.0, 120.0, -10.0), (80.0, 0.0));
        assert_eq!(strip_offset(200.0, 120.0, 200.0), (80.0, 80.0));
    }

    #[test]
    fn temp_window_control_hover_with_drag_overlay() {
        use egui_kittest::Harness;
        let mut harness = Harness::builder()
            .with_size([400.0, 80.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, state: &mut (bool, Option<egui::Rect>)| {
                    let _drag = ui.interact(
                        ui.max_rect(),
                        egui::Id::unique("bg-drag"),
                        egui::Sense::click_and_drag(),
                    );
                    let wc = window_control(ui, Icon::Close, "Close", true);
                    state.1 = Some(wc.rect);
                    state.0 = wc.hovered();
                },
                (false, None),
            );
        harness.run();
        let rect = harness.state().1.expect("rect");
        harness.hover_at(rect.center());
        harness.run();
        eprintln!("hovered = {} rect = {rect:?}", harness.state().0);
        assert!(harness.state().0, "window control not hovered");
    }
}

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Rect, Response, RichText, Sense, Stroke,
    Vec2, pos2, vec2,
};

use crate::icons::{self, Icon};
use crate::status::StatusMessage;
use crate::theme::{Palette, active_palette, control_font, medium_family, semibold_family};

pub fn primary_button(ui: &mut egui::Ui, text: impl Into<String>) -> Response {
    let palette = active_palette(ui);
    filled_button(ui, text, palette.on_accent(), palette.accent)
}

pub fn secondary_button(ui: &mut egui::Ui, text: impl Into<String>) -> Response {
    let palette = active_palette(ui);
    filled_button(ui, text, palette.text, palette.control())
}

fn filled_button(
    ui: &mut egui::Ui,
    text: impl Into<String>,
    color: Color32,
    fill: Color32,
) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text.into()).color(color).font(control_font()))
            .fill(fill)
            .corner_radius(CornerRadius::same(6))
            .min_size(vec2(0.0, 28.0)),
    )
}

const BUTTON_BADGE_FONT_SIZE: f32 = 11.0;
const BUTTON_BADGE_PADDING: f32 = 5.0;
const BUTTON_BADGE_HEIGHT: f32 = 18.0;
const BUTTON_BADGE_GAP: f32 = 6.0;

#[derive(Clone, Copy)]
pub struct ButtonBadge<'a> {
    pub text: &'a str,
    pub color: Color32,
}

fn badge_galley(ui: &egui::Ui, text: &str) -> std::sync::Arc<egui::Galley> {
    ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::new(BUTTON_BADGE_FONT_SIZE, medium_family()),
        Color32::PLACEHOLDER,
    )
}

fn badge_width(ui: &egui::Ui, text: &str) -> f32 {
    badge_galley(ui, text).size().x + 2.0 * BUTTON_BADGE_PADDING
}

fn paint_button_badge(
    ui: &egui::Ui,
    button_rect: Rect,
    right_padding: f32,
    badge: ButtonBadge<'_>,
    primary: bool,
    enabled: bool,
) {
    let galley = badge_galley(ui, badge.text);
    let width = galley.size().x + 2.0 * BUTTON_BADGE_PADDING;
    let rect = Rect::from_min_size(
        pos2(
            button_rect.right() - right_padding - width,
            button_rect.center().y - BUTTON_BADGE_HEIGHT / 2.0,
        ),
        vec2(width, BUTTON_BADGE_HEIGHT),
    );
    let (fill, text_color) = if !enabled {
        (
            ui.visuals().weak_text_color().gamma_multiply(0.10),
            ui.visuals().weak_text_color(),
        )
    } else if primary {
        (
            active_palette(ui).on_accent().gamma_multiply(0.20),
            active_palette(ui).on_accent(),
        )
    } else {
        (badge.color.gamma_multiply(0.16), badge.color)
    };
    ui.painter().rect_filled(
        rect,
        CornerRadius::same((BUTTON_BADGE_HEIGHT / 2.0) as u8),
        fill,
    );
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, text_color);
}

/// A primary action button with a leading icon.
pub fn primary_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
) -> Response {
    icon_button(
        ui,
        icon,
        label,
        tooltip,
        enabled,
        IconButtonKind::Primary,
        None,
    )
}

/// A primary action button showing only its icon.
pub fn compact_primary_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
) -> Response {
    icon_button(
        ui,
        icon,
        label,
        tooltip,
        enabled,
        IconButtonKind::PrimaryCompact,
        None,
    )
}

/// A primary action button with an optional count badge inside the button.
pub fn primary_icon_button_with_badge(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
    badge: Option<ButtonBadge<'_>>,
) -> Response {
    icon_button(
        ui,
        icon,
        label,
        tooltip,
        enabled,
        IconButtonKind::Primary,
        badge,
    )
}

/// A compact primary action button with an optional count badge inside the button.
pub fn compact_primary_icon_button_with_badge(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
    badge: Option<ButtonBadge<'_>>,
) -> Response {
    icon_button(
        ui,
        icon,
        label,
        tooltip,
        enabled,
        IconButtonKind::PrimaryCompact,
        badge,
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
    icon_button(
        ui,
        icon,
        label,
        tooltip,
        enabled,
        IconButtonKind::Secondary,
        None,
    )
}

/// An icon-and-label action rendered without button chrome, for status bars.
pub fn plain_icon_button(ui: &mut egui::Ui, icon: Icon, label: &str, tooltip: &str) -> Response {
    let palette = active_palette(ui);
    let font = FontId::new(
        crate::theme::STATUS_FONT_SIZE,
        crate::theme::monospace_family(),
    );
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    let icon_size = 14.0;
    let gap = 5.0;
    let size = vec2(icon_size + gap + galley.size().x, 20.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let color = if response.hovered() || response.has_focus() {
        palette.text
    } else {
        palette.text_muted
    };
    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + icon_size / 2.0, rect.center().y),
        Vec2::splat(icon_size),
    );
    icons::paint(ui.painter(), icon_rect, icon, color);
    ui.painter().galley_with_override_text_color(
        pos2(
            rect.left() + icon_size + gap,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

/// A compact secondary icon-only button that keeps its accessible label.
pub fn compact_secondary_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
) -> Response {
    icon_button(
        ui,
        icon,
        label,
        tooltip,
        enabled,
        IconButtonKind::SecondaryCompact,
        None,
    )
}

pub fn secondary_icon_button_width(ui: &egui::Ui, label: &str, compact: bool) -> f32 {
    let base = 10.0 * 2.0 + 14.0;
    if compact {
        base
    } else {
        base + 6.0 + control_galley(ui, label).size().x
    }
}

pub fn button_text_width(ui: &egui::Ui, label: &str) -> f32 {
    control_galley(ui, label).size().x
}

pub fn primary_icon_button_width(ui: &egui::Ui, label: &str, compact: bool) -> f32 {
    primary_icon_button_width_with_badge(ui, label, compact, None)
}

pub fn primary_icon_button_width_with_badge(
    ui: &egui::Ui,
    label: &str,
    compact: bool,
    badge: Option<&str>,
) -> f32 {
    let base = 10.0 * 2.0 + 14.0;
    let width = if compact {
        base
    } else {
        base + 6.0 + control_galley(ui, label).size().x
    };
    width + badge.map_or(0.0, |text| BUTTON_BADGE_GAP + badge_width(ui, text))
}

#[derive(Clone, Copy)]
enum IconButtonKind {
    Primary,
    PrimaryCompact,
    Secondary,
    SecondaryCompact,
}

impl IconButtonKind {
    fn primary(self) -> bool {
        matches!(self, Self::Primary | Self::PrimaryCompact)
    }

    fn compact(self) -> bool {
        matches!(self, Self::PrimaryCompact | Self::SecondaryCompact)
    }
}

fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
    kind: IconButtonKind,
    badge: Option<ButtonBadge<'_>>,
) -> Response {
    let primary = kind.primary();
    let compact = kind.compact();
    let palette = active_palette(ui);
    let font = control_font();
    let text_color = if primary {
        if enabled {
            palette.on_accent()
        } else {
            palette.text_faint
        }
    } else if enabled {
        palette.text
    } else {
        palette.text_faint
    };
    let fill = if primary && enabled {
        palette.accent
    } else {
        palette.control()
    };
    let hover_fill = if primary && enabled {
        palette
            .accent
            .lerp_to_gamma(palette.on_accent(), if palette.dark { 0.14 } else { 0.10 })
    } else if primary {
        fill
    } else {
        palette.control_hover()
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, text_color);
    let icon_size = 14.0;
    let padding = 10.0;
    let gap = 6.0;
    let width = padding * 2.0
        + icon_size
        + if compact { 0.0 } else { gap + galley.size().x }
        + badge.map_or(0.0, |badge| BUTTON_BADGE_GAP + badge_width(ui, badge.text));
    let size = vec2(width, 28.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let hovered = enabled && (response.hovered() || response.has_focus());
    let fill = if hovered { hover_fill } else { fill };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + padding + icon_size / 2.0, rect.center().y),
        Vec2::splat(icon_size),
    );
    icons::paint(ui.painter(), icon_rect, icon, text_color);
    if !compact {
        ui.painter().galley(
            pos2(
                rect.left() + padding + icon_size + gap,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            text_color,
        );
    }
    if let Some(badge) = badge {
        paint_button_badge(ui, rect, padding, badge, primary, enabled);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response.on_hover_text(tooltip)
}
pub fn danger_button(ui: &mut egui::Ui, text: impl Into<String>) -> Response {
    let palette = active_palette(ui);
    filled_button(ui, text, palette.on_danger(), palette.danger)
}

pub fn chip(ui: &mut egui::Ui, text: &str, color: Color32) -> Response {
    chip_sized(ui, text, color, 11.0)
}

pub fn chip_sized(ui: &mut egui::Ui, text: &str, color: Color32, font_size: f32) -> Response {
    chip_impl(ui, text, color, font_size, Sense::hover())
}

/// A chip that responds to clicks, with hover highlighting.
pub fn chip_button_sized(
    ui: &mut egui::Ui,
    text: &str,
    color: Color32,
    font_size: f32,
) -> Response {
    chip_impl(ui, text, color, font_size, Sense::click())
}

fn chip_impl(
    ui: &mut egui::Ui,
    text: &str,
    color: Color32,
    font_size: f32,
    sense: Sense,
) -> Response {
    let font = FontId::new(font_size, medium_family());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let height = (font_size + 9.0).max(20.0);
    let size = vec2(galley.size().x + 14.0, height);
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let fill = if sense.senses_click() && (response.hovered() || response.has_focus()) {
        color.gamma_multiply(0.24)
    } else {
        color.gamma_multiply(0.14)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same((height / 2.0) as u8), fill);
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    if sense.senses_click() {
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    }
    response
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
/// Inner tab-bar rect plus the two arrow rects, which sit in the reserved
/// gutters outside the inner rect so they never cover a tab.
pub fn tab_arrow_rects(
    leaf: Rect,
    gutter: f32,
    right_inset: f32,
    arrow: f32,
    top: f32,
    height: f32,
) -> (Rect, Rect, Rect) {
    let inner = Rect::from_min_max(
        pos2(leaf.min.x + gutter, top),
        pos2(leaf.max.x - gutter - right_inset, top + height),
    );
    let offset = ((gutter - arrow) / 2.0).max(0.0);
    let left = Rect::from_min_size(pos2(leaf.min.x + offset, top), vec2(arrow, height));
    let right = Rect::from_min_size(
        pos2(leaf.max.x - gutter - right_inset + offset, top),
        vec2(arrow, height),
    );
    (inner, left, right)
}

#[cfg(test)]
fn strip_offset(content_width: f32, inner_width: f32, offset: f32) -> (f32, f32) {
    let max = (content_width - inner_width).max(0.0);
    (max, offset.clamp(0.0, max))
}

/// Whether any leaf tab bar in `dock` overflows and can fit the reserved
/// arrow gutters. Returns `None` until a leaf has been laid out at least once.
pub(crate) fn tab_wants_arrows<T>(
    ui: &egui::Ui,
    dock: &egui_dock::DockState<T>,
    spacing: f32,
    gutter: f32,
    right_inset: f32,
    mut include: impl FnMut(&[T]) -> bool,
    mut content_width: impl FnMut(&egui::Ui, &[T], f32) -> f32,
) -> Option<bool> {
    let mut seen = false;
    let mut wants = false;
    for node in dock.main_surface().iter() {
        let egui_dock::Node::Leaf(leaf) = node else {
            continue;
        };
        if leaf.tab_bar_hidden || leaf.rect.width() <= 0.0 || !include(&leaf.tabs) {
            continue;
        }
        seen = true;
        let content_width = content_width(ui, &leaf.tabs, spacing);
        let full_width = leaf.rect.width() - 12.0 - right_inset;
        let usable = leaf.rect.width() - 2.0 * gutter - right_inset;
        wants |= content_width > full_width + 0.5 && usable > 40.0;
    }
    seen.then_some(wants)
}

/// Paints the left/right overflow chevrons over the reserved gutters of every
/// visible leaf tab bar in `dock`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_tab_arrows<T>(
    ui: &mut egui::Ui,
    dock: &mut egui_dock::DockState<T>,
    style: &egui_dock::Style,
    reserve: bool,
    gutter: f32,
    right_inset: f32,
    id: impl Fn(usize) -> egui::Id,
    left_tooltip: &str,
    right_tooltip: &str,
    mut include: impl FnMut(&[T]) -> bool,
    mut content_width: impl FnMut(&egui::Ui, &[T], f32) -> f32,
) {
    let margin = style.tab_bar.inner_margin.left as f32;
    let spacing = style.tab.spacing;
    let bar_height = (style.tab_bar.height
        - style.tab_bar.inner_margin.top as f32
        - style.tab_bar.inner_margin.bottom as f32)
        .max(0.0);
    let bar_top = style.tab_bar.inner_margin.top as f32;
    let mut any_wants = false;

    for (position, node) in dock.main_surface_mut().iter_mut().enumerate() {
        let egui_dock::Node::Leaf(leaf) = node else {
            continue;
        };
        if leaf.tab_bar_hidden || leaf.rect.width() <= 0.0 || !include(&leaf.tabs) {
            continue;
        }
        let content_width = content_width(ui, &leaf.tabs, spacing);
        let full_width = (leaf.rect.width() - 12.0 - right_inset).max(0.0);
        let usable = leaf.rect.width() - 2.0 * gutter - right_inset;
        let wants = content_width > full_width + 0.5 && usable > 40.0;
        any_wants |= wants;
        if content_width <= full_width + 0.5 {
            leaf.scroll = 0.0;
            continue;
        }
        if !reserve || !wants {
            continue;
        }

        let (inner, left_rect, right_rect) = tab_arrow_rects(
            leaf.rect,
            margin,
            right_inset,
            TAB_SCROLL_ARROW_WIDTH,
            leaf.rect.min.y + bar_top,
            bar_height,
        );
        let available = inner.width().max(1.0);
        let overflow = (content_width - available).max(0.0);
        leaf.scroll = leaf.scroll.clamp(-overflow, 0.0);

        let arrow = TAB_SCROLL_ARROW_WIDTH;
        let step = (available * 0.8).max(arrow);
        let id = id(position);
        if tab_scroll_arrow(
            ui,
            id.with("left"),
            left_rect,
            Icon::ChevronLeft,
            left_tooltip,
            leaf.scroll < -0.5,
        )
        .clicked()
        {
            leaf.scroll = (leaf.scroll + step).min(0.0);
        }
        if tab_scroll_arrow(
            ui,
            id.with("right"),
            right_rect,
            Icon::ChevronRight,
            right_tooltip,
            leaf.scroll > -overflow + 0.5,
        )
        .clicked()
        {
            leaf.scroll = (leaf.scroll - step).max(-overflow);
        }
    }
    if reserve != any_wants {
        ui.ctx().request_repaint();
    }
}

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

pub fn centered_empty_state(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    title: &str,
    body: &str,
) {
    let palette = active_palette(ui);
    let rect = ui.available_rect_before_wrap();
    let title_font = FontId::new(14.0, semibold_family());
    let body_font = FontId::proportional(12.5);
    let title_height = ui.fonts_mut(|fonts| fonts.row_height(&title_font));
    let has_body = !body.is_empty();
    let body_height = if has_body {
        ui.fonts_mut(|fonts| fonts.row_height(&body_font))
    } else {
        0.0
    };
    let gap = if has_body { 4.0 } else { 0.0 };
    let content_height = title_height + gap + body_height;
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Center))
            .id_salt(id_salt),
    );
    child.add_space(((rect.height() - content_height) * 0.5).max(0.0));
    child.label(RichText::new(title).font(title_font).color(palette.text));
    if has_body {
        child.add_space(gap);
        child.label(
            RichText::new(body)
                .font(body_font)
                .color(palette.text_muted),
        );
    }
}

pub fn centered_loading_state(ui: &mut egui::Ui, id_salt: impl egui::AsIdSalt, label: &str) {
    let palette = active_palette(ui);
    let rect = ui.available_rect_before_wrap();
    let label_font = FontId::proportional(12.5);
    let label_height = ui.fonts_mut(|fonts| fonts.row_height(&label_font));
    let spinner_size = 16.0;
    let gap = 6.0;
    let content_height = spinner_size + gap + label_height;
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Center))
            .id_salt(id_salt),
    );
    child.add_space(((rect.height() - content_height) * 0.5).max(0.0));
    child.add(
        egui::Spinner::new()
            .size(spinner_size)
            .color(palette.text_muted),
    );
    child.add_space(gap);
    child.label(
        RichText::new(label)
            .font(label_font)
            .color(palette.text_muted),
    );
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

/// A compact centered empty state for side panels.
///
/// Returns true when the optional action button was clicked.
pub fn panel_empty_state(ui: &mut egui::Ui, title: &str, body: &str, action: Option<&str>) -> bool {
    let palette = active_palette(ui);
    let mut clicked = false;
    ui.add_space(20.0);
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new(title)
                .font(FontId::new(14.0, semibold_family()))
                .color(palette.text),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(body)
                .font(FontId::proportional(12.5))
                .color(palette.text_muted),
        );
        if let Some(action) = action {
            ui.add_space(10.0);
            if secondary_button(ui, action).clicked() {
                clicked = true;
            }
        }
    });
    clicked
}

pub fn toolbar_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
) -> Response {
    toolbar_button_impl(
        ui,
        icon,
        label,
        tooltip,
        enabled,
        ToolbarButtonOptions::default(),
    )
}

pub fn compact_toolbar_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
) -> Response {
    toolbar_button_impl(
        ui,
        icon,
        label,
        tooltip,
        enabled,
        ToolbarButtonOptions::compact(),
    )
}

pub fn toolbar_toggle_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
    selected: bool,
) -> Response {
    toolbar_button_impl(
        ui,
        icon,
        label,
        tooltip,
        enabled,
        ToolbarButtonOptions::selected(selected),
    )
}

pub fn compact_toolbar_toggle_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
    selected: bool,
) -> Response {
    toolbar_button_impl(
        ui,
        icon,
        label,
        tooltip,
        enabled,
        ToolbarButtonOptions::compact_selected(selected),
    )
}

pub fn toolbar_button_with_badge(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
    badge: Option<ButtonBadge<'_>>,
) -> Response {
    toolbar_button_impl(
        ui,
        icon,
        label,
        tooltip,
        enabled,
        ToolbarButtonOptions::with_badge(badge),
    )
}

pub fn compact_toolbar_button_with_badge(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
    badge: Option<ButtonBadge<'_>>,
) -> Response {
    toolbar_button_impl(
        ui,
        icon,
        label,
        tooltip,
        enabled,
        ToolbarButtonOptions::compact_with_badge(badge),
    )
}

/// Width of a labelled checkbox as laid out by `egui::Checkbox`.
pub fn checkbox_width(ui: &egui::Ui, label: &str) -> f32 {
    let box_side = ui.spacing().icon_width;
    let gap = ui.spacing().icon_spacing;
    box_side + gap + control_galley(ui, label).size().x
}

pub fn toolbar_button_width(ui: &egui::Ui, label: &str, compact: bool) -> f32 {
    toolbar_button_width_with_badge(ui, label, compact, None)
}

pub fn toolbar_button_width_with_badge(
    ui: &egui::Ui,
    label: &str,
    compact: bool,
    badge: Option<&str>,
) -> f32 {
    let base = 8.0 * 2.0 + 24.0;
    let width = if compact {
        base
    } else {
        base + 6.0 + control_galley(ui, label).size().x
    };
    width + badge.map_or(0.0, |text| BUTTON_BADGE_GAP + badge_width(ui, text))
}

fn control_galley(ui: &egui::Ui, label: &str) -> std::sync::Arc<egui::Galley> {
    let palette = active_palette(ui);
    let font = control_font();
    ui.painter()
        .layout_no_wrap(label.to_owned(), font, palette.text_muted)
}

#[derive(Default)]
struct ToolbarButtonOptions<'a> {
    compact: bool,
    selected: bool,
    badge: Option<ButtonBadge<'a>>,
}

impl<'a> ToolbarButtonOptions<'a> {
    fn compact() -> Self {
        Self {
            compact: true,
            selected: false,
            badge: None,
        }
    }

    fn selected(selected: bool) -> Self {
        Self {
            compact: false,
            selected,
            badge: None,
        }
    }

    fn compact_selected(selected: bool) -> Self {
        Self {
            compact: true,
            selected,
            badge: None,
        }
    }

    fn with_badge(badge: Option<ButtonBadge<'a>>) -> Self {
        Self {
            compact: false,
            selected: false,
            badge,
        }
    }

    fn compact_with_badge(badge: Option<ButtonBadge<'a>>) -> Self {
        Self {
            compact: true,
            selected: false,
            badge,
        }
    }
}

fn toolbar_button_impl(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
    options: ToolbarButtonOptions<'_>,
) -> Response {
    let ToolbarButtonOptions {
        compact,
        selected,
        badge,
    } = options;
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
    let width = padding * 2.0
        + icon_size
        + if compact { 0.0 } else { gap + galley.size().x }
        + badge.map_or(0.0, |badge| BUTTON_BADGE_GAP + badge_width(ui, badge.text));
    let size = vec2(width, 30.0);
    let (rect, response) = ui.allocate_exact_size(size, sense);

    let hovered = enabled && (response.hovered() || response.has_focus());
    if selected || hovered {
        let fill = if selected {
            palette.accent_soft()
        } else {
            palette.hover
        };
        ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    }
    let color = if !enabled {
        palette.text_faint
    } else if selected || hovered {
        palette.text
    } else {
        palette.text_muted
    };
    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + padding + icon_size / 2.0, rect.center().y),
        Vec2::splat(icon_size),
    );
    icons::paint(ui.painter(), icon_rect, icon, color);
    if !compact {
        ui.painter().galley(
            pos2(
                rect.left() + padding + icon_size + gap,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            color,
        );
    }
    if let Some(badge) = badge {
        paint_button_badge(ui, rect, padding, badge, false, enabled);
    }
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

/// Shared frame styling for the git, agent, and editor status bars.
pub fn status_bar_frame(palette: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(palette.canvas)
        .inner_margin(egui::Margin::symmetric(12, 2))
}

/// Shared content height for the git and agent status bars.
pub const STATUS_BAR_CONTENT_HEIGHT: f32 = 24.0;

/// Lay out status bar contents in a fixed-height, vertically centered row so
/// the git, agent, and editor status bars have identical geometry.
pub fn status_bar_row<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), STATUS_BAR_CONTENT_HEIGHT),
        Layout::left_to_right(Align::Center),
        add_contents,
    )
    .inner
}

/// Render a status message in the shared status-bar style.
pub fn status_message(ui: &mut egui::Ui, message: &StatusMessage) -> Response {
    let palette = active_palette(ui);
    let color = if message.is_error() {
        palette.danger
    } else {
        palette.text_muted
    };
    let label = egui::RichText::new(message.text())
        .font(FontId::new(
            crate::theme::STATUS_FONT_SIZE,
            crate::theme::monospace_family(),
        ))
        .color(color);
    let response = ui.add(egui::Label::new(label).truncate());
    if message.text().is_empty() {
        response
    } else {
        response.on_hover_text(message.text())
    }
}

pub fn palette(ui: &egui::Ui) -> &'static Palette {
    active_palette(ui)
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

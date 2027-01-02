use super::*;

/// Width of the reserved strips at both ends of the sidebar tab bar when the
/// panel tabs overflow. Arrows are drawn inside these strips, so they never
/// cover a tab.
pub const SIDEBAR_TAB_GUTTER: i8 = 30;
pub const SIDEBAR_TAB_SPACING: f32 = 4.0;
pub const REPO_TAB_SPACING: f32 = 4.0;
pub(crate) const TAB_HEIGHT: f32 = 32.0;
pub(crate) const TAB_CORNER_RADIUS: u8 = 6;

fn tab_colors(
    palette: &theme::Palette,
    inactive_bg: Color32,
    selected: bool,
    hovered: bool,
) -> (Color32, Color32) {
    let bg = if selected {
        palette.tab_selected()
    } else if hovered {
        palette.hover
    } else {
        inactive_bg
    };
    let text = if selected || hovered {
        palette.text
    } else {
        palette.text_muted
    };
    (bg, text)
}

const TAB_ICON_SIZE: f32 = 13.0;
const TAB_ICON_GAP: f32 = 5.0;
const TAB_LABEL_SIZE: f32 = 14.0;

/// Font shared by every tab label, matching the git repository dock tabs.
pub(crate) fn tab_font() -> egui::FontId {
    egui::FontId::new(TAB_LABEL_SIZE, egui::FontFamily::Proportional)
}

#[derive(Clone, Copy)]
pub(crate) enum TabIcon {
    Icon(Icon),
    Paint(fn(&egui::Painter, egui::Rect)),
    /// Session status mark: running, idle, or changes to merge.
    SessionStatus(crate::agent::SessionTabStatus),
}

impl TabIcon {
    fn paint(
        self,
        painter: &egui::Painter,
        rect: egui::Rect,
        color: Color32,
        palette: &theme::Palette,
    ) {
        match self {
            Self::Icon(icon) => crate::icons::paint(painter, rect, icon, color),
            Self::Paint(paint) => paint(painter, rect),
            Self::SessionStatus(status) => {
                crate::icons::paint_session_status(painter, rect, status, palette)
            }
        }
    }
}

fn tab_label_galley(ui: &egui::Ui, label: &str) -> std::sync::Arc<egui::Galley> {
    egui::WidgetText::from(label).into_galley(ui, None, f32::INFINITY, tab_font())
}

/// Width of a standalone tab button including its icon and padding.
pub(crate) fn tab_button_width(ui: &egui::Ui, label: &str) -> f32 {
    TAB_ICON_SIZE + TAB_ICON_GAP + tab_label_galley(ui, label).size().x + 16.0
}

/// A standalone tab button using the same visuals as the Git dock tabs.
pub(crate) fn tab_button(
    ui: &mut egui::Ui,
    icon: TabIcon,
    label: &str,
    selected: bool,
) -> egui::Response {
    let palette = *theme::active_palette(ui);
    let galley = tab_label_galley(ui, label);
    let content_width = TAB_ICON_SIZE + TAB_ICON_GAP + galley.size().x;
    let width = content_width + 16.0;
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, TAB_HEIGHT), egui::Sense::click());
    let hovered = response.hovered();
    let (bg_fill, text_color) = tab_colors(&palette, palette.canvas, selected, hovered);
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(TAB_CORNER_RADIUS), bg_fill);
    let content_left = rect.center().x - content_width / 2.0;
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(content_left + TAB_ICON_SIZE / 2.0, rect.center().y),
        egui::Vec2::splat(TAB_ICON_SIZE),
    );
    icon.paint(painter, icon_rect, text_color, &palette);
    let pos = egui::pos2(
        content_left + TAB_ICON_SIZE + TAB_ICON_GAP,
        rect.center().y - galley.size().y / 2.0,
    );
    painter.galley(pos, galley, text_color);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

const TAB_CLOSE_SLOT: f32 = 24.0;
const TAB_CLOSE_X_SIZE: f32 = 9.0;
const TAB_HORIZONTAL_PADDING: f32 = 8.0;
const TAB_BUSY_SLOT: f32 = 10.0;
pub(crate) const TITLE_TAB_HEIGHT: f32 = 30.0;

pub(crate) fn title_tab_width(ui: &egui::Ui, label: &str, busy: bool, closable: bool) -> f32 {
    let galley = tab_label_galley(ui, label);
    let content_width = TAB_ICON_SIZE + TAB_ICON_GAP + galley.size().x;
    let busy_slot = if busy { TAB_BUSY_SLOT } else { 0.0 };
    let close_slot = if closable { TAB_CLOSE_SLOT } else { 0.0 };
    TAB_HORIZONTAL_PADDING * 2.0 + content_width + busy_slot + close_slot
}

/// A draggable, closable tab sized for the window title bar.
///
/// Returns the tab response and whether its close affordance was clicked.
pub(crate) fn title_tab_button(
    ui: &mut egui::Ui,
    icon: TabIcon,
    label: &str,
    selected: bool,
    busy: bool,
    closable: bool,
    draggable: bool,
) -> (egui::Response, bool) {
    let palette = *theme::active_palette(ui);
    let galley = tab_label_galley(ui, label);
    let width = title_tab_width(ui, label, busy, closable);
    let sense = if draggable {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, TITLE_TAB_HEIGHT), sense);
    let hovered = response.hovered();
    let pointer = ui.input(|input| input.pointer.hover_pos());
    let close_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - TAB_CLOSE_SLOT / 2.0, rect.center().y),
        egui::Vec2::splat(TAB_CLOSE_SLOT),
    );
    let close_hovered = closable && hovered && pointer.is_some_and(|pos| close_rect.contains(pos));
    let (bg_fill, text_color) = tab_colors(&palette, palette.panel, selected, hovered);
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(TAB_CORNER_RADIUS), bg_fill);
    let content_left = rect.left() + TAB_HORIZONTAL_PADDING;
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(content_left + TAB_ICON_SIZE / 2.0, rect.center().y),
        egui::Vec2::splat(TAB_ICON_SIZE),
    );
    icon.paint(painter, icon_rect, text_color, &palette);
    let pos = egui::pos2(
        content_left + TAB_ICON_SIZE + TAB_ICON_GAP,
        rect.center().y - galley.size().y / 2.0,
    );
    painter.galley(pos, galley, text_color);
    if busy {
        let right = if closable {
            rect.right() - TAB_CLOSE_SLOT
        } else {
            rect.right() - TAB_HORIZONTAL_PADDING
        };
        painter.circle_filled(
            egui::pos2(right - TAB_BUSY_SLOT / 2.0, rect.center().y),
            3.0,
            palette.accent,
        );
    }
    if closable {
        if close_hovered {
            painter.rect_filled(
                close_rect,
                egui::CornerRadius {
                    nw: 0,
                    sw: 0,
                    ne: TAB_CORNER_RADIUS,
                    se: TAB_CORNER_RADIUS,
                },
                palette.tab_close_hover(),
            );
        }
        let close_color = if close_hovered {
            palette.text
        } else {
            palette.text_faint
        };
        let x_rect =
            egui::Rect::from_center_size(close_rect.center(), egui::Vec2::splat(TAB_CLOSE_X_SIZE));
        painter.line_segment(
            [x_rect.left_top(), x_rect.right_bottom()],
            Stroke::new(1.0, close_color),
        );
        painter.line_segment(
            [x_rect.right_top(), x_rect.left_bottom()],
            Stroke::new(1.0, close_color),
        );
    }
    let close_clicked = closable && response.clicked() && close_hovered;
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    (response, close_clicked)
}

/// Paint a floating copy of a title-bar tab while it is being dragged.
pub(crate) fn paint_title_tab_ghost(
    painter: &egui::Painter,
    rect: egui::Rect,
    icon: TabIcon,
    label: &str,
    palette: &theme::Palette,
) {
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(TAB_CORNER_RADIUS),
        palette.elevated,
    );
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(TAB_CORNER_RADIUS),
        Stroke::new(1.0, palette.accent),
        egui::StrokeKind::Inside,
    );
    let content_left = rect.left() + TAB_HORIZONTAL_PADDING;
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(content_left + TAB_ICON_SIZE / 2.0, rect.center().y),
        egui::Vec2::splat(TAB_ICON_SIZE),
    );
    icon.paint(painter, icon_rect, palette.text, palette);
    let galley = painter.layout_no_wrap(label.to_owned(), tab_font(), palette.text);
    painter.galley(
        egui::pos2(
            content_left + TAB_ICON_SIZE + TAB_ICON_GAP,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        palette.text,
    );
}

pub(crate) const DOCK_AREA_PADDING: i8 = 6;
pub(crate) const DOCK_TAB_BODY_MARGIN: i8 = 10;

struct DockStyleSpec {
    main_surface_rounding: u8,
    dock_area_padding: Option<Margin>,
    tab_bar_bg: Color32,
    tab_bar_height: f32,
    inner_margin: Margin,
    tab_bar_rounding: u8,
    inactive_bg: Color32,
    tab_spacing: f32,
    tab_body_margin: i8,
    tab_body_rounding: u8,
    tab_body_bg: Color32,
    add_button_colors: bool,
}

fn build_dock_style(ui: &eframe::egui::Ui, spec: DockStyleSpec) -> egui_dock::Style {
    let palette = theme::active_palette(ui);
    let mut style = egui_dock::Style::from_egui(ui.style().as_ref());
    style.main_surface_border_stroke = Stroke::NONE;
    style.main_surface_border_rounding = CornerRadius::same(spec.main_surface_rounding);
    style.dock_area_padding = spec.dock_area_padding;
    style.separator.width = 0.0;
    style.separator.color_idle = Color32::TRANSPARENT;
    style.separator.color_hovered = palette.accent;
    style.separator.color_dragged = palette.accent;

    style.tab_bar.bg_fill = spec.tab_bar_bg;
    style.tab_bar.height = spec.tab_bar_height;
    style.tab_bar.inner_margin = spec.inner_margin;
    style.tab_bar.corner_radius = CornerRadius::same(spec.tab_bar_rounding);
    style.tab_bar.hline_color = Color32::TRANSPARENT;
    style.tab_bar.show_scroll_bar_on_overflow = false;

    let (active_bg, active_text) = tab_colors(palette, spec.inactive_bg, true, false);
    let (inactive_bg, inactive_text) = tab_colors(palette, spec.inactive_bg, false, false);
    let (hovered_bg, hovered_text) = tab_colors(palette, spec.inactive_bg, false, true);
    let active = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(TAB_CORNER_RADIUS),
        bg_fill: active_bg,
        text_color: active_text,
    };
    let inactive = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(TAB_CORNER_RADIUS),
        bg_fill: inactive_bg,
        text_color: inactive_text,
    };
    let hovered = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(TAB_CORNER_RADIUS),
        bg_fill: hovered_bg,
        text_color: hovered_text,
    };
    style.tab.active = active.clone();
    style.tab.focused = active.clone();
    style.tab.active_with_kb_focus = active;
    style.tab.inactive = inactive.clone();
    style.tab.inactive_with_kb_focus = inactive;
    style.tab.hovered = hovered.clone();
    style.tab.focused_with_kb_focus = hovered;
    style.tab.spacing = spec.tab_spacing;
    style.tab.minimum_width = None;
    style.tab.hline_below_active_tab_name = false;
    style.tab.tab_body = egui_dock::TabBodyStyle {
        inner_margin: Margin::same(spec.tab_body_margin),
        stroke: Stroke::NONE,
        corner_radius: CornerRadius::same(spec.tab_body_rounding),
        bg_fill: spec.tab_body_bg,
        hidden_tab_bar_drag_height: Some(0.0),
    };
    style.buttons.show_tab_bar_size = 0.0;
    style.buttons.close_tab_color = palette.text_faint;
    style.buttons.close_tab_active_color = palette.text;
    style.buttons.close_tab_bg_fill = palette.tab_close_hover();
    if spec.add_button_colors {
        style.buttons.add_tab_color = palette.text_muted;
        style.buttons.add_tab_active_color = palette.text;
        style.buttons.add_tab_bg_fill = palette.hover;
        style.buttons.add_tab_border_color = Color32::TRANSPARENT;
    }
    style.overlay.selection_color = palette.accent_soft();
    style.overlay.button_color = palette.accent;
    style.overlay.button_border_stroke = Stroke::NONE;
    style
}

pub fn repo_dock_style(ui: &eframe::egui::Ui, reserve_tab_arrows: bool) -> egui_dock::Style {
    let palette = theme::active_palette(ui);
    let side_margin = if reserve_tab_arrows {
        SIDEBAR_TAB_GUTTER
    } else {
        8
    };
    build_dock_style(
        ui,
        DockStyleSpec {
            main_surface_rounding: 0,
            dock_area_padding: None,
            tab_bar_bg: palette.canvas,
            tab_bar_height: 34.0,
            inner_margin: Margin {
                left: side_margin,
                right: side_margin,
                top: 2,
                bottom: 0,
            },
            tab_bar_rounding: 0,
            inactive_bg: palette.canvas,
            tab_spacing: REPO_TAB_SPACING,
            tab_body_margin: 0,
            tab_body_rounding: 0,
            tab_body_bg: palette.canvas,
            add_button_colors: true,
        },
    )
}

pub fn dock_style(ui: &eframe::egui::Ui, reserve_tab_arrows: bool) -> egui_dock::Style {
    let palette = theme::active_palette(ui);
    let side_margin = if reserve_tab_arrows {
        SIDEBAR_TAB_GUTTER
    } else {
        6
    };
    build_dock_style(
        ui,
        DockStyleSpec {
            main_surface_rounding: 0,
            dock_area_padding: None,
            tab_bar_bg: palette.panel,
            tab_bar_height: 36.0,
            inner_margin: Margin {
                left: side_margin,
                right: side_margin,
                top: 3,
                bottom: 3,
            },
            tab_bar_rounding: 0,
            inactive_bg: palette.panel,
            tab_spacing: SIDEBAR_TAB_SPACING,
            tab_body_margin: DOCK_TAB_BODY_MARGIN,
            tab_body_rounding: 0,
            tab_body_bg: palette.panel,
            add_button_colors: false,
        },
    )
}

pub(super) fn hide_fixed_tab_bars(dock: &mut DockState<PanelKind>) {
    for node in dock.main_surface_mut().iter_mut() {
        if let egui_dock::Node::Leaf(leaf) = node
            && leaf.tabs.len() == 1
            && matches!(leaf.tabs[0], PanelKind::History | PanelKind::Terminal)
        {
            leaf.tab_bar_hidden = true;
        }
    }
}

pub fn default_dock() -> DockState<PanelKind> {
    let mut dock = DockState::new(vec![PanelKind::History]);
    dock.main_surface_mut().split_right(
        NodeIndex::root(),
        0.64,
        PanelKind::SIDEBAR_PANELS.to_vec(),
    );
    hide_fixed_tab_bars(&mut dock);
    dock
}

pub(super) fn add_terminal_panel(dock: &mut DockState<PanelKind>) {
    if dock.main_surface().find_tab(&PanelKind::Terminal).is_some() {
        return;
    }
    dock.main_surface_mut()
        .split_below(NodeIndex::root(), 0.7, vec![PanelKind::Terminal]);
    hide_fixed_tab_bars(dock);
}

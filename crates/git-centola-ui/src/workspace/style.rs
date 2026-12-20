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

/// A standalone tab button using the same visuals as the Git dock tabs.
pub(crate) fn tab_button(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let palette = *theme::active_palette(ui);
    let galley = egui::WidgetText::from(label).into_galley(
        ui,
        None,
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let width = galley.size().x + 16.0;
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, TAB_HEIGHT), egui::Sense::click());
    let hovered = response.hovered();
    let (bg_fill, text_color) = tab_colors(&palette, palette.canvas, selected, hovered);
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(TAB_CORNER_RADIUS), bg_fill);
    let pos = egui::Align2::CENTER_CENTER.pos_in_rect(&rect.shrink2(egui::vec2(8.0, 0.0)))
        - galley.size() / 2.0;
    painter.galley(pos, galley, text_color);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, selected, label)
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

struct DockStyleSpec {
    main_surface_rounding: u8,
    dock_area_padding: Option<i8>,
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
    style.dock_area_padding = spec.dock_area_padding.map(Margin::same);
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

    let (active_bg, active_text) = tab_colors(&palette, spec.inactive_bg, true, false);
    let (inactive_bg, inactive_text) = tab_colors(&palette, spec.inactive_bg, false, false);
    let (hovered_bg, hovered_text) = tab_colors(&palette, spec.inactive_bg, false, true);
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
            main_surface_rounding: 8,
            dock_area_padding: Some(6),
            tab_bar_bg: palette.panel,
            tab_bar_height: 36.0,
            inner_margin: Margin {
                left: side_margin,
                right: side_margin,
                top: 3,
                bottom: 3,
            },
            tab_bar_rounding: 8,
            inactive_bg: palette.panel,
            tab_spacing: SIDEBAR_TAB_SPACING,
            tab_body_margin: 10,
            tab_body_rounding: 8,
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

use super::*;

/// Width of the reserved strips at both ends of the sidebar tab bar when the
/// panel tabs overflow. Arrows are drawn inside these strips, so they never
/// cover a tab.
pub const SIDEBAR_TAB_GUTTER: i8 = 30;
pub const SIDEBAR_TAB_SPACING: f32 = 4.0;
pub const REPO_TAB_SPACING: f32 = 4.0;

pub fn repo_dock_style(ui: &eframe::egui::Ui, reserve_tab_arrows: bool) -> egui_dock::Style {
    let palette = theme::active_palette(ui);
    let mut style = egui_dock::Style::from_egui(ui.style().as_ref());
    style.main_surface_border_stroke = Stroke::NONE;
    style.main_surface_border_rounding = CornerRadius::same(0);
    style.dock_area_padding = None;
    style.separator.width = 0.0;
    style.separator.color_idle = Color32::TRANSPARENT;
    style.separator.color_hovered = palette.accent;
    style.separator.color_dragged = palette.accent;

    style.tab_bar.bg_fill = palette.canvas;
    style.tab_bar.height = 34.0;
    let side_margin = if reserve_tab_arrows {
        SIDEBAR_TAB_GUTTER
    } else {
        8
    };
    style.tab_bar.inner_margin = Margin {
        left: side_margin,
        right: side_margin,
        top: 2,
        bottom: 0,
    };
    style.tab_bar.corner_radius = CornerRadius::same(0);
    style.tab_bar.hline_color = Color32::TRANSPARENT;
    style.tab_bar.show_scroll_bar_on_overflow = false;

    let active = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(6),
        bg_fill: palette.tab_selected(),
        text_color: palette.text,
    };
    let inactive = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(6),
        bg_fill: palette.canvas,
        text_color: palette.text_muted,
    };
    let hovered = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(6),
        bg_fill: palette.hover,
        text_color: palette.text,
    };
    style.tab.active = active.clone();
    style.tab.focused = active.clone();
    style.tab.active_with_kb_focus = active;
    style.tab.inactive = inactive.clone();
    style.tab.inactive_with_kb_focus = inactive;
    style.tab.hovered = hovered.clone();
    style.tab.focused_with_kb_focus = hovered;
    style.tab.spacing = REPO_TAB_SPACING;
    style.tab.minimum_width = None;
    style.tab.hline_below_active_tab_name = false;
    style.tab.tab_body = egui_dock::TabBodyStyle {
        inner_margin: Margin::same(0),
        stroke: Stroke::NONE,
        corner_radius: CornerRadius::same(0),
        bg_fill: palette.canvas,
        hidden_tab_bar_drag_height: Some(0.0),
    };
    style.buttons.show_tab_bar_size = 0.0;
    style.buttons.close_tab_color = palette.text_faint;
    style.buttons.close_tab_active_color = palette.text;
    style.buttons.close_tab_bg_fill = palette.tab_close_hover();
    style.buttons.add_tab_color = palette.text_muted;
    style.buttons.add_tab_active_color = palette.text;
    style.buttons.add_tab_bg_fill = palette.hover;
    style.buttons.add_tab_border_color = Color32::TRANSPARENT;
    style.overlay.selection_color = palette.accent_soft();
    style.overlay.button_color = palette.accent;
    style.overlay.button_border_stroke = Stroke::NONE;
    style
}

pub fn dock_style(ui: &eframe::egui::Ui, reserve_tab_arrows: bool) -> egui_dock::Style {
    let palette = theme::active_palette(ui);
    let mut style = egui_dock::Style::from_egui(ui.style().as_ref());
    style.main_surface_border_stroke = Stroke::NONE;
    style.main_surface_border_rounding = CornerRadius::same(8);
    style.dock_area_padding = Some(Margin::same(6));
    style.separator.width = 0.0;
    style.separator.color_idle = Color32::TRANSPARENT;
    style.separator.color_hovered = palette.accent;
    style.separator.color_dragged = palette.accent;

    style.tab_bar.bg_fill = palette.panel;
    style.tab_bar.height = 36.0;
    let side_margin = if reserve_tab_arrows {
        SIDEBAR_TAB_GUTTER
    } else {
        6
    };
    style.tab_bar.inner_margin = Margin {
        left: side_margin,
        right: side_margin,
        top: 3,
        bottom: 3,
    };
    style.tab_bar.corner_radius = CornerRadius::same(8);
    style.tab_bar.hline_color = Color32::TRANSPARENT;
    style.tab_bar.show_scroll_bar_on_overflow = false;

    let active = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(6),
        bg_fill: palette.tab_selected(),
        text_color: palette.text,
    };
    let inactive = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(6),
        bg_fill: palette.panel,
        text_color: palette.text_muted,
    };
    let hovered = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(6),
        bg_fill: palette.hover,
        text_color: palette.text,
    };
    style.tab.active = active.clone();
    style.tab.focused = active.clone();
    style.tab.active_with_kb_focus = active;
    style.tab.inactive = inactive.clone();
    style.tab.inactive_with_kb_focus = inactive;
    style.tab.hovered = hovered.clone();
    style.tab.focused_with_kb_focus = hovered;
    style.tab.spacing = SIDEBAR_TAB_SPACING;
    style.tab.minimum_width = None;
    style.tab.hline_below_active_tab_name = false;
    style.tab.tab_body = egui_dock::TabBodyStyle {
        inner_margin: Margin::same(10),
        stroke: Stroke::NONE,
        corner_radius: CornerRadius::same(8),
        bg_fill: palette.panel,
        hidden_tab_bar_drag_height: Some(0.0),
    };
    style.buttons.show_tab_bar_size = 0.0;

    style.buttons.close_tab_color = palette.text_faint;
    style.buttons.close_tab_active_color = palette.text;
    style.buttons.close_tab_bg_fill = palette.tab_close_hover();
    style.overlay.selection_color = palette.accent_soft();
    style.overlay.button_color = palette.accent;
    style.overlay.button_border_stroke = Stroke::NONE;
    style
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

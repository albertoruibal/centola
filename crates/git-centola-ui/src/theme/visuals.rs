use super::*;

pub fn visuals_for(theme: Theme, system_dark: bool) -> Visuals {
    visuals_from(palette(theme, system_dark))
}

pub fn visuals(dark: bool) -> Visuals {
    visuals_from(if dark { &DARK } else { &LIGHT })
}

pub fn visuals_from(palette: &Palette) -> Visuals {
    let mut visuals = if palette.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.dark_mode = palette.dark;
    visuals.panel_fill = palette.canvas;
    visuals.window_fill = palette.overlay;
    visuals.window_stroke = Stroke::NONE;
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 4,
        color: palette.shadow(),
    };
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 2,
        color: palette.shadow(),
    };
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.extreme_bg_color = palette.canvas;
    // Text fields sit on the dialog surface (`overlay`), which equals `elevated`
    // in many palettes, so use the control fill to keep them visible.
    visuals.text_edit_bg_color = Some(palette.control());
    visuals.faint_bg_color = palette.elevated;
    visuals.code.bg_color = palette.elevated;
    visuals.code.stroke = Stroke::NONE;
    visuals.code.corner_radius = CornerRadius::same(5);
    visuals.selection.bg_fill = palette.accent_soft();
    // Selected widgets (selectable labels, buttons) take their text color from
    // `selection.stroke`, so it must be visible against `selection.bg_fill`.
    visuals.selection.stroke = Stroke::new(1.0, palette.text);
    visuals.hyperlink_color = palette.accent;
    visuals.warn_fg_color = palette.warning;
    visuals.error_fg_color = palette.danger;
    visuals.weak_text_color = Some(palette.text_muted);
    visuals.widgets = widget_visuals(palette);
    visuals
}

pub(super) fn widget_visuals(palette: &Palette) -> Widgets {
    let corner = CornerRadius::same(6);
    Widgets {
        noninteractive: WidgetVisuals {
            bg_fill: palette.panel,
            weak_bg_fill: palette.panel,
            bg_stroke: Stroke::NONE,
            corner_radius: corner,
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
        inactive: WidgetVisuals {
            bg_fill: palette.control(),
            weak_bg_fill: palette.control(),
            bg_stroke: Stroke::NONE,
            corner_radius: corner,
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
        hovered: WidgetVisuals {
            bg_fill: palette.control_hover(),
            weak_bg_fill: palette.control_hover(),
            bg_stroke: Stroke::NONE,
            corner_radius: corner,
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
        active: WidgetVisuals {
            bg_fill: palette.accent_soft(),
            weak_bg_fill: palette.accent_soft(),
            bg_stroke: Stroke::NONE,
            corner_radius: corner,
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
        open: WidgetVisuals {
            bg_fill: palette.elevated,
            weak_bg_fill: palette.elevated,
            bg_stroke: Stroke::NONE,
            corner_radius: corner,
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
    }
}

pub fn text_styles() -> BTreeMap<TextStyle, FontId> {
    [
        (TextStyle::Small, FontId::proportional(11.5)),
        (TextStyle::Body, FontId::proportional(13.0)),
        (TextStyle::Button, FontId::new(13.0, medium_family())),
        (TextStyle::Heading, FontId::new(18.0, semibold_family())),
        (TextStyle::Monospace, FontId::monospace(12.5)),
    ]
    .into_iter()
    .collect()
}

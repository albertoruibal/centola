use super::*;

fn all_palettes() -> [Palette; 16] {
    [
        DARK,
        LIGHT,
        MIDNIGHT,
        DRACULA,
        NORD,
        GRUVBOX,
        SOLARIZED,
        PHOSPHOR,
        TOKYO_NIGHT,
        CATPPUCCIN,
        ONE_DARK,
        MONOKAI,
        ROSE_PINE,
        EVERFOREST,
        SYNTHWAVE,
        AYU_DARK,
    ]
}

#[test]
fn maps_explicit_themes() {
    assert!(!visuals_for(Theme::Light, true).dark_mode);
    assert!(visuals_for(Theme::Dark, false).dark_mode);
    assert!(visuals_for(Theme::Midnight, false).dark_mode);
    assert!(visuals_for(Theme::Dracula, false).dark_mode);
    assert!(visuals_for(Theme::Nord, false).dark_mode);
    assert!(visuals_for(Theme::Gruvbox, false).dark_mode);
    assert!(visuals_for(Theme::Solarized, false).dark_mode);
    assert!(visuals_for(Theme::Phosphor, false).dark_mode);
    assert!(visuals_for(Theme::TokyoNight, false).dark_mode);
    assert!(visuals_for(Theme::Catppuccin, false).dark_mode);
    assert!(visuals_for(Theme::OneDark, false).dark_mode);
    assert!(visuals_for(Theme::Monokai, false).dark_mode);
    assert!(visuals_for(Theme::RosePine, false).dark_mode);
    assert!(visuals_for(Theme::Everforest, false).dark_mode);
    assert!(visuals_for(Theme::Synthwave, false).dark_mode);
    assert!(visuals_for(Theme::AyuDark, false).dark_mode);
}

#[test]
fn follows_system_theme() {
    assert!(!visuals_for(Theme::System, false).dark_mode);
    assert!(visuals_for(Theme::System, true).dark_mode);
}

#[test]
fn text_styles_are_scaled_for_readability() {
    let styles = text_styles();
    assert!(styles[&TextStyle::Body].size > styles[&TextStyle::Small].size);
    assert!(styles[&TextStyle::Heading].size > styles[&TextStyle::Body].size);
    assert_eq!(styles[&TextStyle::Monospace].family, FontFamily::Monospace);
    assert_eq!(styles[&TextStyle::Heading].family, semibold_family());
}

#[test]
fn conversation_typography_reads_larger_than_the_chrome() {
    let body = conversation_body_font();
    assert_eq!(body.size, CONVERSATION_FONT_SIZE);
    assert_eq!(body.family, FontFamily::Proportional);
    assert!(body.size > text_styles()[&TextStyle::Body].size);

    let label = conversation_label_font();
    assert_eq!(label.family, medium_family());
    assert!(label.size < body.size);

    // Prose gets explicit leading beyond the font's natural row height.
    egui::__run_test_ui(|ui| {
        let natural = ui.ctx().fonts_mut(|fonts| fonts.row_height(&body));
        let leading = conversation_line_height(ui, &body);
        assert!(
            leading > natural,
            "expected leading above {natural}, got {leading}"
        );
    });
}

#[test]
fn settings_lists_every_curated_theme() {
    let listed: Vec<Theme> = THEMES.iter().map(|(theme, _, _)| *theme).collect();
    assert_eq!(listed, Theme::ALL.to_vec());
}

#[test]
fn curated_themes_have_distinct_accents() {
    let accents: std::collections::BTreeSet<_> = all_palettes()
        .iter()
        .map(|palette| (palette.accent.r(), palette.accent.g(), palette.accent.b()))
        .collect();
    assert_eq!(accents.len(), all_palettes().len());
}

#[test]
fn every_palette_keeps_text_readable() {
    for palette in all_palettes() {
        let contrast = contrast_ratio(palette.text, palette.canvas);
        assert!(
            contrast >= 7.0,
            "text/canvas contrast {contrast} too low for {:?}",
            palette
        );
        let muted = contrast_ratio(palette.text_muted, palette.panel);
        assert!(
            muted >= 4.0,
            "muted text contrast {muted} too low for {:?}",
            palette
        );
        for surface in [palette.canvas, palette.panel] {
            let faint = contrast_ratio(palette.text_faint, surface);
            assert!(
                faint >= 4.5,
                "faint text contrast {faint} too low against {surface:?} for {:?}",
                palette
            );
        }
    }
}

#[test]
fn selected_text_stays_readable_in_every_palette() {
    for palette in all_palettes() {
        let visuals = visuals_from(&palette);
        assert_ne!(visuals.selection.stroke.color, Color32::TRANSPARENT);
        let background = over(palette.accent_soft(), palette.panel);
        let contrast = contrast_ratio(visuals.selection.stroke.color, background);
        assert!(
            contrast >= 4.5,
            "selected text contrast {contrast} too low for {:?}",
            palette
        );
    }
}

fn over(top: Color32, bottom: Color32) -> Color32 {
    let alpha = f32::from(top.a()) / 255.0;
    let blend = |top: u8, bottom: u8| {
        (f32::from(top) * alpha + f32::from(bottom) * (1.0 - alpha)).round() as u8
    };
    Color32::from_rgb(
        blend(top.r(), bottom.r()),
        blend(top.g(), bottom.g()),
        blend(top.b(), bottom.b()),
    )
}

#[test]
fn every_palette_distinguishes_surfaces() {
    for palette in all_palettes() {
        assert_ne!(palette.canvas, palette.panel);
        assert_ne!(palette.panel, palette.elevated);
        assert_ne!(palette.border, palette.panel);
    }
}

#[test]
fn borders_stay_subtle_but_visible_in_every_palette() {
    for palette in all_palettes() {
        let contrast = contrast_ratio(palette.border, palette.panel);
        assert!(
            (1.05..=1.25).contains(&contrast),
            "border/panel contrast {contrast} is not subtle for {palette:?}"
        );
    }
}

#[test]
fn idle_controls_stand_out_from_every_surface() {
    for palette in all_palettes() {
        let widgets = visuals_from(&palette).widgets;
        let idle = widgets.inactive.weak_bg_fill;
        let hovered = widgets.hovered.weak_bg_fill;
        assert_ne!(idle, Color32::TRANSPARENT);
        assert_ne!(idle, hovered);
        for surface in [palette.canvas, palette.panel, palette.overlay] {
            let contrast = contrast_ratio(idle, surface);
            assert!(
                contrast >= 1.2,
                "idle control contrast {contrast} too low against {surface:?} for {palette:?}"
            );
        }
    }
}

#[test]
fn text_fields_stand_out_from_every_surface() {
    for palette in all_palettes() {
        let field = visuals_from(&palette).text_edit_bg_color();
        assert_ne!(field, Color32::TRANSPARENT);
        for surface in [
            palette.canvas,
            palette.panel,
            palette.elevated,
            palette.overlay,
        ] {
            let contrast = contrast_ratio(field, surface);
            assert!(
                contrast >= 1.2,
                "text field contrast {contrast} too low against {surface:?} for {palette:?}"
            );
        }
    }
}

#[test]
fn selected_tabs_stand_out_from_every_surface() {
    for palette in all_palettes() {
        let tab = palette.tab_selected();
        for surface in [
            palette.canvas,
            palette.panel,
            palette.elevated,
            palette.overlay,
        ] {
            let contrast = contrast_ratio(tab, surface);
            assert!(
                contrast >= 1.2,
                "selected tab contrast {contrast} too low against {surface:?} for {palette:?}"
            );
        }
    }
}

#[test]
fn tab_close_hover_is_a_translucent_overlay() {
    for palette in all_palettes() {
        let fill = palette.tab_close_hover();
        assert!(
            fill.a() < 255,
            "tab close hover should tint the tab, not paint over it, for {palette:?}"
        );
    }
}

#[test]
fn conversation_palette_derives_distinct_semantic_colors_from_every_theme() {
    for palette in all_palettes() {
        let conversation = palette.conversation();
        assert_eq!(conversation.user_role, palette.accent, "{palette:?}");
        assert_eq!(conversation.tool_name, palette.accent, "{palette:?}");
        assert_eq!(conversation.agent_role, palette.text_muted, "{palette:?}");
        assert_eq!(conversation.todo_done, palette.success, "{palette:?}");
        assert_eq!(
            conversation.todo_in_progress, palette.warning,
            "{palette:?}"
        );
        assert_eq!(conversation.diff_add_text, palette.success, "{palette:?}");
        assert_eq!(conversation.diff_del_text, palette.danger, "{palette:?}");
        assert_ne!(conversation.user_role, conversation.agent_role);
        assert_ne!(conversation.todo_pending, conversation.todo_in_progress);
        assert_ne!(conversation.diff_add_text, conversation.diff_del_text);
        assert_ne!(conversation.status_running, conversation.status_changes);
        assert!(conversation.user_bubble_fill.a() < 255, "{palette:?}");
        assert!(conversation.diff_add_fill.a() < 255, "{palette:?}");
        assert!(conversation.status_running_halo.a() < 255, "{palette:?}");
    }
}

#[test]
fn conversation_text_stays_readable_on_its_tinted_surfaces() {
    for palette in all_palettes() {
        let conversation = palette.conversation();
        let bubble = over(conversation.user_bubble_fill, palette.canvas);
        let bubble_text = contrast_ratio(palette.text, bubble);
        assert!(
            bubble_text >= 4.5,
            "bubble text {bubble_text} for {palette:?}"
        );
        let question = over(conversation.question_fill, palette.canvas);
        let label = contrast_ratio(conversation.question_label, question);
        assert!(label >= 4.5, "question label {label} for {palette:?}");
        let description = contrast_ratio(conversation.question_description, question);
        assert!(
            description >= 3.0,
            "question description {description} for {palette:?}"
        );
        let added = over(conversation.diff_add_fill, palette.panel);
        let removed = over(conversation.diff_del_fill, palette.panel);
        assert!(
            contrast_ratio(palette.text, added) >= 4.5,
            "added-line text contrast for {palette:?}"
        );
        assert!(
            contrast_ratio(palette.text, removed) >= 4.5,
            "removed-line text contrast for {palette:?}"
        );
    }
}

fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let la = luminance(a);
    let lb = luminance(b);
    let (light, dark) = if la > lb { (la, lb) } else { (lb, la) };
    (light + 0.05) / (dark + 0.05)
}

fn luminance(color: Color32) -> f32 {
    let channel = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
}

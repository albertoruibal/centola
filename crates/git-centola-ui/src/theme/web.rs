use super::*;

/// Resolve the active desktop palette into the plain color model the coder
/// web server can serve as `/theme.css`.
///
/// Kept in one place so the browser and the desktop conversation use exactly
/// the same tokens.
pub(crate) fn web_theme(palette: &Palette) -> git_centola_web::ThemePalette {
    let conversation = palette.conversation();
    let color = |value: Color32| {
        let [r, g, b, a] = value.to_srgba_unmultiplied();
        git_centola_web::CssColor::rgba(r, g, b, a)
    };
    git_centola_web::ThemePalette {
        dark: palette.dark,
        canvas: color(palette.canvas),
        panel: color(palette.panel),
        elevated: color(palette.elevated),
        overlay: color(palette.overlay),
        hover: color(palette.hover),
        border: color(palette.border),
        border_strong: color(palette.border_strong),
        text: color(palette.text),
        text_muted: color(palette.text_muted),
        text_faint: color(palette.text_faint),
        accent: color(palette.accent),
        control: color(palette.control()),
        on_accent: color(palette.on_accent()),
        success: color(palette.success),
        warning: color(palette.warning),
        danger: color(palette.danger),
        shadow: color(palette.shadow()),
        scrim: color(if palette.dark {
            palette.tint(Color32::BLACK, 0.60)
        } else {
            palette.tint(Color32::from_rgb(20, 32, 48), 0.45)
        }),
        body_text: color(conversation.body_text),
        user_bubble_fill: color(conversation.user_bubble_fill),
        user_bubble_stroke: color(conversation.user_bubble_stroke),
        user_role: color(conversation.user_role),
        agent_role: color(conversation.agent_role),
        question_role: color(conversation.question_role),
        question_fill: color(conversation.question_fill),
        question_stroke: color(conversation.question_stroke),
        question_option_fill: color(conversation.question_option_fill),
        question_option_hover: color(conversation.question_option_hover),
        question_option_stroke: color(conversation.question_option_stroke),
        question_option_hover_stroke: color(conversation.question_option_hover_stroke),
        question_label: color(conversation.question_label),
        question_description: color(conversation.question_description),
        tool_header: color(conversation.tool_header),
        tool_divider: color(conversation.tool_divider),
        tool_name: color(conversation.tool_name),
        tool_arg: color(conversation.tool_arg),
        todo_pending: color(conversation.todo_pending),
        todo_in_progress: color(conversation.todo_in_progress),
        todo_done: color(conversation.todo_done),
        todo_text: color(conversation.todo_text),
        status_question: color(conversation.status_question),
        status_question_text: color(conversation.status_question_text),
        status_running: color(conversation.status_running),
        status_running_halo: color(conversation.status_running_halo),
        status_changes: color(conversation.status_changes),
        status_idle: color(conversation.status_idle),
        link: color(conversation.link),
        code_fill: color(conversation.code_fill),
        code_inline_fill: color(conversation.code_inline_fill),
        table_header_fill: color(conversation.table_header_fill),
        quote_stroke: color(conversation.quote_stroke),
        marker: color(conversation.marker),
        diff_add_text: color(conversation.diff_add_text),
        diff_add_fill: color(conversation.diff_add_fill),
        diff_add_word: color(conversation.diff_add_word),
        diff_del_text: color(conversation.diff_del_text),
        diff_del_fill: color(conversation.diff_del_fill),
        diff_del_word: color(conversation.diff_del_word),
        diff_hunk_text: color(conversation.diff_hunk_text),
        diff_hunk_fill: color(conversation.diff_hunk_fill),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_theme_matches_the_desktop_palette() {
        let palette = &DARK;
        let web = web_theme(palette);
        let conversation = palette.conversation();
        assert_eq!(web.dark, palette.dark);
        assert_eq!(
            web.canvas,
            git_centola_web::CssColor::rgba(
                palette.canvas.to_srgba_unmultiplied()[0],
                palette.canvas.to_srgba_unmultiplied()[1],
                palette.canvas.to_srgba_unmultiplied()[2],
                palette.canvas.to_srgba_unmultiplied()[3]
            )
        );
        assert_eq!(
            web.user_bubble_fill,
            git_centola_web::CssColor::rgba(
                conversation.user_bubble_fill.to_srgba_unmultiplied()[0],
                conversation.user_bubble_fill.to_srgba_unmultiplied()[1],
                conversation.user_bubble_fill.to_srgba_unmultiplied()[2],
                conversation.user_bubble_fill.to_srgba_unmultiplied()[3]
            )
        );
        assert_eq!(
            web.status_running_halo.a,
            conversation.status_running_halo.a()
        );
    }

    #[test]
    fn every_theme_resolves_a_complete_web_palette() {
        for theme in [
            Theme::Light,
            Theme::Dark,
            Theme::Midnight,
            Theme::Dracula,
            Theme::Nord,
            Theme::Gruvbox,
            Theme::Solarized,
            Theme::Phosphor,
            Theme::TokyoNight,
            Theme::Catppuccin,
            Theme::OneDark,
            Theme::Monokai,
            Theme::RosePine,
            Theme::Everforest,
            Theme::Synthwave,
            Theme::AyuDark,
        ] {
            let web = web_theme(palette(theme, false));
            assert_ne!(web.canvas, web.panel, "{theme:?}");
            assert_ne!(web.user_role, web.agent_role, "{theme:?}");
            assert_ne!(web.diff_add_text, web.diff_del_text, "{theme:?}");
            assert!(web.diff_add_fill.a < 255, "{theme:?}");
        }
    }
}

//! Resolved theme colors pushed from the desktop host into the coder web UI.
//!
//! The web crate cannot depend on the desktop UI crate, so the desktop
//! converts its active [`Palette`](https://docs.rs/egui) into this plain
//! color model and hands it to [`WebServer::set_theme_palette`]. The server
//! serves it as `/theme.css` so the browser only uses same-origin stylesheets
//! (inline variables would violate the Content Security Policy).

/// An sRGB color with straight (unmultiplied) alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CssColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl CssColor {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn gamma_multiply(self, factor: f32) -> Self {
        Self {
            r: (f32::from(self.r) * factor).round().clamp(0.0, 255.0) as u8,
            g: (f32::from(self.g) * factor).round().clamp(0.0, 255.0) as u8,
            b: (f32::from(self.b) * factor).round().clamp(0.0, 255.0) as u8,
            a: self.a,
        }
    }

    pub fn lerp_to(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
        Self {
            r: mix(self.r, other.r),
            g: mix(self.g, other.g),
            b: mix(self.b, other.b),
            a: mix(self.a, other.a),
        }
    }

    /// Translucent version of an opaque color.
    pub fn tint(self, alpha: f32) -> Self {
        Self {
            a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
            ..self
        }
    }

    /// The CSS value: `#rrggbb` when opaque, `rgba(r, g, b, a)` otherwise.
    pub fn css(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!(
                "rgba({}, {}, {}, {:.3})",
                self.r,
                self.g,
                self.b,
                f32::from(self.a) / 255.0
            )
        }
    }
}

/// Resolved colors for every surface and coder conversation element.
///
/// The field names mirror the desktop side's palette conversion so the two
/// stay in step; `theme_parity` tests in the desktop crate compare them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ThemePalette {
    pub dark: bool,
    // Base surfaces and text.
    pub canvas: CssColor,
    pub panel: CssColor,
    pub elevated: CssColor,
    pub overlay: CssColor,
    pub hover: CssColor,
    pub border: CssColor,
    pub border_strong: CssColor,
    pub text: CssColor,
    pub text_muted: CssColor,
    pub text_faint: CssColor,
    pub accent: CssColor,
    pub control: CssColor,
    pub on_accent: CssColor,
    pub success: CssColor,
    pub warning: CssColor,
    pub danger: CssColor,
    pub shadow: CssColor,
    pub scrim: CssColor,
    // Conversation semantics.
    pub body_text: CssColor,
    pub user_bubble_fill: CssColor,
    pub user_bubble_stroke: CssColor,
    pub user_role: CssColor,
    pub agent_role: CssColor,
    pub question_role: CssColor,
    pub question_fill: CssColor,
    pub question_stroke: CssColor,
    pub question_option_fill: CssColor,
    pub question_option_hover: CssColor,
    pub question_option_stroke: CssColor,
    pub question_option_hover_stroke: CssColor,
    pub question_label: CssColor,
    pub question_description: CssColor,
    pub tool_header: CssColor,
    pub tool_divider: CssColor,
    pub tool_name: CssColor,
    pub tool_arg: CssColor,
    pub todo_pending: CssColor,
    pub todo_in_progress: CssColor,
    pub todo_done: CssColor,
    pub todo_text: CssColor,
    pub status_question: CssColor,
    pub status_question_text: CssColor,
    pub status_running: CssColor,
    pub status_running_halo: CssColor,
    pub status_changes: CssColor,
    pub status_idle: CssColor,
    pub link: CssColor,
    pub code_fill: CssColor,
    pub code_inline_fill: CssColor,
    pub table_header_fill: CssColor,
    pub quote_stroke: CssColor,
    pub marker: CssColor,
    pub diff_add_text: CssColor,
    pub diff_add_fill: CssColor,
    pub diff_add_word: CssColor,
    pub diff_del_text: CssColor,
    pub diff_del_fill: CssColor,
    pub diff_del_word: CssColor,
    pub diff_hunk_text: CssColor,
    pub diff_hunk_fill: CssColor,
}

impl Default for ThemePalette {
    fn default() -> Self {
        // The standalone dark look the web UI had before the desktop pushed a
        // palette. Keeps the login page and a detached server legible.
        let canvas = CssColor::rgb(9, 9, 11);
        let panel = CssColor::rgb(17, 17, 19);
        let elevated = CssColor::rgb(24, 24, 27);
        let overlay = CssColor::rgb(24, 24, 27);
        let hover = CssColor::rgb(31, 31, 35);
        let border = CssColor::rgb(39, 39, 42);
        let border_strong = CssColor::rgb(63, 63, 70);
        let text = CssColor::rgb(244, 244, 245);
        let text_muted = CssColor::rgb(161, 161, 170);
        let text_faint = CssColor::rgb(113, 113, 122);
        let accent = CssColor::rgb(244, 244, 245);
        let accent_color = CssColor::rgb(59, 130, 246);
        let on_accent = CssColor::rgb(9, 9, 11);
        let success = CssColor::rgb(74, 222, 128);
        let warning = CssColor::rgb(251, 191, 36);
        let danger = CssColor::rgb(248, 113, 113);
        Self {
            dark: true,
            canvas,
            panel,
            elevated,
            overlay,
            hover,
            border,
            border_strong,
            text,
            text_muted,
            text_faint,
            accent,
            control: elevated.lerp_to(border_strong, 0.85),
            on_accent,
            success,
            warning,
            danger,
            shadow: CssColor::rgba(0, 0, 0, 140),
            scrim: CssColor::rgba(0, 0, 0, 153),
            body_text: text,
            user_bubble_fill: accent_color.tint(0.22),
            user_bubble_stroke: accent_color.tint(0.55),
            user_role: accent_color,
            agent_role: text_muted,
            question_role: warning,
            question_fill: elevated,
            question_stroke: accent_color.tint(0.55),
            question_option_fill: hover,
            question_option_hover: CssColor::rgb(45, 45, 51),
            question_option_stroke: border,
            question_option_hover_stroke: accent_color,
            question_label: text,
            question_description: text_muted,
            tool_header: text_muted,
            tool_divider: border,
            tool_name: accent_color,
            tool_arg: text_muted,
            todo_pending: text_faint,
            todo_in_progress: warning,
            todo_done: success,
            todo_text: text_muted,
            status_question: accent_color,
            status_question_text: on_accent,
            status_running: success,
            status_running_halo: success.tint(0.19),
            status_changes: warning,
            status_idle: text_muted,
            link: accent_color,
            code_fill: elevated,
            code_inline_fill: elevated
                .lerp_to(border_strong, 0.85)
                .lerp_to(text_faint, 0.16),
            table_header_fill: hover,
            quote_stroke: border_strong,
            marker: text_muted,
            diff_add_text: success,
            diff_add_fill: success.tint(0.12),
            diff_add_word: success.tint(0.30),
            diff_del_text: danger,
            diff_del_fill: danger.tint(0.12),
            diff_del_word: danger.tint(0.32),
            diff_hunk_text: accent_color,
            diff_hunk_fill: accent_color.tint(0.10),
        }
    }
}

impl ThemePalette {
    /// The stylesheet served at `/theme.css`.
    pub fn css(&self) -> String {
        let properties: [(&str, CssColor); 61] = [
            ("--bg", self.canvas),
            ("--panel", self.panel),
            ("--panel-2", self.elevated),
            ("--panel-3", self.hover),
            ("--overlay", self.overlay),
            ("--border", self.border),
            ("--border-strong", self.border_strong),
            ("--text", self.text),
            ("--muted", self.text_muted),
            ("--faint", self.text_faint),
            ("--accent", self.accent),
            ("--control", self.control),
            ("--accent-text", self.on_accent),
            ("--accent-soft", self.accent),
            ("--danger", self.danger),
            ("--ok", self.success),
            ("--warn", self.warning),
            ("--shadow", self.shadow),
            ("--scrim", self.scrim),
            ("--body-text", self.body_text),
            ("--user-bubble-fill", self.user_bubble_fill),
            ("--user-bubble-stroke", self.user_bubble_stroke),
            ("--user-role", self.user_role),
            ("--agent-role", self.agent_role),
            ("--question-role", self.question_role),
            ("--question-fill", self.question_fill),
            ("--question-stroke", self.question_stroke),
            ("--question-option-fill", self.question_option_fill),
            ("--question-option-hover", self.question_option_hover),
            ("--question-option-stroke", self.question_option_stroke),
            (
                "--question-option-hover-stroke",
                self.question_option_hover_stroke,
            ),
            ("--question-label", self.question_label),
            ("--question-description", self.question_description),
            ("--tool-header", self.tool_header),
            ("--tool-divider", self.tool_divider),
            ("--tool-name", self.tool_name),
            ("--tool-arg", self.tool_arg),
            ("--todo-pending", self.todo_pending),
            ("--todo-in-progress", self.todo_in_progress),
            ("--todo-done", self.todo_done),
            ("--todo-text", self.todo_text),
            ("--status-question", self.status_question),
            ("--status-question-text", self.status_question_text),
            ("--status-running", self.status_running),
            ("--status-running-halo", self.status_running_halo),
            ("--status-changes", self.status_changes),
            ("--status-idle", self.status_idle),
            ("--link", self.link),
            ("--code-fill", self.code_fill),
            ("--code-inline-fill", self.code_inline_fill),
            ("--table-header-fill", self.table_header_fill),
            ("--quote-stroke", self.quote_stroke),
            ("--marker", self.marker),
            ("--diff-add-text", self.diff_add_text),
            ("--diff-add-fill", self.diff_add_fill),
            ("--diff-add-word", self.diff_add_word),
            ("--diff-del-text", self.diff_del_text),
            ("--diff-del-fill", self.diff_del_fill),
            ("--diff-del-word", self.diff_del_word),
            ("--diff-hunk-text", self.diff_hunk_text),
            ("--diff-hunk-fill", self.diff_hunk_fill),
        ];
        let mut css = String::from(":root {\n");
        css.push_str(&format!(
            "  color-scheme: {};\n",
            if self.dark { "dark" } else { "light" }
        ));
        for (name, color) in properties {
            css.push_str(&format!("  {name}: {};\n", color.css()));
        }
        css.push_str("}\n");
        css
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_lists_the_base_and_conversation_variables() {
        let css = ThemePalette::default().css();
        assert!(css.contains("color-scheme: dark;"));
        for variable in [
            "--bg:",
            "--panel:",
            "--accent:",
            "--accent-text:",
            "--user-bubble-fill:",
            "--user-role:",
            "--question-fill:",
            "--tool-name:",
            "--todo-done:",
            "--status-running:",
            "--link:",
            "--code-fill:",
            "--diff-add-text:",
            "--diff-del-fill:",
            "--diff-hunk-text:",
        ] {
            assert!(css.contains(variable), "missing {variable}");
        }
    }

    #[test]
    fn translucent_colors_use_unmultiplied_rgba() {
        let color = CssColor::rgb(76, 195, 138).tint(0.5);
        assert_eq!(color.a, 128);
        assert_eq!(color.css(), "rgba(76, 195, 138, 0.502)");
        assert_eq!(CssColor::rgb(10, 20, 30).css(), "#0a141e");
    }
}

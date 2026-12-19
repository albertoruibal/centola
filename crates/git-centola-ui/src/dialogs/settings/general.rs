use super::theme_card::theme_card;
use super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_general(&mut self, ui: &mut egui::Ui) {
        toggle_row(ui, "Enable AI features", &mut self.ai_enabled);
        hint(
            ui,
            "Show AI actions such as the review agent, AI-drafted commit messages, and conflict \
             fixes. Turning this off hides every AI button and menu option.",
        );
        ui.add_space(10.0);
        field_row(ui, "Diff layout", |ui| {
            ui.radio_value(
                &mut self.diff_view,
                DiffView::Split,
                DiffView::Split.label(),
            );
            ui.radio_value(
                &mut self.diff_view,
                DiffView::Unified,
                DiffView::Unified.label(),
            );
        });
        hint(
            ui,
            "Choose how diffs are shown. This layout is shared by every diff view in the app.",
        );
        ui.add_space(10.0);
        ui.label("Ignore globs (one per line)");
        ui.add(
            egui::TextEdit::multiline(&mut self.ignore_globs)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("**/dist/**\n**/node_modules/**"),
        );
        hint(
            ui,
            "Files matching these globs are excluded from AI review and audit. This list is \
             shared by both.",
        );
    }

    pub(in crate::dialogs::settings) fn show_theme(
        &mut self,
        ui: &mut egui::Ui,
        actions: &mut Vec<DialogAction>,
    ) {
        ui.label("Theme");
        hint(
            ui,
            "Choose how the app looks. System follows the operating system's light or dark setting.",
        );
        egui::Grid::new("theme-options")
            .num_columns(4)
            .spacing([12.0, 10.0])
            .show(ui, |ui| {
                for (index, (theme, label, description)) in
                    crate::theme::THEMES.into_iter().enumerate()
                {
                    if theme_card(ui, theme, label, self.theme == theme, description).clicked() {
                        self.theme = theme;
                        actions.push(DialogAction::SetTheme(theme));
                    }
                    if (index + 1) % 4 == 0 {
                        ui.end_row();
                    }
                }
            });
    }
}

use super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_review(&mut self, ui: &mut egui::Ui) {
        hint(
            ui,
            "AI review rules decide how the AI reviews changes and how its comments are reported.",
        );
        ui.add_space(4.0);
        ui.label("Reviewer instructions");
        ui.add(
            egui::TextEdit::multiline(&mut self.instructions)
                .desired_rows(10)
                .desired_width(f32::INFINITY)
                .hint_text("What should the reviewer focus on?"),
        );
        field_row(ui, "Minimum severity", |ui| {
            egui::ComboBox::from_id_salt("review-severity")
                .selected_text(format!("{:?}", self.severity).to_lowercase())
                .show_ui(ui, |ui| {
                    for severity in [
                        ReviewSeverity::Info,
                        ReviewSeverity::Warning,
                        ReviewSeverity::Error,
                    ] {
                        ui.selectable_value(
                            &mut self.severity,
                            severity,
                            format!("{severity:?}").to_lowercase(),
                        );
                    }
                });
        });
        field_row(ui, "Max comments (0 = unlimited)", |ui| {
            ui.add(egui::DragValue::new(&mut self.max_comments).range(0..=u32::MAX));
        });
        ui.label("Ignore globs (one per line)");
        ui.add(
            egui::TextEdit::multiline(&mut self.ignore_globs)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("**/dist/**\n**/node_modules/**"),
        );
        field_row(ui, "Comment prefix", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.comment_prefix)
                    .hint_text("Text placed directly before every AI-generated comment")
                    .desired_width(FIELD_WIDTH),
            );
        });
        ui.checkbox(
            &mut self.batch_by_file,
            "Batch changed files to fit small context windows",
        );
    }

    pub(in crate::dialogs::settings) fn show_commit(&mut self, ui: &mut egui::Ui) {
        ui.label("Commit message instructions");
        ui.add(
            egui::TextEdit::multiline(&mut self.commit_instructions)
                .desired_rows(8)
                .desired_width(f32::INFINITY)
                .hint_text("How should commit messages read?"),
        );
        field_row(ui, "Max diff characters", |ui| {
            ui.add(egui::DragValue::new(&mut self.max_diff_chars).range(1000..=u32::MAX));
        });
        ui.checkbox(
            &mut self.include_history,
            "Include recent commit subjects so the model matches the repo's style",
        );
        hint(
            ui,
            "Used by Generate with AI in the Create-commit dialog. The selected files' diffs and \
             the recent subjects are sent to the active OpenAI-compatible provider.",
        );
    }
}

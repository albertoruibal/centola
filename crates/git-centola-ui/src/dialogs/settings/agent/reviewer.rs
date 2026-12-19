use super::super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_reviewer(&mut self, ui: &mut egui::Ui) {
        hint(
            ui,
            "AI review rules decide how the AI reviews changes and how its comments are reported.",
        );
        self.show_reviewer_sandbox(ui);
        ui.add_space(4.0);
        ui.label("Reviewer instructions");
        ui.add(
            egui::TextEdit::multiline(&mut self.reviewer_instructions)
                .desired_rows(10)
                .desired_width(f32::INFINITY)
                .hint_text("What should the reviewer focus on?"),
        );
        field_row(ui, "Minimum severity", |ui| {
            egui::ComboBox::from_id_salt("review-severity")
                .selected_text(format!("{:?}", self.reviewer_severity).to_lowercase())
                .show_ui(ui, |ui| {
                    for severity in [
                        ReviewSeverity::Info,
                        ReviewSeverity::Warning,
                        ReviewSeverity::Error,
                    ] {
                        ui.selectable_value(
                            &mut self.reviewer_severity,
                            severity,
                            format!("{severity:?}").to_lowercase(),
                        );
                    }
                });
        });
        field_row(ui, "Max comments (0 = unlimited)", |ui| {
            ui.add(egui::DragValue::new(&mut self.reviewer_max_comments).range(0..=u32::MAX));
        });
        field_row(ui, "Comment prefix", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.reviewer_comment_prefix)
                    .hint_text("Text placed directly before every AI-generated comment")
                    .desired_width(FIELD_WIDTH),
            );
        });
        toggle_row_plain(
            ui,
            "Batch changed files to fit small context windows",
            &mut self.reviewer_batch_by_file,
        );
        toggle_row_plain(
            ui,
            "Propose code suggestions (GitLab suggestions / GitHub suggested changes)",
            &mut self.reviewer_suggest_changes,
        );
    }

    pub(in crate::dialogs::settings) fn show_reviewer_sandbox(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.separator();
        field_row(ui, "Shell timeout (seconds)", |ui| {
            ui.add(egui::DragValue::new(&mut self.reviewer_exec_timeout_ms).range(1..=3600));
        });
    }
}

use super::*;

impl SettingsDialog {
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
        toggle_row_plain(
            ui,
            "Include recent commit subjects so the model matches the repo's style",
            &mut self.include_history,
        );
        hint(
            ui,
            "Used by Generate with AI in the Create-commit dialog. The selected files' diffs and \
             the recent subjects are sent to the active OpenAI-compatible or Anthropic provider.",
        );
    }
}

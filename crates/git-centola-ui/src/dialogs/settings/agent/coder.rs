use super::super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_coder(&mut self, ui: &mut egui::Ui) {
        hint(
            ui,
            "The coding agent edits a scratch git worktree and runs shell commands in an isolated \
             container. Changes stay on a separate branch until you review and merge them.",
        );
        field_row(ui, "Shell timeout (seconds)", |ui| {
            ui.add(egui::DragValue::new(&mut self.coder_exec_timeout_ms).range(1..=3600));
        });
        field_row(ui, "Question timeout (seconds)", |ui| {
            ui.add(egui::DragValue::new(&mut self.coder_question_timeout_ms).range(0..=86_400));
        });
        hint(
            ui,
            "How long the agent waits for an answer. 0 waits indefinitely.",
        );
    }
}

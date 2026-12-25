use super::super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_coder(&mut self, ui: &mut egui::Ui) {
        hint(
            ui,
            "The coding agent edits a scratch git worktree and runs shell commands in an isolated \
             container. Changes stay on a separate branch until you review and merge them.",
        );
        field_row(ui, "Question timeout (seconds)", |ui| {
            ui.add(egui::DragValue::new(&mut self.coder_question_timeout_ms).range(0..=86_400));
        });
        hint(
            ui,
            "How long the agent waits for an answer. 0 waits indefinitely.",
        );
        field_row(ui, "Context budget (% of window)", |ui| {
            ui.add(
                egui::DragValue::new(&mut self.coder_context_budget_percent)
                    .range(1..=100)
                    .suffix("%"),
            );
        });
        hint(
            ui,
            "Maximum share of the model context window the coder prompt may fill. \
             Higher values keep more history but risk estimation drift.",
        );
    }
}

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
        ui.add_space(10.0);
        toggle_row_plain(ui, "Enable VNC viewer tab", &mut self.coder_vnc_enabled);
        hint(
            ui,
            "Off by default. Adds a VNC tab to every coder session and starts an X11 server \
             (Xvfb) with an x11vnc server on port 5900 inside each coder sandbox, published on a \
             unique 127.0.0.1 port. The sandbox image must install xvfb and x11vnc (the default \
             Containerfile does). Port publishing needs container networking, so enabling this \
             also allows network in the sandbox container. Rebuild sandboxes after changing the \
             Containerfile.",
        );
    }
}

use super::super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_coder(&mut self, ui: &mut egui::Ui) {
        hint(
            ui,
            "The coding agent edits a scratch git worktree and runs shell commands in a Docker \
             container. Changes stay on a separate branch until you review and merge them.",
        );
        ui.add_space(4.0);
        field_row(ui, "Docker image", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.coder_docker_image)
                    .hint_text("rust:1-slim")
                    .desired_width(FIELD_WIDTH),
            );
        });
        hint(
            ui,
            "Image for the agent's shell. It must provide bash and timeout (e.g. rust:1-slim). The \
             first run may pull it.",
        );
        toggle_row_plain(
            ui,
            "Allow network in the agent container",
            &mut self.coder_docker_network,
        );
        hint(
            ui,
            "Off by default. Enable when the task needs to fetch dependencies; the model can then \
             reach the network.",
        );
        toggle_row_plain(ui, "Mount .git read-only", &mut self.coder_mount_git);
        hint(
            ui,
            "Lets bash run read-only git commands. This exposes .git/config (which may contain \
             tokens) to the container. Off by default.",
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
        field_row(ui, "Test command", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.coder_test_command)
                    .hint_text("cargo test")
                    .desired_width(FIELD_WIDTH),
            );
        });
        hint(
            ui,
            "Optional hint for the edit modes (Fix, Feature, Tests, Refactor, Build), e.g. \
             cargo test. The agent still runs it through bash, so the network policy applies.",
        );
        field_row(ui, "Worktree root", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.coder_worktree_root)
                    .hint_text("System temp dir")
                    .desired_width(FIELD_WIDTH),
            );
        });
        hint(
            ui,
            "Parent directory for scratch worktrees. Leave empty for the system temp dir; choose a \
             persistent, shared path if /tmp is cleaned or not visible to Docker.",
        );
    }
}

use super::super::*;

const DOCKERFILE_EXAMPLE: &str = r#"FROM debian:stable-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
    bash ca-certificates curl git procps \
 && rm -rf /var/lib/apt/lists/*

# Rust toolchain (uncomment to install via rustup)
# ENV RUSTUP_HOME=/usr/local/rustup \
#     CARGO_HOME=/usr/local/cargo \
#     PATH=/usr/local/cargo/bin:$PATH
# RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
#       | sh -s -- -y --no-modify-path \
#  && chmod -R a+rwX /usr/local/cargo /usr/local/rustup

# Java (uncomment to install)
# RUN apt-get update && apt-get install -y --no-install-recommends \
#       default-jdk-headless \
#  && rm -rf /var/lib/apt/lists/*

# Node.js (uncomment to install)
# RUN curl -fsSL https://deb.nodesource.com/setup_lts.x | bash - \
#  && apt-get install -y --no-install-recommends nodejs \
#  && rm -rf /var/lib/apt/lists/*
"#;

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
                    .hint_text("debian:stable-slim")
                    .desired_width(FIELD_WIDTH),
            );
        });
        hint(
            ui,
            "Image for the agent's shell. It must provide bash and timeout (e.g. \
             debian:stable-slim). The first run may pull it.",
        );
        ui.label("Dockerfile (optional)");
        ui.add(
            egui::TextEdit::multiline(&mut self.coder_dockerfile)
                .desired_rows(10)
                .desired_width(f32::INFINITY)
                .hint_text("# Leave empty to use the image above\nFROM debian:stable-slim"),
        );
        if ui
            .button("Insert example (Rust, Java, Node commented)")
            .clicked()
        {
            self.coder_dockerfile = DOCKERFILE_EXAMPLE.to_owned();
        }
        hint(
            ui,
            "When set, the coder builds this Dockerfile with an empty build context and uses the \
             resulting image instead of the Docker image above. Builds run on the host and need \
             network access for package installs.",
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
            "Optional hint for Build (and legacy edit modes), e.g. cargo test. The agent still \
             runs it through bash, so the network policy applies.",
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

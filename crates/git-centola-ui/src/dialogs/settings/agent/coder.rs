use super::super::*;

const DOCKERFILE_EXAMPLE: &str = r#"FROM debian:stable-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
    bash ca-certificates curl diffutils file git jq patch procps python3 \
    ripgrep sed shellcheck yamllint \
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
            "The coding agent edits a scratch git worktree and runs shell commands in an isolated \
             container. Changes stay on a separate branch until you review and merge them.",
        );
        ui.add_space(4.0);
        field_row(ui, "Sandbox runtime", |ui| {
            egui::ComboBox::from_id_salt("coder-sandbox-backend")
                .selected_text(self.coder_sandbox_backend.label())
                .show_ui(ui, |ui| {
                    for backend in SandboxBackend::ALL {
                        ui.selectable_value(
                            &mut self.coder_sandbox_backend,
                            backend,
                            backend.label(),
                        );
                    }
                });
        });
        hint(
            ui,
            "Automatic uses Apple container on macOS 26+, Docker when installed on Windows, and \
             WSL containers only when Docker is unavailable. WSL containers need WSL 2.9.3+; \
             Apple container needs macOS 26+ on Apple silicon and a running container service.",
        );
        ui.add_space(4.0);
        ui.label("Containerfile (Dockerfile syntax)");
        ui.add(
            egui::TextEdit::multiline(&mut self.coder_dockerfile)
                .desired_rows(10)
                .desired_width(f32::INFINITY)
                .hint_text("FROM debian:stable-slim"),
        );
        ui.horizontal(|ui| {
            if ui
                .button("Insert example (Rust, Java, Node commented)")
                .clicked()
            {
                self.coder_dockerfile = DOCKERFILE_EXAMPLE.to_owned();
            }
            if ui.button("Reset to default").clicked() {
                self.coder_dockerfile = git_centola_types::DEFAULT_DOCKERFILE.to_owned();
            }
        });
        hint(
            ui,
            "Built at job start with an empty build context. The image must provide bash and \
             timeout. Builds run on the host and need network access for package installs.",
        );
        hint(
            ui,
            "WSL containers do not support a read-only root filesystem, so that backend is \
             slightly less hardened than Docker or Apple container.",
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

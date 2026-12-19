use super::*;

const DOCKERFILE_EXAMPLE: &str = r#"FROM debian:stable-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
    bash ca-certificates curl diffutils file git jq patch procps python3 \
    ripgrep sed shellcheck yamllint \
    bandit checksec cppcheck flawfinder git-secrets gitleaks graudit lua-check \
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
    pub(in crate::dialogs::settings) fn show_sandbox(&mut self, ui: &mut egui::Ui) {
        hint(
            ui,
            "The coder, reviewer, and auditor run shell commands in isolated containers built \
             from this shared sandbox configuration.",
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let label = ui.label("Sandbox runtime");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("sandbox-backend")
                    .selected_text(self.sandbox_backend.label())
                    .show_ui(ui, |ui| {
                        for backend in SandboxBackend::ALL {
                            ui.selectable_value(
                                &mut self.sandbox_backend,
                                backend,
                                backend.label(),
                            );
                        }
                    })
                    .response
                    .labelled_by(label.id);
            });
        });
        hint(
            ui,
            "Automatic uses Apple container on macOS 26+, Docker when installed on Windows, and \
             WSL containers only when Docker is unavailable. WSL containers need WSL 2.9.3+; \
             Apple container needs macOS 26+ on Apple silicon and a running container service.",
        );
        ui.add_space(4.0);
        toggle_row_plain(
            ui,
            "Allow network in the container",
            &mut self.docker_network,
        );
        hint(
            ui,
            "Off by default. Applies to the coder, reviewer, and auditor containers. Enable when \
             a task needs to fetch dependencies; the model can then reach the network.",
        );
        ui.add_space(10.0);
        field_row(ui, "Worktree root", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.worktree_root)
                    .hint_text("System temp dir")
                    .desired_width(FIELD_WIDTH),
            );
        });
        hint(
            ui,
            "Parent directory for scratch worktrees shared by the coder, reviewer, and auditor. \
             Leave empty for the system temp dir; choose a persistent, shared path if /tmp is \
             cleaned or not visible to Docker.",
        );
        ui.add_space(10.0);
        ui.label("Containerfile (Dockerfile syntax)");
        ui.add(
            egui::TextEdit::multiline(&mut self.dockerfile)
                .desired_rows(10)
                .desired_width(f32::INFINITY)
                .hint_text("FROM debian:stable-slim"),
        );
        ui.horizontal(|ui| {
            if ui
                .button("Insert example (Rust, Java, Node commented)")
                .clicked()
            {
                self.dockerfile = DOCKERFILE_EXAMPLE.to_owned();
            }
            if ui.button("Reset to default").clicked() {
                self.dockerfile = git_centola_types::DEFAULT_DOCKERFILE.to_owned();
            }
        });
        hint(
            ui,
            "Built at job start with an empty build context. The image must provide bash, \
             timeout, and git. The default image includes the Auditor's static scanners; \
             dependency/CVE databases are not pre-baked, so use a network-enabled run or a \
             custom image. Builds run on the host and need network access for package installs.",
        );
    }
}

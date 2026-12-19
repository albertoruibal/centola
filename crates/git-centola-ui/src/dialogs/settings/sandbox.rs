use super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_sandbox(
        &mut self,
        ui: &mut egui::Ui,
        actions: &mut Vec<DialogAction>,
    ) {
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
        field_row(ui, "Shell timeout (seconds)", |ui| {
            ui.add(egui::DragValue::new(&mut self.exec_timeout_ms).range(1..=3600));
        });
        hint(
            ui,
            "Maximum time each sandbox shell command may run, shared by the coder, reviewer, and \
             auditor.",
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
                .desired_rows(18)
                .desired_width(f32::INFINITY)
                .hint_text("FROM debian:stable-slim"),
        );
        ui.horizontal(|ui| {
            if ui.button("Reset to default").clicked() {
                self.dockerfile = git_centola_types::DEFAULT_DOCKERFILE.to_owned();
            }
            if ui
                .add_enabled(
                    !self.rebuilding_sandbox,
                    egui::Button::new("Rebuild sandbox image"),
                )
                .clicked()
            {
                self.rebuilding_sandbox = true;
                self.status = "Rebuilding sandbox image…".to_owned();
                actions.push(DialogAction::UpdateSettings {
                    patch: self.patch(),
                });
                actions.push(DialogAction::RebuildSandboxImage);
            }
        });
        hint(
            ui,
            "Built on first use with an empty build context and reused across runs and restarts; \
             rebuild after changing the base image or package versions. The image must provide \
             bash, timeout, and git. The default image includes the Auditor's static scanners; \
             dependency/CVE databases are not pre-baked, so use a network-enabled run or a \
             custom image. Builds run on the host and need network access for package installs.",
        );
    }
}

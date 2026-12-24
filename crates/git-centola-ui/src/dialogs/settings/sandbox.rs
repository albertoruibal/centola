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
        ui.label("Function plugins");
        hint(
            ui,
            "Optional functions the coder, reviewer, and auditor models can call. Plugins run on \
             the host backend; only enabled plugins are exposed to the model.",
        );
        ui.add_space(4.0);
        toggle_row_plain(
            ui,
            "Enable Firecrawl LLM functions",
            &mut self.firecrawl_enabled,
        );
        hint(
            ui,
            "Warning: enabling Firecrawl lets models send queries, URLs, and extracted data to \
             the configured Firecrawl service and pull external web content into the run. This \
             can expose sensitive repository or environment information. Only enable it for an \
             endpoint you trust.",
        );
        if self.firecrawl_enabled {
            ui.add_space(4.0);
            field_row(ui, "Firecrawl URL", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.firecrawl_url)
                        .hint_text(git_centola_types::DEFAULT_FIRECRAWL_URL)
                        .desired_width(FIELD_WIDTH),
                );
            });
            field_row(ui, "Firecrawl API key", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.firecrawl_api_key)
                        .password(true)
                        .hint_text("Leave blank to keep the saved key")
                        .desired_width(FIELD_WIDTH),
                );
            });
            ui.weak(if self.firecrawl_has_api_key {
                "An API key is saved. Leave the field blank to keep it."
            } else {
                "No API key saved yet."
            });
            if !self.docker_network {
                ui.colored_label(
                    egui::Color32::from_rgb(220, 120, 40),
                    "Firecrawl requires network access. Enable \"Allow network in the container\" above.",
                );
            } else if !self.firecrawl_has_api_key
                && self.firecrawl_api_key.trim().is_empty()
                && !git_centola_backend::config::is_local_firecrawl_url(&self.firecrawl_url)
            {
                ui.colored_label(
                    egui::Color32::from_rgb(220, 120, 40),
                    "Enter a Firecrawl API key to enable this plugin.",
                );
            }
        }
        ui.add_space(10.0);
        field_row(ui, "Memory limit (MB)", |ui| {
            ui.add(egui::DragValue::new(&mut self.sandbox_memory_mb).range(128..=65_536));
        });
        hint(
            ui,
            "Memory limit for each sandbox container, shared by the coder, reviewer, and auditor. \
             The default is 4096 MB (4 GB); CENTOLA_SANDBOX_MEMORY overrides this when set.",
        );
        ui.add_space(10.0);
        field_row(ui, "Shell timeout (seconds)", |ui| {
            let mut seconds = timeout_seconds_from_ms(self.exec_timeout_ms);
            if ui
                .add(egui::DragValue::new(&mut seconds).range(1..=3600))
                .changed()
            {
                self.exec_timeout_ms = timeout_ms_from_seconds(seconds);
            }
        });
        hint(
            ui,
            "Maximum time each sandbox shell command may run, shared by the coder, reviewer, and \
             auditor.",
        );
        if self.exec_timeout_ms < 10_000 {
            ui.colored_label(
                egui::Color32::from_rgb(220, 120, 40),
                "Very short shell timeouts can kill builds and tests. Consider at least 60 seconds.",
            );
        }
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
            let can_rebuild = !self.rebuilding_sandbox;
            if ui
                .add_enabled(can_rebuild, egui::Button::new("Rebuild sandboxes"))
                .on_hover_text("Rebuild the image using cached layers where possible")
                .clicked()
            {
                self.rebuilding_sandbox = true;
                self.status = "Rebuilding sandboxes…".to_owned();
                actions.push(DialogAction::UpdateSettings {
                    patch: self.patch(),
                });
                actions.push(DialogAction::RebuildSandboxImage { clean: false });
            }
            if ui
                .add_enabled(can_rebuild, egui::Button::new("Clean rebuild"))
                .on_hover_text("Rebuild the image without reusing cached layers")
                .clicked()
            {
                self.rebuilding_sandbox = true;
                self.status = "Rebuilding sandboxes (clean)…".to_owned();
                actions.push(DialogAction::UpdateSettings {
                    patch: self.patch(),
                });
                actions.push(DialogAction::RebuildSandboxImage { clean: true });
            }
        });
        hint(
            ui,
            "Built on first use with an empty build context and reused across runs and restarts. \
             Rebuild sandboxes after changing the base image or package versions; a normal \
             rebuild reuses cached layers, while Clean rebuild bypasses the cache. The image \
             must provide bash, timeout, and git. Each repository gets its own persistent \
             container whose filesystem changes survive stops and later runs; rebuilding resets \
             it. The default image includes build-essential and the Auditor's static scanners; \
             dependency/CVE databases are not pre-baked, so use a network-enabled run or a \
             custom image. Builds run on the host and need network access for package installs.",
        );
    }
}

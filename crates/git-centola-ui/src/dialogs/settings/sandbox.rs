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
        field_row(ui, "Memory limit (MB)", |ui| {
            ui.add(egui::DragValue::new(&mut self.sandbox_memory_mb).range(128..=65_536));
        });
        hint(
            ui,
            "Memory limit for each sandbox container, shared by the coder, reviewer, and auditor. \
             The default is 4096 MB (4 GB); CENTOLA_SANDBOX_MEMORY overrides this when set.",
        );
        ui.add_space(10.0);
        field_row(ui, "CPU limit", |ui| {
            ui.add(egui::DragValue::new(&mut self.sandbox_cpus).range(1..=256));
        });
        hint(
            ui,
            "CPU limit for each sandbox container, shared by the coder, reviewer, and auditor. \
             The default is 2 CPUs; CENTOLA_SANDBOX_CPUS overrides this when set. Raise it to \
             speed up compilation on machines with spare cores.",
        );
        ui.add_space(10.0);
        toggle_row_plain(
            ui,
            "Share the GPU with the container",
            &mut self.sandbox_gpu,
        );
        hint(
            ui,
            "Off by default. Passes the host GPUs (/dev/dri and /dev/nvidia* devices, plus the \
             render/video/nvidia groups) into every sandbox container shared by the coder, \
             reviewer, and auditor. The image must include the GPU drivers and userspace \
             libraries (for example Mesa or the NVIDIA container runtime), and the host must \
             expose the devices. Applies to Docker and WSL containers; Apple container has no \
             GPU device passthrough.",
        );
        ui.add_space(10.0);
        field_row(ui, "/tmp size (MB)", |ui| {
            ui.add(egui::DragValue::new(&mut self.sandbox_tmpfs_mb).range(16..=65_536));
        });
        hint(
            ui,
            "Size of the writable in-memory /tmp mount in each sandbox container, shared by the \
             coder, reviewer, and auditor. The default is 5 GB. /tmp is scratch and holds each \
             shell command's temporary script and output while it runs; raise it for builds or \
             downloads that write large temporary files.",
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
                    .hint_text("~/.local/state/centola/worktrees")
                    .desired_width(FIELD_WIDTH),
            );
        });
        hint(
            ui,
            "Parent directory for scratch worktrees shared by the coder, reviewer, and auditor. \
             Leave empty for ~/.local/state/centola/worktrees (or $XDG_STATE_HOME/centola/worktrees); \
             choose another persistent, shared path if needed.",
        );
        ui.add_space(10.0);
        ui.label("Sandbox containers");
        ui.horizontal(|ui| {
            let can_list =
                !self.loading_sandbox_containers && self.stopping_sandbox_containers.is_none();
            if ui
                .add_enabled(can_list, egui::Button::new("List containers"))
                .on_hover_text("List Centola sandbox containers from the runtime")
                .clicked()
            {
                actions.push(DialogAction::ListSandboxContainers);
            }
            let can_stop = can_list && !self.sandbox_containers.is_empty();
            if ui
                .add_enabled(can_stop, egui::Button::new("Stop inactive"))
                .on_hover_text("Stop inactive containers, including orphaned running ones")
                .clicked()
            {
                actions.push(DialogAction::StopSandboxContainers { remove: false });
            }
            if ui
                .add_enabled(can_stop, egui::Button::new("Remove inactive"))
                .on_hover_text("Remove inactive containers and discard their filesystem layers")
                .clicked()
            {
                actions.push(DialogAction::StopSandboxContainers { remove: true });
            }
        });
        if self.sandbox_containers.is_empty() {
            hint(
                ui,
                "List containers to see Centola sandbox containers. Stop inactive containers \
                 preserves their writable layers; Remove inactive resets them.",
            );
        } else {
            for container in &self.sandbox_containers {
                let state = if container.in_use {
                    "in use"
                } else if container.running {
                    "running"
                } else {
                    "stopped"
                };
                let persistent = if container.persistent {
                    "persistent"
                } else {
                    "orphan"
                };
                ui.horizontal(|ui| {
                    ui.monospace(&container.name);
                    ui.weak(format!("{state} · {persistent}"));
                });
            }
        }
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

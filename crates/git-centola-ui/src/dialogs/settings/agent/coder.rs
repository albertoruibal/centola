use super::super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_coder(
        &mut self,
        ui: &mut egui::Ui,
        actions: &mut Vec<DialogAction>,
    ) {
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
        toggle_row_plain(
            ui,
            "Include repository instruction files",
            &mut self.coder_include_instructions,
        );
        hint(
            ui,
            "On by default. Includes the instruction files at the worktree root in the coder \
             system prompt: AGENTS.md, CLAUDE.md (and CLAUDE.local.md), GEMINI.md, CODEX.md, \
             COPILOT.md, .cursorrules, .clinerules, .windsurfrules, plus \
             .github/copilot-instructions.md and .gitlab/copilot-instructions.md when present. \
             Large files are truncated to keep the prompt within budget.",
        );
        ui.add_space(10.0);
        toggle_row_plain(ui, "Enable VNC viewer tab", &mut self.coder_vnc_enabled);
        hint(
            ui,
            "Off by default. Adds a VNC tab to every coder session and starts an X11 display \
             (Xvfb) with a light window manager (openbox) at sandbox startup when the image \
             installs them, plus an x11vnc server on port 5900 when this tab is enabled, \
             published on a unique 127.0.0.1 port. The default Containerfile carries the needed \
             xvfb, openbox, and x11vnc block commented out, so uncomment it and rebuild \
             sandboxes to run X11. Port publishing needs container networking, so enabling \
             this also allows network in the sandbox container.",
        );
        ui.add_space(10.0);
        toggle_row_plain(ui, "Enable web interface", &mut self.coder_web_enabled);
        hint(
            ui,
            "Off by default. Serves a browser interface for coder sessions on the selected \
             address and port while Centola is running. It uses HTTPS with a self-signed \
             certificate generated on first use and kept in the Centola config directory, so \
             browsers show a certificate warning until it is trusted. Hosts may use localhost, \
             the machine hostname, or a local IP address. An access token is required and is \
             kept between restarts; binding outside loopback exposes the interface to your \
             network.",
        );
        if self.coder_web_enabled {
            field_row(ui, "Bind IP", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.coder_web_bind_ip)
                        .hint_text("127.0.0.1")
                        .desired_width(FIELD_WIDTH),
                );
            });
            hint(
                ui,
                "IP address to listen on: 127.0.0.1 for local access only, 0.0.0.0 for all IPv4 \
                 interfaces, :: for all IPv6 interfaces, or a specific interface address.",
            );
            if self.coder_web_bind_ip.trim().parse::<IpAddr>().is_err() {
                ui.colored_label(
                    egui::Color32::from_rgb(220, 120, 40),
                    "Enter a valid IPv4 or IPv6 address.",
                );
            } else if let Ok(ip) = self.coder_web_bind_ip.trim().parse::<IpAddr>()
                && !ip.is_loopback()
            {
                ui.colored_label(
                    egui::Color32::from_rgb(220, 120, 40),
                    "This address is not loopback; the web interface will be reachable from the network.",
                );
            }
            field_row(ui, "Port", |ui| {
                ui.add(egui::DragValue::new(&mut self.coder_web_port).range(1..=65_535));
            });
            hint(
                ui,
                "TCP port for the browser interface. Use a free port above 1024 unless Centola \
                 runs with elevated privileges.",
            );
            field_row(ui, "Access token", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.coder_web_token)
                        .password(true)
                        .hint_text("Leave blank to keep the saved token")
                        .desired_width(FIELD_WIDTH),
                );
            });
            ui.weak(if self.coder_web_has_token {
                "An access token is saved and kept between restarts. Leave the field blank to keep \
                 it."
            } else {
                "No access token saved yet. Enter one and save, or regenerate it."
            });
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Regenerate token").clicked() {
                        actions.push(DialogAction::RegenerateWebToken);
                    }
                });
            });
            if !self.coder_web_token_status.is_empty() {
                hint(ui, &self.coder_web_token_status);
            }
            if !self.coder_web_runtime_status.is_empty() {
                ui.add_space(4.0);
                hint(ui, &self.coder_web_runtime_status);
            }
            if !self.coder_web_url.is_empty() {
                egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(self.coder_web_url.clone()).small(),
                            )
                            .selectable(true)
                            .truncate(),
                        );
                    },
                    |ui| {
                        let url = self.coder_web_url.clone();
                        if ui.button("Open").clicked() {
                            actions.push(DialogAction::OpenUrl(url));
                        }
                        if ui.button("Copy URL").clicked() {
                            ui.ctx().copy_text(self.coder_web_url.clone());
                        }
                    },
                );
            }
        }
    }
}

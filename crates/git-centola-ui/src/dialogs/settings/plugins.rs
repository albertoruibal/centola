use super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_plugins(
        &mut self,
        ui: &mut egui::Ui,
        _actions: &mut Vec<DialogAction>,
    ) {
        hint(
            ui,
            "Optional functions the coder, reviewer, and auditor models can call. Plugins run on \
             the host backend; only enabled plugins are exposed to the model.",
        );
        ui.add_space(10.0);
        self.show_skills_plugin(ui);
        ui.add_space(10.0);
        self.show_ask_user_plugin(ui);
        ui.add_space(10.0);
        self.show_browser_plugin(ui);
        ui.add_space(10.0);
        self.show_firecrawl_plugin(ui);
    }

    fn show_firecrawl_plugin(&mut self, ui: &mut egui::Ui) {
        plugin_block(ui, "Firecrawl", |ui| {
            hint(
                ui,
                "Lets the models call Firecrawl to search and scrape the web. Requires network \
                 access in the container.",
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
                        "Firecrawl requires network access. Enable \"Allow network in the container\" \
                         on the Sandbox tab.",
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
        });
    }

    fn show_browser_plugin(&mut self, ui: &mut egui::Ui) {
        plugin_block(ui, "Browser", |ui| {
            hint(
                ui,
                "Lets the models drive Chromium inside the session's sandbox container with a \
                 `browser_run` tool that returns console errors, page errors, failed requests, \
                 and the page DOM. Requires Chromium in the sandbox image (uncomment the \
                 Chromium block on the Sandbox tab) and container network access for external \
                 sites. It runs headless unless the VNC viewer tab is enabled, in which case it \
                 opens on the sandbox X11 display.",
            );
            ui.add_space(4.0);
            toggle_row_plain(ui, "Enable browser tool", &mut self.browser_enabled);
            hint(
                ui,
                "Warning: the browser renders untrusted web content and can navigate to any URL \
                 the sandbox can reach. Only enable it when the model should browse the web. The \
                 headless Chromium process (or its window on the sandbox X11 display when the \
                 VNC viewer tab is enabled) counts against the sandbox memory limit and closes \
                 when the session's sandbox stops.",
            );
        });
    }

    fn show_skills_plugin(&mut self, ui: &mut egui::Ui) {
        plugin_block(ui, "Skills", |ui| {
            hint(
                ui,
                "Skills are reusable instruction packs stored on this machine. When enabled, the \
                 models get skill_search and skill_get so they can look up a skill on demand; \
                 skill bodies are never added to every prompt.",
            );
            ui.add_space(4.0);
            toggle_row_plain(ui, "Enable skills for the agents", &mut self.skills_enabled);
            if !self.skills_enabled {
                self.skills_allow_editing = false;
            }
            ui.add_space(4.0);
            toggle_row_plain_enabled(
                ui,
                "Allow agents to edit skills",
                &mut self.skills_allow_editing,
                self.skills_enabled,
            )
            .on_hover_text(
                "Adds skill_save so models can create and overwrite skills that persist across runs.",
            );
            if self.skills_enabled && self.skills_allow_editing {
                hint(
                    ui,
                    "Warning: models can save instructions that affect later runs and other agents. \
                     Review new or changed skills on the Skills page.",
                );
            }
        });
    }

    fn show_ask_user_plugin(&mut self, ui: &mut egui::Ui) {
        plugin_block(ui, "Ask the user", |ui| {
            hint(
                ui,
                "Lets the coder pause and ask you a single-choice question when a requirement is \
                 ambiguous, a choice is irreversible, or a credential is missing. The question \
                 appears in the session, where you pick an option or type an answer; the run \
                 continues once you answer.",
            );
            ui.add_space(4.0);
            toggle_row_plain(
                ui,
                "Enable ask_user for the coder",
                &mut self.ask_user_enabled,
            );
            if self.ask_user_enabled {
                hint(
                    ui,
                    "Questions wait up to the coder question timeout on the AI coder tab; an \
                     unlimited timeout waits until you answer. Each run asks at most 12 questions.",
                );
            }
        });
    }
}

/// One visually separated card per plugin so each switch and its settings read
/// as a single unit.
fn plugin_block(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(title).strong());
            ui.add_space(2.0);
            add(ui);
        });
}

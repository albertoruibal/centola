use super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_plugins(
        &mut self,
        ui: &mut egui::Ui,
        actions: &mut Vec<DialogAction>,
    ) {
        hint(
            ui,
            "Optional functions the coder, reviewer, and auditor models can call. Plugins run on \
             the host backend; only enabled plugins are exposed to the model.",
        );
        ui.add_space(10.0);
        ui.label("Skills");
        hint(
            ui,
            "Skills are reusable instruction packs stored on this machine. When enabled, the \
             models get skill_search and skill_get so they can look up a skill on demand; \
             skill bodies are never added to every prompt.",
        );
        ui.add_space(4.0);
        toggle_row_plain(
            ui,
            "Enable skills for the agents",
            &mut self.skills_enabled,
        );
        ui.add_space(4.0);
        let editing_allowed = ui.add_enabled(
            self.skills_enabled,
            egui::Checkbox::new(&mut self.skills_allow_editing, "Allow agents to edit skills"),
        );
        editing_allowed.on_hover_text(
            "Adds skill_save so models can create and overwrite skills that persist across runs.",
        );
        if self.skills_enabled && self.skills_allow_editing {
            hint(
                ui,
                "Warning: models can save instructions that affect later runs and other agents. \
                 Review new or changed skills in the Skills panel.",
            );
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("New skill").clicked() {
                actions.push(DialogAction::OpenSkillEditor { id: None });
            }
            if ui.button("Manage skills").clicked() {
                actions.push(DialogAction::OpenSkillsPanel);
            }
        });
        if !self.skills.is_empty() {
            ui.add_space(4.0);
            ui.weak(format!(
                "{} skill{} installed",
                self.skills.len(),
                if self.skills.len() == 1 { "" } else { "s" }
            ));
        }
        ui.add_space(14.0);
        ui.label("Firecrawl");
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
    }
}

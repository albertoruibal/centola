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
        ui.add_space(14.0);
        ui.label("Skills");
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
        let editing_allowed = ui.add_enabled(
            self.skills_enabled,
            egui::Checkbox::new(
                &mut self.skills_allow_editing,
                "Allow agents to edit skills",
            ),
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
        if self.skill_editor.is_some() {
            self.show_skill_editor(ui, actions);
        } else {
            ui.horizontal(|ui| {
                if ui.button("New skill").clicked() {
                    self.skill_editor = Some(SkillDraft::new_skill());
                }
                if ui.button("Download skill sets").clicked() {
                    actions.push(DialogAction::OpenSkillsPanel);
                }
                if ui.button("Manage skills").clicked() {
                    actions.push(DialogAction::OpenSkillsPanel);
                }
            });
            if self.skills.is_empty() {
                ui.add_space(4.0);
                ui.weak("No skills installed yet.");
            } else {
                ui.add_space(4.0);
                for skill in self.skills.clone() {
                    let id = skill.id.clone();
                    ui.horizontal(|ui| {
                        let mut enabled = skill.enabled;
                        if ui.checkbox(&mut enabled, "").changed() {
                            actions.push(DialogAction::SetSkillEnabled {
                                id: id.clone(),
                                enabled,
                            });
                        }
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(&skill.name).strong());
                            if !skill.description.is_empty() {
                                ui.weak(&skill.description);
                            }
                            ui.weak(format!("{} · {}", skill.id, skill.source));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Remove").clicked() {
                                actions.push(DialogAction::DeleteSkill { id: id.clone() });
                            }
                            if ui.button("View / Edit").clicked() {
                                actions.push(DialogAction::LoadSkillForSettings { id: id.clone() });
                            }
                        });
                    });
                }
            }
        }
    }

    fn show_skill_editor(&mut self, ui: &mut egui::Ui, actions: &mut Vec<DialogAction>) {
        let Some(mut editor) = self.skill_editor.clone() else {
            return;
        };
        let title = if editor.id.is_some() {
            "Edit skill"
        } else {
            "New skill"
        };
        ui.label(egui::RichText::new(title).strong());
        if !editor.loaded {
            ui.weak("Loading…");
            self.skill_editor = Some(editor);
            return;
        }
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.add(egui::TextEdit::singleline(&mut editor.name).desired_width(FIELD_WIDTH));
        });
        ui.horizontal(|ui| {
            ui.label("Description");
            ui.add(egui::TextEdit::singleline(&mut editor.description).desired_width(FIELD_WIDTH));
        });
        ui.label("Instructions");
        ui.add(
            egui::TextEdit::multiline(&mut editor.body)
                .desired_rows(8)
                .desired_width(f32::INFINITY)
                .code_editor(),
        );
        let mut closed = false;
        ui.horizontal(|ui| {
            let can_save = !editor.name.trim().is_empty() && !editor.body.trim().is_empty();
            if ui
                .add_enabled(can_save, egui::Button::new("Save"))
                .clicked()
            {
                actions.push(DialogAction::SaveSkill {
                    id: editor.id.clone(),
                    name: editor.name.clone(),
                    description: editor.description.clone(),
                    body: editor.body.clone(),
                });
            }
            if ui.button("Cancel").clicked() {
                closed = true;
            }
        });
        if closed {
            self.skill_editor = None;
        } else {
            self.skill_editor = Some(editor);
        }
        ui.add_space(8.0);
    }
}

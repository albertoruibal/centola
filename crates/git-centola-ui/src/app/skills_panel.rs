use git_centola_types::{PublicSkill, PublicSkillDocument, SkillRepositoryInfo};

use super::*;

/// State for the Skills page in the sidebar.
#[derive(Debug, Default)]
pub(in crate::app) struct SkillsPageState {
    pub skills: Vec<PublicSkill>,
    pub repositories: Vec<SkillRepositoryInfo>,
    pub loaded: bool,
    pub repositories_loaded: bool,
    pub settings_loaded: bool,
    pub skills_enabled: bool,
    pub allow_editing: bool,
    pub network_allowed: bool,
    /// Skill currently open in the editor, if any.
    pub editor: Option<SkillEditor>,
    pub status: Option<String>,
    pub error: Option<String>,
    pub installing: Option<String>,
    pub pending_delete: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(in crate::app) struct SkillEditor {
    /// Existing skill id, or `None` for a new skill.
    pub id: Option<String>,
    pub name: String,
    pub description: String,
    pub body: String,
    pub loaded: bool,
}

impl SkillEditor {
    pub(in crate::app) fn new_skill() -> Self {
        Self {
            loaded: true,
            ..Self::default()
        }
    }

    pub(in crate::app) fn from_document(document: PublicSkillDocument) -> Self {
        Self {
            id: Some(document.id),
            name: document.name,
            description: document.description,
            body: document.body,
            loaded: true,
        }
    }
}

impl CentolaApp {
    pub(in crate::app) fn open_skills_page(&mut self) {
        if !self.skills.loaded {
            self.send(Command::ListSkills);
        }
        if !self.skills.repositories_loaded {
            self.send(Command::ListSkillRepositories);
        }
        if !self.skills.settings_loaded {
            self.send(Command::GetSettings);
        }
    }

    pub(in crate::app) fn open_skill_editor(&mut self, id: Option<String>) {
        match id {
            Some(id) => {
                self.skills.editor = Some(SkillEditor {
                    id: Some(id.clone()),
                    loaded: false,
                    ..SkillEditor::default()
                });
                self.send(Command::GetSkill { id });
            }
            None => {
                self.skills.editor = Some(SkillEditor::new_skill());
            }
        }
    }

    pub(in crate::app) fn skills_page(&mut self, ui: &mut egui::Ui) {
        let palette = *theme::active_palette(ui);
        let mut actions: Vec<DialogAction> = Vec::new();
        let mut send_commands: Vec<Command> = Vec::new();

        ui.horizontal(|ui| {
            ui.heading("Skills");
            ui.add_space(8.0);
            if ui.button("New skill").clicked() {
                actions.push(DialogAction::OpenSkillEditor { id: None });
            }
            if ui.button("Download skill sets").clicked() {
                send_commands.push(Command::ListSkillRepositories);
                self.skills.status = Some("Choose a repository below to install.".to_owned());
            }
            if ui.button("Reload").clicked() {
                send_commands.push(Command::ListSkills);
                send_commands.push(Command::ListSkillRepositories);
                send_commands.push(Command::GetSettings);
            }
        });
        ui.add_space(8.0);
        let mut skills_enabled = self.skills.skills_enabled;
        let mut allow_editing = self.skills.allow_editing;
        let mut settings_changed = false;
        ui.horizontal(|ui| {
            if ui
                .checkbox(&mut skills_enabled, "Enable skills for the agents")
                .changed()
            {
                if !skills_enabled {
                    allow_editing = false;
                }
                settings_changed = true;
            }
            ui.add_enabled_ui(skills_enabled, |ui| {
                if ui
                    .checkbox(&mut allow_editing, "Allow agents to edit skills")
                    .changed()
                {
                    settings_changed = true;
                }
            });
        });
        if settings_changed {
            self.skills.skills_enabled = skills_enabled;
            self.skills.allow_editing = allow_editing;
            send_commands.push(Command::UpdateSettings {
                patch: Box::new(SettingsPatch {
                    skills: Some(SkillsPatch {
                        enabled: Some(skills_enabled),
                        allow_editing: Some(allow_editing),
                    }),
                    ..SettingsPatch::default()
                }),
            });
        }
        if skills_enabled && allow_editing {
            ui.colored_label(
                palette.warning,
                "Warning: models can save instructions that affect later runs and other agents.",
            );
        }
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(
                "Skills are instruction packs the agents can look up on demand. Enable skills \
                 in Settings → Plugins to expose skill_search and skill_get to the models.",
            )
            .color(palette.text_muted),
        );
        ui.add_space(10.0);

        if let Some(error) = self.skills.error.clone() {
            ui.colored_label(palette.danger, error);
            ui.add_space(6.0);
        }
        if let Some(status) = self.skills.status.clone() {
            ui.colored_label(palette.text_muted, status);
            ui.add_space(6.0);
        }

        if let Some(editor) = self.skills.editor.clone() {
            self.show_skill_editor(ui, &palette, editor, &mut actions, &mut send_commands);
            ui.add_space(14.0);
            ui.separator();
            ui.add_space(10.0);
        }

        ui.label(egui::RichText::new("Installed skills").strong());
        ui.add_space(4.0);
        if self.skills.skills.is_empty() {
            ui.colored_label(
                palette.text_muted,
                "No skills installed yet. Create one above or download a skill set below.",
            );
        } else {
            egui::ScrollArea::vertical()
                .id_salt("skills-list")
                .max_height(260.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for skill in self.skills.skills.clone() {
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
                                if ui
                                    .add(
                                        egui::Label::new(egui::RichText::new(&skill.name).strong())
                                            .sense(egui::Sense::click()),
                                    )
                                    .clicked()
                                {
                                    actions.push(DialogAction::OpenSkillEditor {
                                        id: Some(id.clone()),
                                    });
                                }
                                if !skill.description.is_empty() {
                                    ui.colored_label(palette.text_muted, &skill.description);
                                }
                                ui.colored_label(
                                    palette.text_muted,
                                    format!("{} · {}", skill.id, skill.source),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if self.skills.pending_delete.as_deref() == Some(id.as_str()) {
                                        if ui.button("Confirm remove").clicked() {
                                            actions
                                                .push(DialogAction::DeleteSkill { id: id.clone() });
                                        }
                                        if ui.button("Cancel").clicked() {
                                            self.skills.pending_delete = None;
                                        }
                                    } else if ui.button("Remove").clicked() {
                                        self.skills.pending_delete = Some(id.clone());
                                    }
                                    if ui.button("View / Edit").clicked() {
                                        actions.push(DialogAction::OpenSkillEditor {
                                            id: Some(id.clone()),
                                        });
                                    }
                                },
                            );
                        });
                        ui.add_space(4.0);
                    }
                });
        }

        ui.add_space(14.0);
        ui.separator();
        ui.add_space(10.0);
        ui.label(egui::RichText::new("Download skill sets").strong());
        ui.colored_label(
            palette.text_muted,
            "Install skills from a known repository. Requires network access in Settings → \
             Sandbox. Existing skills with the same id are overwritten.",
        );
        ui.add_space(6.0);
        let mut custom = std::mem::take(&mut self.skills_custom_repo);
        ui.horizontal(|ui| {
            ui.label("Repository:");
            ui.add(
                egui::TextEdit::singleline(&mut custom)
                    .hint_text("owner/repo or https://github.com/owner/repo[@branch]")
                    .desired_width(340.0),
            );
            if ui
                .add_enabled(
                    !custom.trim().is_empty() && self.skills.installing.is_none(),
                    egui::Button::new("Install"),
                )
                .clicked()
            {
                send_commands.push(Command::InstallSkillRepository {
                    repo: custom.trim().to_owned(),
                });
            }
        });
        self.skills_custom_repo = custom;
        ui.add_space(6.0);
        for repo in self.skills.repositories.clone() {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(&repo.name).strong());
                    if !repo.description.is_empty() {
                        ui.colored_label(palette.text_muted, &repo.description);
                    }
                    ui.colored_label(
                        palette.text_muted,
                        format!("{} ({} branch)", repo.url, repo.branch),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let busy = self.skills.installing.is_some();
                    let label = if self.skills.installing.as_deref() == Some(repo.id.as_str()) {
                        "Installing…"
                    } else {
                        "Install"
                    };
                    if ui.add_enabled(!busy, egui::Button::new(label)).clicked() {
                        send_commands.push(Command::InstallSkillRepository {
                            repo: repo.id.clone(),
                        });
                    }
                });
            });
            ui.add_space(4.0);
        }

        for command in send_commands {
            self.send(command);
        }
        self.handle_dialog_actions(ui.ctx(), actions);
    }

    fn show_skill_editor(
        &mut self,
        ui: &mut egui::Ui,
        palette: &theme::Palette,
        mut editor: SkillEditor,
        actions: &mut Vec<DialogAction>,
        _send_commands: &mut Vec<Command>,
    ) {
        let title = if editor.id.is_some() {
            "Edit skill"
        } else {
            "New skill"
        };
        ui.label(egui::RichText::new(title).strong());
        if !editor.loaded {
            ui.colored_label(palette.text_muted, "Loading…");
            return;
        }
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.add(egui::TextEdit::singleline(&mut editor.name).desired_width(320.0));
        });
        ui.horizontal(|ui| {
            ui.label("Description");
            ui.add(egui::TextEdit::singleline(&mut editor.description).desired_width(320.0));
        });
        ui.label("Instructions");
        ui.add(
            egui::TextEdit::multiline(&mut editor.body)
                .desired_rows(10)
                .desired_width(f32::INFINITY)
                .code_editor(),
        );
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
            if ui.button("Close").clicked() {
                actions.push(DialogAction::CloseSkillEditor);
            }
            if let Some(id) = editor.id.clone()
                && ui.button("Remove skill").clicked()
            {
                actions.push(DialogAction::DeleteSkill { id });
            }
        });
        // Keep the in-progress edits when the editor stays open.
        if let Some(current) = self.skills.editor.as_mut()
            && current.loaded
        {
            *current = editor;
        }
    }
}

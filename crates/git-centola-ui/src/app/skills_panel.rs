use git_centola_types::{PublicSkill, PublicSkillDocument, SkillRepositoryInfo};

use super::*;

/// State for the Skills page in the sidebar.
#[derive(Debug, Default)]
pub(in crate::app) struct SkillsPageState {
    pub skills: Vec<PublicSkill>,
    pub repositories: Vec<SkillRepositoryInfo>,
    pub loaded: bool,
    pub repositories_loaded: bool,
    pub network_allowed: bool,
    /// Whether skills are enabled in Settings → Plugins.
    pub skills_enabled: bool,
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

    pub(in crate::app) fn reload_skills_page(&mut self) {
        self.send(Command::ListSkills);
        self.send(Command::ListSkillRepositories);
    }

    pub(in crate::app) fn skills_page(&mut self, ui: &mut egui::Ui) {
        let palette = *theme::active_palette(ui);
        let mut actions: Vec<DialogAction> = Vec::new();

        ui.label(
            egui::RichText::new(
                "Skills are instruction packs the agents can look up on demand. Enable skills \
                 in Settings → Plugins to expose skill_search and skill_get to the models.",
            )
            .color(palette.text_muted),
        );
        ui.add_space(8.0);

        if let Some(error) = self.skills.error.clone() {
            ui.colored_label(palette.danger, error);
            ui.add_space(6.0);
        }
        if let Some(status) = self.skills.status.clone() {
            ui.colored_label(palette.text_muted, status);
            ui.add_space(6.0);
        }

        if let Some(editor) = self.skills.editor.clone() {
            self.show_skill_editor(ui, &palette, editor, &mut actions);
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(10.0);
        }

        self.skills_table(ui, &palette, &mut actions);
        self.handle_dialog_actions(ui.ctx(), actions);
    }

    fn skills_table(
        &mut self,
        ui: &mut egui::Ui,
        palette: &theme::Palette,
        actions: &mut Vec<DialogAction>,
    ) {
        let row_height = ui.spacing().interact_size.y.max(28.0);
        let height = ui.available_height();
        egui::ScrollArea::vertical()
            .id_salt("skills-table")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width();
                let columns = SkillColumns::for_width(width);
                skills_header(ui, &columns, row_height, palette);
                if self.skills.skills.is_empty() {
                    ui.add_space(8.0);
                    ui.colored_label(
                        palette.text_muted,
                        "No skills installed yet. Use New skill or Download skill sets in the \
                         title bar.",
                    );
                    return;
                }
                for (index, skill) in self.skills.skills.clone().into_iter().enumerate() {
                    let id = skill.id.clone();
                    let _ = table_row(
                        ui,
                        row_height,
                        index % 2 == 1,
                        false,
                        egui::Sense::hover(),
                        |row| {
                            let mut enabled = skill.enabled;
                            row.allocate_ui_with_layout(
                                egui::vec2(columns.enabled, row_height),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_min_size(egui::vec2(columns.enabled, row_height));
                                    if ui.checkbox(&mut enabled, "").changed() {
                                        actions.push(DialogAction::SetSkillEnabled {
                                            id: id.clone(),
                                            enabled,
                                        });
                                    }
                                },
                            );
                            let name = table_cell(
                                row,
                                columns.name,
                                row_height,
                                egui::RichText::new(&skill.name).strong(),
                            );
                            if name
                                .interact(egui::Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                actions.push(DialogAction::OpenSkillEditor {
                                    id: Some(id.clone()),
                                });
                            }
                            table_cell_with_tooltip(
                                row,
                                columns.id,
                                row_height,
                                egui::RichText::new(&skill.id).monospace(),
                                skill.id.as_str(),
                            );
                            table_cell_with_tooltip(
                                row,
                                columns.description,
                                row_height,
                                egui::RichText::new(&skill.description).color(palette.text_muted),
                                skill.description.as_str(),
                            );
                            table_cell(
                                row,
                                columns.source,
                                row_height,
                                egui::RichText::new(&skill.source).color(palette.text_muted),
                            );
                            table_actions(row, columns.actions, row_height, |ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if self.skills.pending_delete.as_deref()
                                            == Some(id.as_str())
                                        {
                                            if ui.button("Confirm remove").clicked() {
                                                actions.push(DialogAction::DeleteSkill {
                                                    id: id.clone(),
                                                });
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
                        },
                    );
                }
            });
    }

    fn show_skill_editor(
        &mut self,
        ui: &mut egui::Ui,
        palette: &theme::Palette,
        mut editor: SkillEditor,
        actions: &mut Vec<DialogAction>,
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

struct SkillColumns {
    enabled: f32,
    name: f32,
    id: f32,
    description: f32,
    source: f32,
    actions: f32,
}

impl SkillColumns {
    fn for_width(width: f32) -> Self {
        let spacing = TABLE_SPACING * 5.0;
        let usable = (width - spacing).max(0.0);
        let enabled = 34.0_f32.min(usable * 0.06);
        let id = 130.0_f32.min(usable * 0.14);
        let source = 110.0_f32.min(usable * 0.12);
        let actions = 150.0_f32.min(usable * 0.2);
        let name = 160.0_f32.min(usable * 0.2);
        let description = (usable - enabled - id - source - actions - name).max(0.0);
        Self {
            enabled,
            name,
            id,
            description,
            source,
            actions,
        }
    }
}

fn skills_header(ui: &mut egui::Ui, columns: &SkillColumns, height: f32, palette: &theme::Palette) {
    let response = table_row(ui, height, false, false, egui::Sense::hover(), |row| {
        table_actions(row, columns.enabled, height, |_| {});
        for (label, width) in [
            ("Name", columns.name),
            ("Id", columns.id),
            ("Description", columns.description),
            ("Source", columns.source),
        ] {
            table_cell(row, width, height, egui::RichText::new(label).strong());
        }
        table_actions(row, columns.actions, height, |_| {});
    });
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom(),
        egui::Stroke::new(1.0, palette.border),
    );
}

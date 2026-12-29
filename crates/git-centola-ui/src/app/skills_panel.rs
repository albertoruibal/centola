use std::collections::BTreeSet;

use git_centola_types::{PublicSkill, SkillRepositoryInfo};

use crate::status::StatusMessage;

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
    pub status: Option<String>,
    pub error: Option<String>,
    pub installing: Option<String>,
    /// Skill ids ticked in the table for bulk removal.
    pub selected: BTreeSet<String>,
}

impl SkillsPageState {
    /// Drops selected ids that no longer exist in the table.
    pub(in crate::app) fn retain_selection(&mut self) {
        let skills = &self.skills;
        self.selected
            .retain(|id| skills.iter().any(|skill| &skill.id == id));
    }

    /// Whether every row in the table is selected.
    pub(in crate::app) fn all_selected(&self) -> bool {
        !self.skills.is_empty()
            && self
                .skills
                .iter()
                .all(|skill| self.selected.contains(&skill.id))
    }

    /// Ticks or clears every row in the table.
    pub(in crate::app) fn set_all_selected(&mut self, selected: bool) {
        self.selected.clear();
        if selected {
            self.selected
                .extend(self.skills.iter().map(|skill| skill.id.clone()));
        }
    }

    /// Ids of the rows currently ticked, in table order.
    pub(in crate::app) fn selected_ids(&self) -> Vec<String> {
        self.skills
            .iter()
            .filter(|skill| self.selected.contains(&skill.id))
            .map(|skill| skill.id.clone())
            .collect()
    }

    /// Message for the Skills status bar. Errors take precedence over the last
    /// action notice, like the git status bar.
    pub(in crate::app) fn status_message(&self) -> Option<StatusMessage> {
        if let Some(error) = &self.error {
            Some(StatusMessage::error(error.clone()))
        } else {
            self.status
                .as_ref()
                .map(|status| StatusMessage::info(status.clone()))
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

    /// Opens the skill editor popup. Existing skills fetch their body first.
    pub(in crate::app) fn open_skill_editor(&mut self, id: Option<String>) {
        self.dialogs.skill_editor.start(id.clone());
        if let Some(id) = id {
            self.send(Command::GetSkill { id });
        }
    }

    pub(in crate::app) fn reload_skills_page(&mut self) {
        self.send(Command::ListSkills);
        self.send(Command::ListSkillRepositories);
    }

    /// Asks for confirmation before removing one or more skills.
    pub(in crate::app) fn confirm_delete_skills(&mut self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let (title, message, confirm_label) = match ids.as_slice() {
            [id] => (
                "Remove skill?".to_owned(),
                format!("Remove skill \"{id}\"? This deletes its SKILL.md from the skill store."),
                "Remove".to_owned(),
            ),
            _ => (
                format!("Remove {} skills?", ids.len()),
                format!(
                    "Remove {} skills? This deletes their SKILL.md files from the skill store.",
                    ids.len()
                ),
                format!("Remove {}", ids.len()),
            ),
        };
        self.dialogs.confirm.ask(
            title,
            message,
            confirm_label,
            true,
            None,
            ConfirmIntent::DeleteSkills { ids },
        );
    }

    pub(in crate::app) fn skills_page(&mut self, ui: &mut egui::Ui) {
        let palette = *theme::active_palette(ui);
        let mut actions: Vec<DialogAction> = Vec::new();
        self.skills.retain_selection();

        controls::show_status_bar_panel(
            ui,
            egui::Panel::bottom(ui.scope_id().with("skills-status-bar")).resizable(false),
            &palette,
            |ui| self.skills_status_bar(ui),
        );

        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(18, 14))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Skills are instruction packs the agents can look up on demand. Each \
                         repository's .agents/skills directory is searched first, then the global \
                         store shown here. Enable skills in Settings → Plugins to expose \
                         skill_search and skill_get to the models.",
                    )
                    .color(palette.text_muted),
                );
                ui.add_space(8.0);

                self.skills_toolbar(ui, &palette, &mut actions);
                self.skills_table(ui, &palette, &mut actions);
                self.handle_dialog_actions(ui.ctx(), actions);
            });
    }

    /// Status bar for the Skills page: the same frame, height, font, and
    /// message position as the git, agent, and editor status bars.
    fn skills_status_bar(&mut self, ui: &mut egui::Ui) {
        controls::status_bar_row(ui, |ui| {
            if self.skills.installing.is_some() {
                ui.add(egui::Spinner::new().size(theme::STATUS_FONT_SIZE));
            }
            if let Some(message) = self.skills.status_message() {
                controls::status_message(ui, &message);
            }
        });
    }

    /// Selection summary plus the bulk remove button for ticked rows.
    fn skills_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        palette: &theme::Palette,
        actions: &mut Vec<DialogAction>,
    ) {
        let selected = self.skills.selected.len();
        let row_height = ui.spacing().interact_size.y.max(28.0);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), row_height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let mut all = self.skills.all_selected();
                if ui
                    .checkbox(&mut all, "Select all")
                    .on_hover_text("Select every skill in the table")
                    .changed()
                {
                    self.skills.set_all_selected(all);
                }
                if selected > 0 {
                    ui.label(
                        egui::RichText::new(format!("{selected} selected"))
                            .color(palette.text_muted),
                    );
                    if crate::widgets::controls::secondary_button(ui, "Enable all")
                        .on_hover_text("Enable every selected skill for the agents")
                        .clicked()
                    {
                        actions.push(DialogAction::SetSkillsEnabled {
                            ids: self.skills.selected_ids(),
                            enabled: true,
                        });
                    }
                    if crate::widgets::controls::secondary_button(ui, "Disable all")
                        .on_hover_text("Disable every selected skill for the agents")
                        .clicked()
                    {
                        actions.push(DialogAction::SetSkillsEnabled {
                            ids: self.skills.selected_ids(),
                            enabled: false,
                        });
                    }
                    if crate::widgets::controls::danger_button(ui, "Remove selected").clicked() {
                        actions.push(DialogAction::DeleteSkills {
                            ids: self.skills.selected_ids(),
                        });
                    }
                }
            },
        );
        ui.add_space(6.0);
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
                            let mut selected = self.skills.selected.contains(&id);
                            row.allocate_ui_with_layout(
                                egui::vec2(columns.select, row_height),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_min_size(egui::vec2(columns.select, row_height));
                                    if ui
                                        .checkbox(&mut selected, "")
                                        .on_hover_text("Select this skill")
                                        .changed()
                                    {
                                        if selected {
                                            self.skills.selected.insert(id.clone());
                                        } else {
                                            self.skills.selected.remove(&id);
                                        }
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
                                        if ui.button("View").clicked() {
                                            actions.push(DialogAction::OpenSkillEditor {
                                                id: Some(id.clone()),
                                            });
                                        }
                                    },
                                );
                            });
                            let mut enabled = skill.enabled;
                            row.allocate_ui_with_layout(
                                egui::vec2(columns.enabled, row_height),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_min_size(egui::vec2(columns.enabled, row_height));
                                    if ui
                                        .checkbox(&mut enabled, "")
                                        .on_hover_text("Enable this skill for the agents")
                                        .changed()
                                    {
                                        actions.push(DialogAction::SetSkillEnabled {
                                            id: id.clone(),
                                            enabled,
                                        });
                                    }
                                },
                            );
                        },
                    );
                }
            });
    }
}

struct SkillColumns {
    select: f32,
    name: f32,
    id: f32,
    description: f32,
    source: f32,
    actions: f32,
    enabled: f32,
}

impl SkillColumns {
    fn for_width(width: f32) -> Self {
        let spacing = TABLE_SPACING * 6.0;
        let usable = (width - spacing).max(0.0);
        let select = 34.0_f32.min(usable * 0.05);
        let enabled = 78.0_f32.min(usable * 0.11);
        let id = 115.0_f32.min(usable * 0.14);
        let source = 240.0_f32.min(usable * 0.28);
        let actions = 96.0_f32.min(usable * 0.14);
        let name = 150.0_f32.min(usable * 0.19);
        let description = (usable - select - enabled - id - source - actions - name).max(0.0);
        Self {
            select,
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
        table_actions(row, columns.select, height, |_| {});
        for (label, width) in [
            ("Name", columns.name),
            ("Id", columns.id),
            ("Description", columns.description),
            ("Source", columns.source),
        ] {
            table_cell(row, width, height, egui::RichText::new(label).strong());
        }
        table_actions(row, columns.actions, height, |_| {});
        table_cell(
            row,
            columns.enabled,
            height,
            egui::RichText::new("Enabled").strong(),
        );
    });
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom(),
        egui::Stroke::new(1.0, palette.border),
    );
}

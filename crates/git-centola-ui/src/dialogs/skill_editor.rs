use eframe::egui;
use git_centola_types::PublicSkillDocument;

use super::{DialogAction, header};

/// Modal editor for creating or editing a stored skill.
///
/// The form lives in a scroll area sized to the window so a long skill body
/// never pushes the footer (or the close button) out of the popup.
#[derive(Debug, Default)]
pub struct SkillEditorDialog {
    pub open: bool,
    /// Existing skill id, or `None` for a new skill.
    pub id: Option<String>,
    pub name: String,
    pub description: String,
    pub body: String,
    pub loaded: bool,
    pub status: String,
    pub error: String,
    focus_on_open: bool,
}

impl SkillEditorDialog {
    /// Opens the editor. Existing ids load their body asynchronously with
    /// [`Command::GetSkill`](git_centola_types::Command::GetSkill).
    pub fn start(&mut self, id: Option<String>) {
        self.open = true;
        self.id = id;
        self.name.clear();
        self.description.clear();
        self.body.clear();
        self.status.clear();
        self.error.clear();
        self.loaded = self.id.is_none();
        self.focus_on_open = self.loaded;
    }

    pub fn load(&mut self, document: Option<PublicSkillDocument>) {
        if !self.open || self.loaded {
            return;
        }
        match document {
            Some(document) if self.id.as_deref() == Some(document.id.as_str()) => {
                self.name = document.name;
                self.description = document.description;
                self.body = document.body;
                self.status.clear();
                self.error.clear();
                self.loaded = true;
                self.focus_on_open = true;
            }
            Some(_) => {}
            None => {
                self.loaded = true;
                self.error = "That skill no longer exists.".to_owned();
            }
        }
    }

    pub fn fail(&mut self, message: String) {
        if !self.open {
            return;
        }
        self.loaded = true;
        self.status.clear();
        self.error = message;
    }

    pub fn saved(&mut self, message: String) {
        self.close();
        self.status = message;
        self.error.clear();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.status.clear();
        self.error.clear();
        self.focus_on_open = false;
    }

    fn can_save(&self) -> bool {
        self.loaded && !self.name.trim().is_empty() && !self.body.trim().is_empty()
    }

    fn submit(&mut self) -> Option<DialogAction> {
        if !self.can_save() {
            return None;
        }
        self.error.clear();
        self.status = "Saving…".to_owned();
        Some(DialogAction::SaveSkill {
            id: self.id.clone(),
            name: self.name.trim().to_owned(),
            description: self.description.trim().to_owned(),
            body: self.body.clone(),
        })
    }

    fn show_fields(&mut self, ui: &mut egui::Ui, scroll_height: f32) {
        egui::ScrollArea::vertical()
            .id_salt("skill-editor-body")
            .auto_shrink([false, false])
            .max_height(scroll_height)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                egui::Grid::new("skill-editor-fields")
                    .num_columns(2)
                    .spacing([10.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Name");
                        let name = ui.add(
                            egui::TextEdit::singleline(&mut self.name)
                                .desired_width(f32::INFINITY)
                                .hint_text("Skill name"),
                        );
                        super::focus_on_open(&name, &mut self.focus_on_open);
                        ui.end_row();
                        ui.label("Description");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.description)
                                .desired_width(f32::INFINITY)
                                .hint_text("When should the agents reach for this skill?"),
                        );
                        ui.end_row();
                    });
                ui.add_space(4.0);
                ui.label("Instructions");
                ui.add(
                    egui::TextEdit::multiline(&mut self.body)
                        .id_salt("skill-editor-instructions")
                        .desired_rows(12)
                        .desired_width(f32::INFINITY)
                        .code_editor()
                        .hint_text("Instructions the model reads when the skill is loaded"),
                );
            });
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let screen = ctx.content_rect();
        let width = (screen.width() - 120.0).clamp(360.0, 720.0);
        let scroll_height = (screen.height() - 260.0).max(120.0);
        let response = super::show_modal(ctx, egui::Id::unique("skill-editor-dialog"), |ui| {
            ui.set_width(width);
            let title = if self.id.is_some() {
                "Edit skill"
            } else {
                "New skill"
            };
            let subtitle = if self.id.is_some() {
                "Changes are written to the skill's SKILL.md."
            } else {
                "Skills are instruction packs the agents load on demand."
            };
            close = header(ui, title, subtitle);
            if !self.loaded {
                ui.weak("Loading…");
                return;
            }
            self.show_fields(ui, scroll_height);
            let message = if self.error.is_empty() {
                self.status.clone()
            } else {
                String::new()
            };
            if !self.error.is_empty() {
                ui.colored_label(crate::theme::active_palette(ui).danger, self.error.clone());
            }
            let mut remove = false;
            let mut save = false;
            super::footer_bar(ui, &message, |ui| {
                let save_clicked = ui
                    .add_enabled_ui(self.can_save(), |ui| {
                        crate::widgets::controls::primary_button(ui, "Save")
                    })
                    .inner
                    .clicked();
                if save_clicked {
                    save = true;
                }
                if crate::widgets::controls::secondary_button(ui, "Cancel").clicked() {
                    close = true;
                }
                if self.id.is_some()
                    && crate::widgets::controls::danger_button(ui, "Remove skill").clicked()
                {
                    remove = true;
                }
            });
            if remove && let Some(id) = self.id.clone() {
                actions.push(DialogAction::DeleteSkill { id });
            }
            if save && let Some(action) = self.submit() {
                actions.push(action);
            }
        });
        if close || response.should_close() {
            self.close();
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_to_save_without_name_or_body() {
        let mut dialog = SkillEditorDialog::default();
        dialog.start(None);
        dialog.name = "Review".to_owned();
        assert!(dialog.submit().is_none());
        dialog.body = "Check the diff.".to_owned();
        assert!(matches!(
            dialog.submit(),
            Some(DialogAction::SaveSkill { id: None, .. })
        ));
    }

    #[test]
    fn loads_only_the_skill_being_edited() {
        let mut dialog = SkillEditorDialog::default();
        dialog.start(Some("review".to_owned()));
        assert!(!dialog.loaded);
        dialog.load(Some(PublicSkillDocument {
            id: "other".to_owned(),
            name: "Other".to_owned(),
            body: "x".to_owned(),
            ..PublicSkillDocument::default()
        }));
        assert!(!dialog.loaded);
        dialog.load(Some(PublicSkillDocument {
            id: "review".to_owned(),
            name: "Code review".to_owned(),
            body: "Check the diff.".to_owned(),
            ..PublicSkillDocument::default()
        }));
        assert!(dialog.loaded);
        assert_eq!(dialog.name, "Code review");
    }

    #[test]
    fn reports_a_missing_skill() {
        let mut dialog = SkillEditorDialog::default();
        dialog.start(Some("gone".to_owned()));
        dialog.load(None);
        assert!(dialog.loaded);
        assert!(dialog.error.contains("no longer exists"));
    }

    #[test]
    fn command_failure_stops_loading_and_shows_the_error() {
        let mut dialog = SkillEditorDialog::default();
        dialog.start(Some("broken".to_owned()));
        dialog.fail("could not read skill".to_owned());
        assert!(dialog.loaded);
        assert_eq!(dialog.error, "could not read skill");
    }
}

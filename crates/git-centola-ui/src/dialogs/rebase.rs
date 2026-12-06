use std::collections::HashMap;

use eframe::egui;
use git_centola_types::{RebaseAction, RebasePlan, RebaseTodoItem};

use super::{DialogAction, footer, header};

#[derive(Debug, Clone)]
pub struct RebaseEdit {
    pub hash: String,
    pub subject: String,
    pub author: String,
    pub timestamp: i64,
    pub action: RebaseAction,
    pub message: String,
}

impl RebaseEdit {
    fn from_item(item: &git_centola_types::RebasePlanItem) -> Self {
        Self {
            hash: item.hash.clone(),
            subject: item.subject.clone(),
            author: item.author.clone(),
            timestamp: item.timestamp,
            action: RebaseAction::Pick,
            message: String::new(),
        }
    }

    fn into_todo(self) -> RebaseTodoItem {
        RebaseTodoItem {
            hash: self.hash,
            subject: self.subject,
            author: self.author,
            timestamp: self.timestamp,
            action: self.action,
            message: (!self.message.trim().is_empty()).then(|| self.message.trim().to_owned()),
        }
    }
}

#[derive(Debug, Default)]
pub struct RebaseDialog {
    pub open: bool,
    pub onto: String,
    pub plan: Option<RebasePlan>,
    pub edits: Vec<RebaseEdit>,
    pub status: String,
}

impl RebaseDialog {
    pub fn start(&mut self, onto: String) {
        self.open = true;
        self.onto = onto;
        self.plan = None;
        self.edits.clear();
        self.status.clear();
    }

    pub fn load_plan(&mut self, plan: RebasePlan) {
        self.open = true;
        self.onto = plan.onto.clone();
        let previous: HashMap<String, RebaseEdit> = self
            .edits
            .drain(..)
            .map(|edit| (edit.hash.clone(), edit))
            .collect();
        self.edits = plan
            .items
            .iter()
            .map(|item| {
                let mut edit = previous
                    .get(&item.hash)
                    .cloned()
                    .unwrap_or_else(|| RebaseEdit::from_item(item));
                edit.subject = item.subject.clone();
                edit.author = item.author.clone();
                edit.timestamp = item.timestamp;
                edit
            })
            .collect();
        self.plan = Some(plan);
        self.status.clear();
    }

    fn submit(&mut self) -> Option<DialogAction> {
        let onto = self.onto.trim().to_owned();
        if onto.is_empty() {
            self.status = "Rebase target is required".to_owned();
            return None;
        }
        if self.edits.is_empty() {
            self.status = "Load a plan with at least one commit".to_owned();
            return None;
        }
        let items = self
            .edits
            .clone()
            .into_iter()
            .map(RebaseEdit::into_todo)
            .collect();
        self.open = false;
        Some(DialogAction::ExecuteRebase { onto, items })
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("rebase-dialog"), |ui| {
            ui.set_width(620.0);
            close = header(ui, "Interactive rebase", "Replay commits onto a new base.");
            ui.horizontal(|ui| {
                ui.label("Onto");
                ui.text_edit_singleline(&mut self.onto);
                if ui.button("Load plan").clicked() {
                    let onto = self.onto.trim().to_owned();
                    if onto.is_empty() {
                        self.status = "Rebase target is required".to_owned();
                    } else {
                        self.status = "Loading plan…".to_owned();
                        actions.push(DialogAction::LoadRebasePlan { onto });
                    }
                }
            });
            if let Some(plan) = &self.plan {
                ui.weak(format!(
                    "{} commit(s) to replay onto {} — oldest first",
                    self.edits.len(),
                    super::short(&plan.onto, 8)
                ));
            }
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .id_salt("rebase-todo")
                .show(ui, |ui| {
                    for edit in &mut self.edits {
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt(("rebase-action", &edit.hash))
                                .selected_text(action_label(edit.action))
                                .show_ui(ui, |ui| {
                                    for action in [
                                        RebaseAction::Pick,
                                        RebaseAction::Reword,
                                        RebaseAction::Squash,
                                        RebaseAction::Drop,
                                    ] {
                                        ui.selectable_value(
                                            &mut edit.action,
                                            action,
                                            action_label(action),
                                        );
                                    }
                                });
                            ui.monospace(super::short(&edit.hash, 8));
                            ui.label(&edit.subject);
                        });
                        if matches!(edit.action, RebaseAction::Reword | RebaseAction::Squash) {
                            ui.add(
                                egui::TextEdit::singleline(&mut edit.message)
                                    .hint_text("new message")
                                    .desired_width(f32::INFINITY),
                            );
                        }
                    }
                });
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            let enabled = self.plan.is_some() && !self.edits.is_empty();
            if let Some(confirmed) = footer(ui, "Cancel", "Rebase", enabled) {
                if confirmed {
                    if let Some(action) = self.submit() {
                        actions.push(action);
                    }
                } else {
                    close = true;
                }
            }
        });
        if close || response.should_close() {
            self.open = false;
        }
        actions
    }
}

fn action_label(action: RebaseAction) -> &'static str {
    match action {
        RebaseAction::Pick => "pick",
        RebaseAction::Reword => "reword",
        RebaseAction::Squash => "squash",
        RebaseAction::Drop => "drop",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use git_centola_types::RebasePlanItem;

    fn plan() -> RebasePlan {
        RebasePlan {
            onto: "abc123".to_owned(),
            items: vec![
                RebasePlanItem {
                    hash: "111".to_owned(),
                    subject: "first".to_owned(),
                    author: "A".to_owned(),
                    timestamp: 1,
                },
                RebasePlanItem {
                    hash: "222".to_owned(),
                    subject: "second".to_owned(),
                    author: "B".to_owned(),
                    timestamp: 2,
                },
            ],
        }
    }

    #[test]
    fn loads_a_plan_and_submits_the_edited_todo() {
        let mut dialog = RebaseDialog::default();
        dialog.start("HEAD~1".to_owned());
        dialog.load_plan(plan());
        assert_eq!(dialog.edits.len(), 2);
        dialog.edits[0].action = RebaseAction::Reword;
        dialog.edits[0].message = "new message".to_owned();
        dialog.edits[1].action = RebaseAction::Drop;
        match dialog.submit() {
            Some(DialogAction::ExecuteRebase { onto, items }) => {
                assert_eq!(onto, "abc123");
                assert_eq!(items.len(), 2);
                assert_eq!(items[0].action, RebaseAction::Reword);
                assert_eq!(items[0].message.as_deref(), Some("new message"));
                assert_eq!(items[1].action, RebaseAction::Drop);
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }

    #[test]
    fn reloading_preserves_edits_for_the_same_hashes() {
        let mut dialog = RebaseDialog::default();
        dialog.start("HEAD~1".to_owned());
        dialog.load_plan(plan());
        dialog.edits[1].action = RebaseAction::Squash;
        dialog.load_plan(plan());
        assert_eq!(dialog.edits[1].action, RebaseAction::Squash);
    }

    #[test]
    fn refuses_to_submit_without_a_plan() {
        let mut dialog = RebaseDialog::default();
        dialog.start("HEAD~1".to_owned());
        assert!(dialog.submit().is_none());
        assert_eq!(dialog.status, "Load a plan with at least one commit");
    }
}

use std::path::PathBuf;

use eframe::egui;

use super::{DialogAction, PromptIntent, footer, header};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeInputIntent {
    Move { path: PathBuf },
    Lock { path: PathBuf },
}

#[derive(Debug, Default)]
pub struct WorktreeInputDialog {
    pub open: bool,
    pub title: String,
    pub label: String,
    pub value: String,
    pub status: String,
    pub intent: Option<WorktreeInputIntent>,
}

impl WorktreeInputDialog {
    pub fn start(
        &mut self,
        intent: WorktreeInputIntent,
        title: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<String>,
    ) {
        self.open = true;
        self.title = title.into();
        self.label = label.into();
        self.value = value.into();
        self.status.clear();
        self.intent = Some(intent);
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("worktree-input-dialog"), |ui| {
            ui.set_width(440.0);
            close = header(ui, &self.title, "Worktree");
            ui.label(&self.label);
            ui.add(egui::TextEdit::singleline(&mut self.value).desired_width(f32::INFINITY));
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            let enabled = !self.value.trim().is_empty();
            if let Some(confirmed) = footer(ui, "Cancel", "OK", enabled) {
                if confirmed {
                    let intent = match self.intent.clone() {
                        Some(WorktreeInputIntent::Move { path }) => {
                            Some(PromptIntent::MoveWorktree { path })
                        }
                        Some(WorktreeInputIntent::Lock { path }) => {
                            Some(PromptIntent::LockWorktree { path })
                        }
                        None => None,
                    };
                    if let Some(intent) = intent {
                        actions.push(DialogAction::Prompt {
                            intent,
                            value: self.value.trim().to_owned(),
                        });
                        self.open = false;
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

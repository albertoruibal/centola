use std::path::PathBuf;

use eframe::egui;

use super::{DialogAction, header};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptIntent {
    RenameBranch {
        name: String,
    },
    RenameRemoteBranch {
        remote: String,
        name: String,
    },
    MoveWorktree {
        path: PathBuf,
    },
    LockWorktree {
        path: PathBuf,
    },
    EditCommitFile {
        id: String,
    },
    CreateExplorerEntry {
        worktree: PathBuf,
        parent: String,
        is_dir: bool,
    },
    RenameExplorerEntry {
        worktree: PathBuf,
        path: String,
    },
    /// Set or replace the coder web interface access token.
    WebToken,
}

#[derive(Debug, Default)]
pub struct PromptDialog {
    pub open: bool,
    pub title: String,
    pub label: String,
    pub value: String,
    pub status: String,
    pub intent: Option<PromptIntent>,
    focus_on_open: bool,
}

impl PromptDialog {
    pub fn start(
        &mut self,
        title: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<String>,
        intent: PromptIntent,
    ) {
        self.open = true;
        self.title = title.into();
        self.label = label.into();
        self.value = value.into();
        self.status.clear();
        self.intent = Some(intent);
        self.focus_on_open = true;
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("prompt-dialog"), |ui| {
            ui.set_width(420.0);
            close = header(ui, &self.title, "");
            ui.label(&self.label);
            let response =
                ui.add(egui::TextEdit::singleline(&mut self.value).desired_width(f32::INFINITY));
            super::focus_on_open(&response, &mut self.focus_on_open);
            let enter =
                response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let optional = matches!(self.intent, Some(PromptIntent::LockWorktree { .. }));
            let enabled = optional || !self.value.trim().is_empty();
            let footer_outcome = super::footer_status(ui, &self.status, "Cancel", "OK", enabled);
            let submitted = (enter && enabled) || footer_outcome == Some(true);
            if submitted {
                if let Some(intent) = self.intent.clone() {
                    actions.push(DialogAction::Prompt {
                        intent,
                        value: self.value.trim().to_owned(),
                    });
                    self.open = false;
                }
            } else if footer_outcome == Some(false) {
                close = true;
            }
        });
        if close || response.should_close() {
            self.open = false;
        }
        actions
    }
}

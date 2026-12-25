use std::path::PathBuf;

use eframe::egui;
use git_centola_types::RepoId;

use super::{DialogAction, footer, footer_danger, header};
use crate::agent::{AgentKey, AgentWindowKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmIntent {
    DeleteBranch {
        name: String,
        force: bool,
        remote: bool,
    },
    DeleteTag {
        name: String,
    },
    DeleteStash {
        selector: String,
    },
    RemoveWorktree {
        path: PathBuf,
        force: bool,
    },
    RemoveRemote {
        name: String,
    },
    HardReset {
        target: String,
    },
    RevertPaths {
        paths: Vec<String>,
    },
    ForcePush {
        remote: String,
        branch: String,
    },
    MergeAgentSession {
        key: AgentKey,
        job_id: String,
    },
    RebaseAgentSession {
        key: AgentKey,
        job_id: String,
    },
    FixAgentRebaseConflicts {
        key: AgentKey,
        job_id: String,
    },
    DeleteSavedSession {
        repo: RepoId,
        id: String,
        window: AgentWindowKind,
    },
    CloseEditorTab {
        key: crate::editor::EditorKey,
    },
    DeleteExplorerEntry {
        worktree: PathBuf,
        path: String,
        is_dir: bool,
    },
    Generic,
}

#[derive(Debug, Default)]
pub struct ConfirmDialog {
    pub open: bool,
    pub title: String,
    pub message: String,
    pub warning: String,
    pub danger: bool,
    pub confirm_label: String,
    pub intent: Option<ConfirmIntent>,
}

impl ConfirmDialog {
    pub fn ask(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        confirm_label: impl Into<String>,
        danger: bool,
        warning: Option<String>,
        intent: ConfirmIntent,
    ) {
        if self.open {
            return;
        }
        self.open = true;
        self.title = title.into();
        self.message = message.into();
        self.warning = warning.unwrap_or_default();
        self.danger = danger;
        self.confirm_label = confirm_label.into();
        self.intent = Some(intent);
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("confirm-dialog"), |ui| {
            ui.set_width(440.0);
            close = header(ui, &self.title, &self.message);
            if !self.warning.is_empty() {
                egui::Frame::new()
                    .fill(crate::theme::active_palette(ui).danger.gamma_multiply(0.12))
                    .inner_margin(8)
                    .corner_radius(4.0)
                    .show(ui, |ui| {
                        ui.colored_label(crate::theme::active_palette(ui).danger, &self.warning);
                    });
            }
            let label = if self.confirm_label.is_empty() {
                "Confirm"
            } else {
                &self.confirm_label
            };
            let outcome = if self.danger {
                footer_danger(ui, "Cancel", label, true)
            } else {
                footer(ui, "Cancel", label, true)
            };
            if let Some(confirmed) = outcome {
                if confirmed {
                    if let Some(intent) = self.intent.take() {
                        actions.push(DialogAction::Confirm(intent));
                    }
                    self.open = false;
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

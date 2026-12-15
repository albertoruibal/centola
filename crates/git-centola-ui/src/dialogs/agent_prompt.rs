use eframe::egui;
use git_centola_types::{AgentTaskMode, RepoId};

use super::{DialogAction, footer_status, header};
use crate::agent::AgentKey;

/// Where a confirmed prompt editor should start work. The prompt text is kept
/// separately so the dialog can stay a plain text editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentPromptIntent {
    CoderStart {
        repo: RepoId,
        key: AgentKey,
        mode: AgentTaskMode,
        base_ref: Option<String>,
        network_allowed: Option<bool>,
        mount_git: Option<bool>,
        test_command: Option<String>,
    },
    CommitReview {
        repo: RepoId,
        hash: String,
    },
    CompareReview {
        repo: RepoId,
        base: String,
        head: String,
    },
    MergeRequestReview {
        repo: RepoId,
        tab: usize,
        iid: u64,
    },
    ConflictFix {
        repo: RepoId,
        path: String,
        provider_id: Option<String>,
    },
}

/// Edits the initial prompt of a coder or reviewer task before it is sent.
#[derive(Debug, Default)]
pub struct AgentPromptDialog {
    pub open: bool,
    pub title: String,
    pub subtitle: String,
    pub hint: String,
    pub text: String,
    pub intent: Option<AgentPromptIntent>,
    focus_on_open: bool,
}

impl AgentPromptDialog {
    pub fn start(
        &mut self,
        intent: AgentPromptIntent,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        hint: impl Into<String>,
        text: impl Into<String>,
    ) {
        self.open = true;
        self.title = title.into();
        self.subtitle = subtitle.into();
        self.hint = hint.into();
        self.text = text.into();
        self.intent = Some(intent);
        self.focus_on_open = true;
    }

    fn confirm_label(&self) -> &'static str {
        match &self.intent {
            Some(AgentPromptIntent::CoderStart { .. } | AgentPromptIntent::ConflictFix { .. }) => {
                "Start"
            }
            _ => "Start review",
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let confirm = self.confirm_label();
        let response = super::show_modal(ctx, egui::Id::unique("agent-prompt-dialog"), |ui| {
            ui.set_width(640.0);
            close = header(ui, &self.title, &self.subtitle);
            if !self.hint.is_empty() {
                ui.weak(&self.hint);
            }
            let response = ui.add(
                egui::TextEdit::multiline(&mut self.text)
                    .desired_rows(10)
                    .desired_width(f32::INFINITY)
                    .hint_text("Describe the task or instructions for this run"),
            );
            super::focus_on_open(&response, &mut self.focus_on_open);
            let enabled = !self.text.trim().is_empty();
            if let Some(confirmed) = footer_status(ui, "", "Cancel", confirm, enabled) {
                if confirmed {
                    if let Some(intent) = self.intent.clone() {
                        actions.push(DialogAction::AgentPrompt {
                            intent,
                            text: self.text.trim().to_owned(),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn dialog(intent: AgentPromptIntent) -> AgentPromptDialog {
        let mut dialog = AgentPromptDialog::default();
        dialog.start(intent, "Title", "Subtitle", "Hint", "Prompt text");
        dialog
    }

    #[test]
    fn start_populates_the_editor() {
        let dialog = dialog(AgentPromptIntent::CommitReview {
            repo: RepoId(1),
            hash: "abc".to_owned(),
        });
        assert!(dialog.open);
        assert_eq!(dialog.title, "Title");
        assert_eq!(dialog.subtitle, "Subtitle");
        assert_eq!(dialog.hint, "Hint");
        assert_eq!(dialog.text, "Prompt text");
        assert_eq!(dialog.confirm_label(), "Start review");
    }

    #[test]
    fn coder_and_conflict_intents_start_rather_than_review() {
        let coder = dialog(AgentPromptIntent::CoderStart {
            repo: RepoId(1),
            key: AgentKey(2),
            mode: AgentTaskMode::Build,
            base_ref: None,
            network_allowed: None,
            mount_git: None,
            test_command: None,
        });
        assert_eq!(coder.confirm_label(), "Start");

        let conflict = dialog(AgentPromptIntent::ConflictFix {
            repo: RepoId(1),
            path: "src/lib.rs".to_owned(),
            provider_id: None,
        });
        assert_eq!(conflict.confirm_label(), "Start");
    }
}

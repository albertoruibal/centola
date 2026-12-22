use eframe::egui;

use super::{DialogAction, footer_status, header};

#[derive(Debug, Default)]
pub struct CommitMessageDialog {
    pub open: bool,
    pub id: String,
    pub short_id: String,
    pub message: String,
    pub status: String,
    pub blocker: String,
    pub warning: String,
    loading: bool,
    focus_on_open: bool,
}

impl CommitMessageDialog {
    pub fn start(&mut self, id: String, short_id: String) {
        self.open = true;
        self.id = id;
        self.short_id = short_id;
        self.message.clear();
        self.status = "Loading message…".to_owned();
        self.blocker.clear();
        self.warning.clear();
        self.loading = true;
        self.focus_on_open = true;
    }

    pub fn load(&mut self, id: String, message: String) {
        if !self.open || self.id != id {
            return;
        }
        self.message = message;
        self.loading = false;
        self.status.clear();
    }

    pub fn fail(&mut self, message: String) {
        if !self.open {
            return;
        }
        self.loading = false;
        self.status = message;
    }

    pub fn check(&mut self, id: String, blocker: Option<String>, warning: Option<String>) {
        if !self.open || self.id != id {
            return;
        }
        self.blocker = blocker.unwrap_or_default();
        self.warning = warning.unwrap_or_default();
    }

    fn submit(&mut self) -> Option<DialogAction> {
        if self.loading || !self.blocker.is_empty() {
            return None;
        }
        let message = self.message.trim().to_owned();
        if message.is_empty() {
            self.status = "Commit message cannot be empty".to_owned();
            return None;
        }
        self.open = false;
        Some(DialogAction::EditCommitMessage {
            id: self.id.clone(),
            message,
        })
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("commit-message-dialog"), |ui| {
            ui.set_width(620.0);
            close = header(
                ui,
                "Edit commit message",
                &format!(
                    "Reword {} — this rewrites the commits after it on the current branch.",
                    self.short_id
                ),
            );
            let palette = crate::theme::active_palette(ui);
            if !self.blocker.is_empty() {
                egui::Frame::new()
                    .fill(palette.danger.gamma_multiply(0.12))
                    .inner_margin(8)
                    .corner_radius(4.0)
                    .show(ui, |ui| {
                        ui.colored_label(
                            palette.danger,
                            format!("This commit message cannot be edited: {}", self.blocker),
                        );
                    });
                ui.add_space(4.0);
            }
            if !self.warning.is_empty() {
                egui::Frame::new()
                    .fill(palette.warning.gamma_multiply(0.12))
                    .inner_margin(8)
                    .corner_radius(4.0)
                    .show(ui, |ui| {
                        ui.colored_label(palette.warning, &self.warning);
                    });
                ui.add_space(4.0);
            }
            ui.label("Commit message");
            let response = ui.add(
                egui::TextEdit::multiline(&mut self.message)
                    .desired_rows(8)
                    .desired_width(f32::INFINITY)
                    .hint_text("What changed?"),
            );
            super::focus_on_open(&response, &mut self.focus_on_open);
            let enabled =
                !self.loading && self.blocker.is_empty() && !self.message.trim().is_empty();
            if let Some(confirmed) = footer_status(ui, &self.status, "Cancel", "Save", enabled) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submits_the_edited_message() {
        let mut dialog = CommitMessageDialog::default();
        dialog.start("abc".to_owned(), "abc1234".to_owned());
        dialog.load("abc".to_owned(), "old message".to_owned());
        dialog.message = "new message\n\nwith a body".to_owned();
        match dialog.submit() {
            Some(DialogAction::EditCommitMessage { id, message }) => {
                assert_eq!(id, "abc");
                assert_eq!(message, "new message\n\nwith a body");
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }

    #[test]
    fn refuses_to_submit_an_empty_message() {
        let mut dialog = CommitMessageDialog::default();
        dialog.start("abc".to_owned(), "abc1234".to_owned());
        dialog.load("abc".to_owned(), "old message".to_owned());
        dialog.message = "   ".to_owned();
        assert!(dialog.submit().is_none());
        assert_eq!(dialog.status, "Commit message cannot be empty");
    }

    #[test]
    fn ignores_messages_for_another_commit() {
        let mut dialog = CommitMessageDialog::default();
        dialog.start("abc".to_owned(), "abc1234".to_owned());
        dialog.load("def".to_owned(), "other".to_owned());
        assert!(dialog.loading);
        assert!(dialog.message.is_empty());
    }

    #[test]
    fn blocks_submission_when_the_edit_is_not_allowed() {
        let mut dialog = CommitMessageDialog::default();
        dialog.start("abc".to_owned(), "abc1234".to_owned());
        dialog.load("abc".to_owned(), "old message".to_owned());
        dialog.message = "new message".to_owned();
        dialog.check(
            "abc".to_owned(),
            Some("editing a merge commit's message is not supported".to_owned()),
            None,
        );
        assert!(dialog.submit().is_none());
        assert!(dialog.blocker.contains("merge commit"));
    }

    #[test]
    fn allows_submission_with_a_non_blocking_warning() {
        let mut dialog = CommitMessageDialog::default();
        dialog.start("abc".to_owned(), "abc1234".to_owned());
        dialog.load("abc".to_owned(), "old message".to_owned());
        dialog.message = "new message".to_owned();
        dialog.check(
            "abc".to_owned(),
            None,
            Some("This commit is already on origin/main".to_owned()),
        );
        assert!(dialog.submit().is_some());
        assert!(dialog.warning.contains("origin/main"));
    }

    #[test]
    fn ignores_checks_for_another_commit() {
        let mut dialog = CommitMessageDialog::default();
        dialog.start("abc".to_owned(), "abc1234".to_owned());
        dialog.check("def".to_owned(), Some("blocked".to_owned()), None);
        assert!(dialog.blocker.is_empty());
    }
}

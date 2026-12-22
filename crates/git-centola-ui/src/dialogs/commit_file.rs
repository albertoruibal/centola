use eframe::egui;

use super::{DialogAction, footer_status, header};
use crate::widgets::code_editor::show_editable;
use crate::widgets::highlight::language_label;

#[derive(Debug, Default)]
pub struct CommitFileDialog {
    pub open: bool,
    pub id: String,
    pub short_id: String,
    pub path: String,
    pub original: String,
    pub content: String,
    pub blocker: String,
    pub warning: String,
    pub status: String,
    pub loaded: bool,
    loading: bool,
}

impl CommitFileDialog {
    pub fn start(&mut self, id: String, short_id: String, path: String) {
        self.open = true;
        self.id = id;
        self.short_id = short_id;
        self.path = path;
        self.original.clear();
        self.content.clear();
        self.blocker.clear();
        self.warning.clear();
        self.status = "Loading file…".to_owned();
        self.loaded = false;
        self.loading = true;
    }

    pub fn load(
        &mut self,
        id: String,
        path: String,
        content: Option<String>,
        blocker: Option<String>,
        warning: Option<String>,
    ) {
        if !self.open || self.id != id || self.path != path {
            return;
        }
        self.blocker = blocker.unwrap_or_default();
        self.warning = warning.unwrap_or_default();
        self.loading = false;
        self.status.clear();
        if let Some(content) = content {
            self.original = content.clone();
            self.content = content;
            self.loaded = true;
        } else {
            self.loaded = false;
        }
    }

    pub fn fail(&mut self, message: String) {
        if !self.open {
            return;
        }
        self.loading = false;
        self.status = message;
    }

    fn submit(&mut self) -> Option<DialogAction> {
        if self.loading || !self.loaded || !self.blocker.is_empty() || self.content == self.original
        {
            return None;
        }
        self.open = false;
        Some(DialogAction::EditCommitFile {
            id: self.id.clone(),
            path: self.path.clone(),
            content: self.content.clone(),
        })
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("commit-file-dialog"), |ui| {
            ui.set_width(900.0);
            close = header(
                ui,
                &self.path,
                &format!(
                    "{} · commit {} · edit file",
                    language_label(&self.path),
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
                            format!(
                                "This file cannot be edited in this commit: {}",
                                self.blocker
                            ),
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
            if self.loaded {
                ui.allocate_ui(egui::vec2(ui.available_width(), 460.0), |ui| {
                    show_editable(ui, &self.path, &mut self.content, 20, None);
                });
            } else if self.loading {
                ui.weak("Loading file…");
            } else {
                ui.weak("The file content is unavailable.");
            }
            let enabled = !self.loading
                && self.loaded
                && self.blocker.is_empty()
                && self.content != self.original;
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
    fn submits_changed_file_content() {
        let mut dialog = CommitFileDialog::default();
        dialog.start(
            "abc".to_owned(),
            "abc1234".to_owned(),
            "src/main.rs".to_owned(),
        );
        dialog.load(
            "abc".to_owned(),
            "src/main.rs".to_owned(),
            Some("old\n".to_owned()),
            None,
            None,
        );
        dialog.content = "new\n".to_owned();
        match dialog.submit() {
            Some(DialogAction::EditCommitFile { id, path, content }) => {
                assert_eq!(id, "abc");
                assert_eq!(path, "src/main.rs");
                assert_eq!(content, "new\n");
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }

    #[test]
    fn refuses_unchanged_or_blocked_content() {
        let mut dialog = CommitFileDialog::default();
        dialog.start(
            "abc".to_owned(),
            "abc1234".to_owned(),
            "src/main.rs".to_owned(),
        );
        dialog.load(
            "abc".to_owned(),
            "src/main.rs".to_owned(),
            Some("old\n".to_owned()),
            None,
            None,
        );
        assert!(dialog.submit().is_none());
        dialog.content = "new\n".to_owned();
        dialog.blocker = "editing a merge commit's file is not supported".to_owned();
        assert!(dialog.submit().is_none());
    }

    #[test]
    fn allows_saving_with_a_published_warning() {
        let mut dialog = CommitFileDialog::default();
        dialog.start(
            "abc".to_owned(),
            "abc1234".to_owned(),
            "src/main.rs".to_owned(),
        );
        dialog.load(
            "abc".to_owned(),
            "src/main.rs".to_owned(),
            Some("old\n".to_owned()),
            None,
            Some("This commit is already on origin/main".to_owned()),
        );
        dialog.content = "new\n".to_owned();
        assert!(dialog.submit().is_some());
        assert!(dialog.warning.contains("origin/main"));
    }
}

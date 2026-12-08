use std::collections::HashMap;

use eframe::egui;
use git_centola_types::{StatusEntry, StatusFile};

use super::{DialogAction, footer, header};
use crate::theme;
use crate::widgets::diff::{
    ChangeCounts, DiffViewer, change_count_job, change_count_widths, diff_is_binary,
    diff_line_counts,
};

#[derive(Debug, Default)]
pub struct CommitDialog {
    pub open: bool,
    pub message: String,
    pub files: Vec<StatusFile>,
    pub selected: Vec<bool>,
    pub diffs: HashMap<String, String>,
    pub selected_file: usize,
    pub viewer: DiffViewer,
    pub status: String,
    pub generating: bool,
}

impl CommitDialog {
    pub fn open(&mut self, files: Vec<StatusFile>) {
        self.open = true;
        self.files = files;
        self.selected = vec![true; self.files.len()];
        self.diffs.clear();
        self.selected_file = 0;
        self.viewer.reset();
        self.status.clear();
        self.generating = false;
    }

    pub fn load_diff(&mut self, path: String, patch: String) {
        if !self.open {
            return;
        }
        self.diffs.insert(path, patch);
    }

    pub fn set_message(&mut self, message: String) {
        self.message = message;
        self.generating = false;
        self.status.clear();
    }

    pub fn generate(&mut self) -> Option<DialogAction> {
        let paths: Vec<String> = self
            .files
            .iter()
            .zip(self.selected.iter())
            .filter(|(_, selected)| **selected)
            .map(|(file, _)| file.path.clone())
            .collect();
        if paths.is_empty() {
            self.status = "Select at least one file".to_owned();
            return None;
        }
        self.generating = true;
        self.status = "Generating…".to_owned();
        Some(DialogAction::GenerateCommitMessage { paths })
    }

    pub fn show(&mut self, ctx: &egui::Context, ai_available: bool) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let width = (ctx.content_rect().width() - 96.0).clamp(680.0, 1100.0);
        let body_height = (ctx.content_rect().height() - 380.0).clamp(220.0, 560.0);
        let response = super::show_modal(ctx, egui::Id::unique("commit-dialog"), |ui| {
            ui.set_width(width);
            close = header(
                ui,
                "Create commit",
                "Changes are committed on the checked-out branch.",
            );
            ui.label("Commit message");
            ui.add(
                egui::TextEdit::multiline(&mut self.message)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .hint_text("What changed?"),
            );
            ui.horizontal(|ui| {
                if ai_available
                    && ui
                        .add_enabled(
                            !self.generating,
                            egui::Button::new((crate::icons::agent_icon(16.0), "Generate with AI"))
                                .gap(6.0),
                        )
                        .clicked()
                    && let Some(action) = self.generate()
                {
                    actions.push(action);
                }
                let mut all = !self.selected.is_empty() && self.selected.iter().all(|value| *value);
                if ui.checkbox(&mut all, "Select all").changed() {
                    self.selected.fill(all);
                }
                ui.weak(format!("{} changed", self.files.len()));
            });
            show_changes(
                ui,
                &self.files,
                &mut self.selected,
                &mut self.selected_file,
                &self.diffs,
                &mut self.viewer,
                body_height,
            );
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            let enabled =
                !self.message.trim().is_empty() && self.selected.iter().any(|selected| *selected);
            if let Some(confirmed) = footer(ui, "Cancel", "Commit", enabled) {
                if confirmed {
                    let paths: Vec<String> = self
                        .files
                        .iter()
                        .zip(self.selected.iter())
                        .filter(|(_, selected)| **selected)
                        .map(|(file, _)| file.path.clone())
                        .collect();
                    actions.push(DialogAction::Commit {
                        message: self.message.trim().to_owned(),
                        paths,
                    });
                    self.message.clear();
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

fn show_changes(
    ui: &mut egui::Ui,
    files: &[StatusFile],
    selected: &mut [bool],
    selected_file: &mut usize,
    diffs: &HashMap<String, String>,
    viewer: &mut DiffViewer,
    height: f32,
) {
    if files.is_empty() {
        ui.label("No changed files.");
        return;
    }
    if *selected_file >= files.len() {
        *selected_file = files.len() - 1;
    }
    let mut clicked = None;
    let counts: Vec<ChangeCounts> = files
        .iter()
        .map(|file| match diffs.get(&file.path) {
            Some(patch) => {
                let (additions, deletions) = diff_line_counts(patch);
                ChangeCounts {
                    additions,
                    deletions,
                    binary: diff_is_binary(patch),
                }
            }
            None => ChangeCounts::default(),
        })
        .collect();
    let widths = change_count_widths(&counts);
    let font = egui::FontId::new(
        egui::TextStyle::Body.resolve(ui.style()).size,
        egui::FontFamily::Monospace,
    );
    let palette = theme::active_palette(ui);
    let base = ui.visuals().text_color();
    let list_width = (ui.available_width() * 0.28).clamp(160.0, 300.0);
    let row_width = ui.available_width();
    ui.allocate_ui_with_layout(
        egui::vec2(row_width, height),
        egui::Layout::left_to_right(egui::Align::Min),
        |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(list_width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.strong(format!("Changes ({})", files.len()));
                    egui::ScrollArea::vertical()
                        .id_salt("commit-files")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (index, file) in files.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut selected[index], "");
                                    let text =
                                        format!("{} {}", status_label(&file.status), file.path);
                                    let label = change_count_job(
                                        &text,
                                        counts[index],
                                        widths,
                                        &font,
                                        base,
                                        palette.success,
                                        palette.danger,
                                    );
                                    if ui
                                        .selectable_label(*selected_file == index, label)
                                        .clicked()
                                    {
                                        clicked = Some(index);
                                    }
                                });
                            }
                        });
                },
            );
            ui.separator();
            let diff_width = (ui.available_width() - 8.0).max(120.0);
            ui.allocate_ui_with_layout(
                egui::vec2(diff_width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    let file = &files[*selected_file];
                    match diffs.get(&file.path) {
                        Some(patch) if !patch.is_empty() => {
                            viewer.show(ui, patch, &file.path);
                        }
                        Some(_) => {
                            ui.monospace(&file.path);
                            ui.weak("No diff available.");
                        }
                        None => {
                            ui.monospace(&file.path);
                            ui.weak("Loading diff…");
                        }
                    }
                },
            );
        },
    );
    if let Some(index) = clicked {
        *selected_file = index;
    }
}

fn status_label(status: &StatusEntry) -> String {
    let label: String = [status.index, status.worktree]
        .into_iter()
        .filter(|code| *code != ' ')
        .collect();
    if label.is_empty() {
        "·".to_owned()
    } else {
        label
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> StatusFile {
        StatusFile {
            path: path.to_owned(),
            old_path: None,
            status: StatusEntry {
                index: ' ',
                worktree: 'M',
            },
            additions: 0,
            deletions: 0,
            binary: false,
        }
    }

    #[test]
    fn generate_uses_only_selected_files() {
        let mut dialog = CommitDialog::default();
        dialog.open(vec![file("a.rs"), file("b.rs")]);
        dialog.selected = vec![true, false];
        match dialog.generate() {
            Some(DialogAction::GenerateCommitMessage { paths }) => {
                assert_eq!(paths, vec!["a.rs".to_owned()]);
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }

    #[test]
    fn generate_requires_at_least_one_file() {
        let mut dialog = CommitDialog::default();
        dialog.open(vec![file("a.rs")]);
        dialog.selected = vec![false];
        assert!(dialog.generate().is_none());
        assert_eq!(dialog.status, "Select at least one file");
    }

    #[test]
    fn select_all_sets_every_row() {
        let mut dialog = CommitDialog::default();
        dialog.open(vec![file("a"), file("b")]);
        dialog.selected.fill(false);
        dialog.selected.fill(true);
        assert!(dialog.selected.iter().all(|selected| *selected));
    }

    #[test]
    fn load_diff_keeps_patch_for_open_dialog() {
        let mut dialog = CommitDialog::default();
        dialog.open(vec![file("a.rs")]);
        dialog.load_diff("a.rs".to_owned(), "diff --git a/a.rs b/a.rs".to_owned());
        assert_eq!(
            dialog.diffs.get("a.rs").map(String::as_str),
            Some("diff --git a/a.rs b/a.rs")
        );
    }
}

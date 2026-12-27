use std::collections::{HashMap, HashSet};

use eframe::egui;
use git_centola_types::{RepoId, StatusEntry, StatusFile};

use super::{DialogAction, DialogMaximize, header_in_rect};
use crate::theme;
use crate::widgets::diff::{
    ChangeCounts, DiffViewer, change_count_job_fitted, change_count_widths, diff_is_binary,
    diff_line_counts,
};

const DEFAULT_SIZE: egui::Vec2 = egui::vec2(1000.0, 720.0);
const MIN_SIZE: egui::Vec2 = egui::vec2(680.0, 420.0);

#[derive(Debug, Default)]
pub struct CommitDialog {
    pub open: bool,
    pub message: String,
    /// Repository the current draft belongs to, so a message typed for one
    /// repository never leaks into another one's commit dialog.
    repo: Option<RepoId>,
    pub files: Vec<StatusFile>,
    pub selected: Vec<bool>,
    pub diffs: HashMap<String, String>,
    pub selected_file: usize,
    pub viewer: DiffViewer,
    pub status: String,
    pub generating: bool,
    pub maximize: DialogMaximize,
    just_opened: bool,
    opened_frame: Option<u64>,
    pub suppress_dismiss: bool,
}

impl CommitDialog {
    pub fn open(&mut self, repo: Option<RepoId>, files: Vec<StatusFile>) {
        if self.repo != repo {
            self.message.clear();
        }
        self.repo = repo;
        self.open = true;
        self.files = files;
        self.selected = vec![true; self.files.len()];
        self.diffs.clear();
        self.selected_file = 0;
        self.viewer.reset();
        self.status.clear();
        self.generating = false;
        self.just_opened = true;
    }

    pub fn revert_paths(&self) -> Option<Vec<String>> {
        let mut paths = Vec::new();
        for (file, selected) in self.files.iter().zip(self.selected.iter()) {
            if !*selected {
                continue;
            }
            if let Some(old_path) = &file.old_path
                && old_path != &file.path
                && !paths.contains(old_path)
            {
                paths.push(old_path.clone());
            }
            if !paths.contains(&file.path) {
                paths.push(file.path.clone());
            }
        }
        (!paths.is_empty()).then_some(paths)
    }

    pub fn sync_files(&mut self, files: Vec<StatusFile>) {
        let previous: HashMap<String, bool> = self
            .files
            .iter()
            .zip(self.selected.iter())
            .map(|(file, selected)| (file.path.clone(), *selected))
            .collect();
        let previous_path = self
            .files
            .get(self.selected_file)
            .map(|file| file.path.clone());
        let current_paths: HashSet<String> = files.iter().map(|file| file.path.clone()).collect();
        self.selected = files
            .iter()
            .map(|file| previous.get(&file.path).copied().unwrap_or(true))
            .collect();
        self.files = files;
        self.diffs.retain(|path, _| current_paths.contains(path));
        if self.files.is_empty() {
            self.selected_file = 0;
            self.viewer.reset();
        } else if let Some(index) = previous_path
            .as_ref()
            .and_then(|path| self.files.iter().position(|file| &file.path == path))
        {
            self.selected_file = index;
        } else {
            self.selected_file = self.selected_file.min(self.files.len() - 1);
            self.viewer.reset();
        }
    }

    pub fn reverted(&mut self) {
        self.status = "Reverted selected files".to_owned();
    }

    pub fn fail(&mut self, message: String) {
        self.generating = false;
        self.status = message;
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
        let (window, meta) = super::begin_modal_window(
            ctx,
            "commit-dialog",
            egui::Id::unique("commit-dialog"),
            DEFAULT_SIZE,
            MIN_SIZE,
            true,
            &mut self.maximize,
            &mut self.just_opened,
            &mut self.opened_frame,
        );
        let mut close = false;
        let window = window.show(ctx, |ui| {
            if meta.maximized {
                let size = ui.available_size();
                ui.set_min_size(size);
            }
            let margin = ui.style().spacing.window_margin.top as f32;
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
            ui.spacing_mut().button_padding = egui::vec2(12.0, 6.0);
            ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(30.0);
            ui.spacing_mut().extra_text_line_spacing = 2.0;
            let header = ui
                .scope(|ui| {
                    ui.style_mut().interaction.selectable_labels = false;
                    header_in_rect(
                        ui,
                        "Create commit",
                        "Changes are committed on the checked-out branch.",
                        margin,
                    )
                })
                .inner;
            close = header.close;
            self.maximize.set_title_rect(header.title_rect);
            ui.label("Commit message");
            ui.add(
                egui::TextEdit::multiline(&mut self.message)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .hint_text("What changed?"),
            );
            ui.horizontal(|ui| {
                let mut all = !self.selected.is_empty() && self.selected.iter().all(|value| *value);
                if ui.checkbox(&mut all, "Select all").changed() {
                    self.selected.fill(all);
                }
                ui.weak(format!("{} changed", self.files.len()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ai_available
                        && ui
                            .add_enabled(
                                !self.generating,
                                egui::Button::new((
                                    crate::icons::coder_icon(16.0),
                                    "Generate with AI",
                                ))
                                .gap(6.0),
                            )
                            .clicked()
                        && let Some(action) = self.generate()
                    {
                        actions.push(action);
                    }
                });
            });
            let enabled =
                !self.message.trim().is_empty() && self.selected.iter().any(|selected| *selected);
            let revert_paths = self.revert_paths();
            let revert_enabled = !self.generating && revert_paths.is_some();
            let status = self.status.clone();
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                let mut outcome = None;
                super::footer_bar(ui, &status, |ui| {
                    if ui
                        .add_enabled_ui(enabled, |ui| {
                            crate::widgets::controls::primary_button(ui, "Commit")
                        })
                        .inner
                        .clicked()
                    {
                        outcome = Some(true);
                    }
                    if crate::widgets::controls::secondary_button(ui, "Cancel").clicked() {
                        outcome = Some(false);
                    }
                    if ui
                        .add_enabled_ui(revert_enabled, |ui| {
                            crate::widgets::controls::danger_button(ui, "Revert selected")
                        })
                        .inner
                        .clicked()
                        && let Some(paths) = revert_paths
                    {
                        actions.push(DialogAction::RevertPaths { paths });
                    }
                });
                if let Some(confirmed) = outcome {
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
                ui.add_space(6.0);
                let size = ui.available_size();
                ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                    actions.extend(show_changes(
                        ui,
                        &self.files,
                        &mut self.selected,
                        &mut self.selected_file,
                        &self.diffs,
                        &mut self.viewer,
                        size.y,
                    ));
                });
            });
        });
        let dismissed = if self.suppress_dismiss {
            if let Some(rect) = window.as_ref().map(|window| window.response.rect) {
                self.maximize.observe_rect(rect);
            }
            close
        } else {
            super::finish_modal_window(
                ctx,
                &meta,
                &mut self.maximize,
                window.as_ref().map(|window| window.response.rect),
                close,
            )
        };
        if dismissed {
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
) -> Vec<DialogAction> {
    let mut actions = Vec::new();
    if files.is_empty() {
        ui.label("No changed files.");
        return actions;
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
    let available_width = ui.available_width();
    let list_default = (available_width * 0.28).clamp(160.0, 300.0);
    let list_max = (available_width - 120.0).max(160.0);
    egui::Panel::left("commit-files")
        .resizable(true)
        .frame(egui::Frame::NONE)
        .default_size(list_default)
        .min_size(120.0)
        .max_size(list_max)
        .show(ui, |ui| {
            ui.strong(format!("Changes ({})", files.len()));
            egui::ScrollArea::vertical()
                .id_salt(("commit-files", "files"))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (index, file) in files.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut selected[index], "");
                            let label = change_count_job_fitted(
                                ui,
                                &file.path,
                                &format!("{} ", status_label(&file.status)),
                                counts[index],
                                widths,
                                &font,
                                base,
                                palette.success,
                                palette.danger,
                            );
                            let response = ui.add(
                                egui::Button::selectable(*selected_file == index, label).truncate(),
                            );
                            if response.clicked() {
                                clicked = Some(index);
                            }
                            theme::context_menu(&response, |ui| {
                                theme::menu_title(ui, format!("File {}", file.path));
                                if ui.button("Open in editor").clicked() {
                                    actions.push(DialogAction::OpenWorktreeFile {
                                        path: file.path.clone(),
                                    });
                                    ui.close();
                                }
                                if ui.button("Revert").clicked() {
                                    actions.push(DialogAction::RevertPaths {
                                        paths: file_revert_paths(file),
                                    });
                                    ui.close();
                                }
                                if ui.button("Add to .gitignore").clicked() {
                                    actions.push(DialogAction::AddToGitignore {
                                        paths: file_revert_paths(file),
                                    });
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button("Copy path").clicked() {
                                    ui.ctx().copy_text(file.path.clone());
                                    ui.close();
                                }
                            });
                        });
                    }
                });
        });
    if let Some(index) = clicked
        && *selected_file != index
    {
        *selected_file = index;
        viewer.reset();
    }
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
    actions
}

/// The paths to act on for a status entry: both sides of a rename, otherwise
/// just the file path.
fn file_revert_paths(file: &StatusFile) -> Vec<String> {
    let mut paths = Vec::new();
    if let Some(old_path) = &file.old_path
        && old_path != &file.path
    {
        paths.push(old_path.clone());
    }
    if !paths.contains(&file.path) {
        paths.push(file.path.clone());
    }
    paths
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
    use crate::widgets::diff::UNIFIED_SCROLL_TEST_KEY;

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
        dialog.open(Some(RepoId(1)), vec![file("a.rs"), file("b.rs")]);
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
        dialog.open(Some(RepoId(1)), vec![file("a.rs")]);
        dialog.selected = vec![false];
        assert!(dialog.generate().is_none());
        assert_eq!(dialog.status, "Select at least one file");
    }

    #[test]
    fn select_all_sets_every_row() {
        let mut dialog = CommitDialog::default();
        dialog.open(Some(RepoId(1)), vec![file("a"), file("b")]);
        dialog.selected.fill(false);
        dialog.selected.fill(true);
        assert!(dialog.selected.iter().all(|selected| *selected));
    }

    #[test]
    fn revert_paths_uses_only_selected_files_and_old_paths() {
        let mut dialog = CommitDialog::default();
        let mut renamed = file("new.rs");
        renamed.old_path = Some("old.rs".to_owned());
        dialog.open(Some(RepoId(1)), vec![file("a.rs"), renamed]);
        dialog.selected = vec![false, true];
        assert_eq!(
            dialog.revert_paths(),
            Some(vec!["old.rs".to_owned(), "new.rs".to_owned()])
        );
        dialog.selected = vec![false, false];
        assert_eq!(dialog.revert_paths(), None);
    }

    #[test]
    fn sync_files_preserves_selection_and_drops_stale_diffs() {
        let mut dialog = CommitDialog::default();
        dialog.open(Some(RepoId(1)), vec![file("a.rs"), file("b.rs")]);
        dialog.selected = vec![true, false];
        dialog.selected_file = 1;
        dialog.load_diff("a.rs".to_owned(), "patch".to_owned());
        dialog.load_diff("b.rs".to_owned(), "stale".to_owned());

        dialog.sync_files(vec![file("a.rs"), file("c.rs")]);
        assert_eq!(dialog.selected, vec![true, true]);
        assert_eq!(dialog.files.len(), 2);
        assert_eq!(dialog.files[1].path, "c.rs");
        assert_eq!(dialog.selected_file, 1);
        assert!(dialog.diffs.contains_key("a.rs"));
        assert!(!dialog.diffs.contains_key("b.rs"));
    }

    #[test]
    fn opening_for_another_repo_discards_the_previous_message() {
        let mut dialog = CommitDialog::default();
        dialog.open(Some(RepoId(1)), vec![file("a.rs")]);
        dialog.message = "message for one".to_owned();

        dialog.open(Some(RepoId(1)), vec![file("a.rs")]);
        assert_eq!(dialog.message, "message for one");

        dialog.open(Some(RepoId(2)), vec![file("b.rs")]);
        assert!(dialog.message.is_empty());
    }

    #[test]
    fn switching_files_scrolls_to_the_first_change() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable as _;

        let make = |first_change: usize| {
            let mut patch = String::from(
                "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,400 +1,400 @@\n",
            );
            for line in 0..400 {
                if line == first_change {
                    patch.push_str("-old\n+new\n");
                } else {
                    patch.push_str(&format!(" line {line}\n"));
                }
            }
            patch
        };
        let mut dialog = CommitDialog::default();
        dialog.open(Some(RepoId(1)), vec![file("src/a.rs"), file("src/b.rs")]);
        dialog.load_diff("src/a.rs".to_owned(), make(300));
        dialog.load_diff("src/b.rs".to_owned(), make(5));
        let mut harness = Harness::builder()
            .with_size([900.0, 400.0])
            .with_max_steps(16)
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(
                move |ui, state: &mut (CommitDialog, Vec<DialogAction>)| {
                    let (dialog, actions) = state;
                    let height = ui.available_height();
                    actions.extend(show_changes(
                        ui,
                        &dialog.files,
                        &mut dialog.selected,
                        &mut dialog.selected_file,
                        &dialog.diffs,
                        &mut dialog.viewer,
                        height,
                    ));
                },
                (dialog, Vec::new()),
            );
        harness.run();
        let offset_a = harness
            .ctx
            .data(|data| data.get_temp::<f32>(egui::Id::unique(UNIFIED_SCROLL_TEST_KEY)))
            .expect("unified scroll offset was recorded");
        assert!(
            offset_a > 1000.0,
            "first change of file a should be scrolled to, got {offset_a}"
        );
        harness.get_by_label_contains("src/b.rs").click();
        for _ in 0..4 {
            harness.run();
        }
        let state = harness.state();
        assert_eq!(state.0.selected_file, 1);
        assert_eq!(state.0.viewer.change_index, 0);
        let offset_b = harness
            .ctx
            .data(|data| data.get_temp::<f32>(egui::Id::unique(UNIFIED_SCROLL_TEST_KEY)))
            .expect("unified scroll offset was recorded");
        assert!(
            offset_b < offset_a - 500.0,
            "switching files should scroll to the first change of the new file: a={offset_a} b={offset_b}"
        );
    }

    #[test]
    fn load_diff_keeps_patch_for_open_dialog() {
        let mut dialog = CommitDialog::default();
        dialog.open(Some(RepoId(1)), vec![file("a.rs")]);
        dialog.load_diff("a.rs".to_owned(), "diff --git a/a.rs b/a.rs".to_owned());
        assert_eq!(
            dialog.diffs.get("a.rs").map(String::as_str),
            Some("diff --git a/a.rs b/a.rs")
        );
    }
}

use std::collections::HashMap;

use eframe::egui;
use git_centola_types::{StatusEntry, StatusFile};

use super::{DialogAction, DialogMaximize, footer, header_in_rect};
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
        self.just_opened = true;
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
        let frame = ctx.cumulative_frame_nr();
        if self.just_opened {
            self.just_opened = false;
            self.opened_frame = Some(frame);
        }
        let suppress_outside_click = self.opened_frame == Some(frame);
        let mut close = false;
        let backdrop = egui::Id::unique("commit-dialog-backdrop");
        egui::Modal::new(backdrop)
            .area(egui::Modal::default_area(backdrop).order(egui::Order::Middle))
            .frame(egui::Frame::NONE)
            .show(ctx, |_| {});
        let content = ctx.content_rect();
        let available = content.size() * 0.9;
        let default_size = egui::vec2(DEFAULT_SIZE.x.min(available.x), available.y).max(MIN_SIZE);
        self.maximize.toggle_on_title_double_click(ctx);
        let force_rect = self.maximize.take_force_rect();
        let rect_just_changed = force_rect.is_some();
        let maximized = self.maximize.is_maximized();
        let mut window = egui::Window::new("commit-dialog")
            .id(egui::Id::unique("commit-dialog"))
            .title_bar(false)
            .collapsible(false)
            .movable(!maximized)
            .resizable(!maximized)
            .order(egui::Order::Foreground)
            .default_pos(content.center() - default_size * 0.5)
            .default_size(default_size)
            .min_size(MIN_SIZE);
        if let Some(rect) = force_rect {
            window = window.fixed_rect(rect).constrain(false);
        }
        let window = window.show(ctx, |ui| {
            if maximized {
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
                                    crate::icons::agent_icon(16.0),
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
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            let enabled =
                !self.message.trim().is_empty() && self.selected.iter().any(|selected| *selected);
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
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
                ui.add_space(6.0);
                let size = ui.available_size();
                ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                    show_changes(
                        ui,
                        &self.files,
                        &mut self.selected,
                        &mut self.selected_file,
                        &self.diffs,
                        &mut self.viewer,
                        size.y,
                    );
                });
            });
        });
        if let Some(window) = &window {
            self.maximize.observe_rect(window.response.rect);
        }
        let resize_margin = ctx.global_style().visuals.resize_corner_size;
        let clicked_outside = !suppress_outside_click
            && !rect_just_changed
            && window.is_some_and(|window| {
                let rect = window.response.rect.expand(resize_margin);
                ctx.input(|input| input.pointer.any_click())
                    && ctx
                        .input(|input| input.pointer.interact_pos())
                        .is_some_and(|pos| !rect.contains(pos))
            });
        let escape = !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if close || clicked_outside || escape {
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
                            if ui
                                .add(
                                    egui::Button::selectable(*selected_file == index, label)
                                        .truncate(),
                                )
                                .clicked()
                            {
                                clicked = Some(index);
                            }
                        });
                    }
                });
        });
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

use eframe::egui;

use super::{DialogAction, DialogMaximize, header_in_rect};
use crate::agent::show_changes;
use crate::widgets::diff::DiffViewer;

const DEFAULT_SIZE: egui::Vec2 = egui::vec2(1100.0, 760.0);
const MIN_SIZE: egui::Vec2 = egui::vec2(480.0, 320.0);

#[derive(Debug, Default)]
pub struct CompareDialog {
    pub open: bool,
    pub base: String,
    pub head: String,
    pub changes: Option<git_centola_types::ReviewChanges>,
    pub selected_file: usize,
    pub viewer: DiffViewer,
    pub status: String,
    pub maximize: DialogMaximize,
    just_opened: bool,
    opened_frame: Option<u64>,
}

impl CompareDialog {
    pub fn start(&mut self, base: String, head: String) {
        self.open = true;
        self.base = base;
        self.head = head;
        self.changes = None;
        self.selected_file = 0;
        self.status = "Loading diff…".to_owned();
        self.viewer.reset();
        self.just_opened = true;
    }

    pub fn load_changes(&mut self, changes: git_centola_types::ReviewChanges) {
        if !self.open {
            return;
        }
        let Some(compare) = changes.compare.as_ref() else {
            return;
        };
        if compare.base_ref != self.base || compare.head_ref != self.head {
            return;
        }
        self.changes = Some(changes);
        self.selected_file = 0;
        self.status.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context, ai_available: bool) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let (window, meta) = super::begin_modal_window(
            ctx,
            "compare-dialog",
            egui::Id::unique("compare-dialog"),
            DEFAULT_SIZE,
            MIN_SIZE,
            false,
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
            let header = header_in_rect(
                ui,
                &format!("{} → {}", self.base, self.head),
                "Compare with this branch",
                margin,
            );
            close = header.close;
            self.maximize.set_title_rect(header.title_rect);
            ui.horizontal_wrapped(|ui| {
                if ai_available
                    && ui
                        .add_enabled(
                            self.changes.is_some(),
                            egui::Button::new((
                                crate::icons::reviewer_icon(16.0),
                                "Review with AI",
                            ))
                            .gap(6.0),
                        )
                        .clicked()
                {
                    actions.push(DialogAction::StartCompareReview {
                        base: self.base.clone(),
                        head: self.head.clone(),
                    });
                }
                if ai_available
                    && ui
                        .add_enabled(
                            self.changes.is_some(),
                            egui::Button::new((crate::icons::auditor_icon(16.0), "Audit with AI"))
                                .gap(6.0),
                        )
                        .clicked()
                {
                    actions.push(DialogAction::StartCompareAudit {
                        base: self.base.clone(),
                        head: self.head.clone(),
                    });
                }
                if let Some(compare) = self
                    .changes
                    .as_ref()
                    .and_then(|changes| changes.compare.as_ref())
                {
                    ui.weak(format!(
                        "{:?} · {} ahead / {} behind",
                        compare.mode, compare.ahead, compare.behind
                    ));
                }
            });
            ui.add_space(6.0);
            if let Some(changes) = &self.changes {
                let height = ui.available_height().max(160.0);
                show_changes(
                    ui,
                    changes,
                    &mut self.selected_file,
                    &mut self.viewer,
                    height,
                    "compare-dialog-files",
                );
            } else {
                ui.weak("Loading changed files…");
            }
            let status = self.status.clone();
            super::footer_bar(ui, &status, |ui| {
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        });
        if super::finish_modal_window(
            ctx,
            &meta,
            &mut self.maximize,
            window.as_ref().map(|window| window.response.rect),
            close,
        ) {
            self.open = false;
        }
        actions
    }
}

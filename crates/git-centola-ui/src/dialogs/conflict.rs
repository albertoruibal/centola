use eframe::egui;
use git_centola_types::{ConflictResolution, ConflictSides, OperationKind};

use super::{DialogAction, DialogMaximize, header_in_rect};
use crate::widgets::conflict::ConflictResolver;

const DEFAULT_SIZE: egui::Vec2 = egui::vec2(1100.0, 760.0);
const MIN_SIZE: egui::Vec2 = egui::vec2(640.0, 520.0);

#[derive(Debug, Default)]
pub struct ConflictDialog {
    pub open: bool,
    pub resolver: ConflictResolver,
    pub status: String,
    pub operation: Option<OperationKind>,
    /// Mirrors the app's AI-feature switch so the footer can offer the coder
    /// conflict fix only when AI actions are enabled.
    pub ai_available: bool,
    pub maximize: DialogMaximize,
    just_opened: bool,
    opened_frame: Option<u64>,
}

impl ConflictDialog {
    pub fn start(&mut self, path: String) {
        self.open = true;
        self.resolver.begin(path);
        self.status = "Loading conflict…".to_owned();
        self.just_opened = true;
    }

    pub fn load(&mut self, sides: ConflictSides) {
        if !self.open || sides.path != self.resolver.path {
            return;
        }
        self.resolver.load(
            sides.path,
            sides.base,
            sides.ours,
            sides.theirs,
            sides.result,
            sides.binary,
        );
        self.status.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let (window, meta) = super::begin_modal_window(
            ctx,
            "conflict-dialog",
            egui::Id::unique("conflict-dialog"),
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
            let subtitle = if self.resolver.binary {
                "Binary conflict".to_owned()
            } else {
                format!("{} conflict block(s)", self.resolver.blocks.len())
            };
            let header = header_in_rect(ui, &self.resolver.path, &subtitle, margin);
            close = header.close;
            self.maximize.set_title_rect(header.title_rect);
            let status = self.status.clone();
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                super::footer_bar(ui, &status, |ui| {
                    if ui
                        .add_enabled(
                            !self.resolver.binary,
                            egui::Button::new("Save & mark resolved"),
                        )
                        .clicked()
                    {
                        actions.push(DialogAction::ResolveConflict {
                            path: self.resolver.path.clone(),
                            content: self.resolver.result.clone(),
                        });
                        self.open = false;
                    }
                    let path = self.resolver.path.clone();
                    if ui.button("Use incoming file").clicked() {
                        actions.push(DialogAction::ResolveSide {
                            path: path.clone(),
                            side: ConflictResolution::Theirs,
                        });
                        self.open = false;
                    }
                    if ui.button("Use current file").clicked() {
                        actions.push(DialogAction::ResolveSide {
                            path,
                            side: ConflictResolution::Ours,
                        });
                        self.open = false;
                    }
                    if self.ai_available
                        && ui
                            .add(
                                egui::Button::new((
                                    crate::icons::coder_icon(16.0),
                                    "Fix all conflicts with AI",
                                ))
                                .gap(6.0),
                            )
                            .on_hover_text(
                                "Start a coder session on this checkout to resolve every \
                                 conflicted file and continue the operation",
                            )
                            .clicked()
                    {
                        actions.push(DialogAction::FixConflictsWithAi);
                        self.open = false;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
                ui.add_space(8.0);
                let size = ui.available_size();
                ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                    self.resolver.show_body(ui, self.operation);
                });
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

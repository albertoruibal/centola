use eframe::egui;
use git_centola_types::{ConflictResolution, ConflictSides, OperationKind};

use super::{DialogAction, header};
use crate::widgets::conflict::ConflictResolver;

#[derive(Debug, Default)]
pub struct ConflictDialog {
    pub open: bool,
    pub resolver: ConflictResolver,
    pub status: String,
    pub operation: Option<OperationKind>,
}

impl ConflictDialog {
    pub fn start(&mut self, path: String) {
        self.open = true;
        self.resolver.begin(path);
        self.status = "Loading conflict…".to_owned();
    }

    pub fn load(&mut self, sides: ConflictSides) {
        if !self.open {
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
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("conflict-dialog"), |ui| {
            ui.set_width(980.0);
            let subtitle = if self.resolver.binary {
                "Binary conflict".to_owned()
            } else {
                format!("{} conflict block(s)", self.resolver.blocks.len())
            };
            close = header(ui, &self.resolver.path, &subtitle);
            self.resolver.show_body(ui, self.operation);
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
                if ui.button("Fix with AI").clicked() {
                    actions.push(DialogAction::ProposeConflictFix {
                        path: self.resolver.path.clone(),
                        provider_id: None,
                    });
                }
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        });
        if close || response.should_close() {
            self.open = false;
        }
        actions
    }
}

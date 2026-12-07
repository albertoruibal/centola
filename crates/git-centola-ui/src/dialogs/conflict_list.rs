use eframe::egui;
use git_centola_types::{ConflictEntry, ConflictResolution};

use super::{DialogAction, header};

#[derive(Debug, Default)]
pub struct ConflictListDialog {
    pub open: bool,
    pub conflicts: Vec<ConflictEntry>,
}

impl ConflictListDialog {
    pub fn start(&mut self, conflicts: Vec<ConflictEntry>) {
        self.open = true;
        self.conflicts = conflicts;
    }

    pub fn load(&mut self, conflicts: Vec<ConflictEntry>) {
        if !self.open {
            return;
        }
        self.conflicts = conflicts;
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("conflict-list-dialog"), |ui| {
            ui.set_width(760.0);
            let count = self.conflicts.len();
            let subtitle = match count {
                0 => "All conflicts are resolved".to_owned(),
                1 => "1 file needs resolution".to_owned(),
                count => format!("{count} files need resolution"),
            };
            close = header(ui, "Merge conflicts", &subtitle);
            if self.conflicts.is_empty() {
                ui.weak("Every conflicted file has been resolved.");
            } else {
                egui::ScrollArea::vertical()
                    .max_height(460.0)
                    .id_salt("conflict-list")
                    .show(ui, |ui| {
                        for conflict in &self.conflicts {
                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("AI fix").clicked() {
                                            actions.push(DialogAction::ProposeConflictFix {
                                                path: conflict.path.clone(),
                                                provider_id: None,
                                            });
                                        }
                                        if ui.small_button("Resolve…").clicked() {
                                            actions.push(DialogAction::OpenConflict {
                                                path: conflict.path.clone(),
                                            });
                                            close = true;
                                        }
                                        if ui.small_button("Theirs").clicked() {
                                            actions.push(DialogAction::ResolveSide {
                                                path: conflict.path.clone(),
                                                side: ConflictResolution::Theirs,
                                            });
                                        }
                                        if ui.small_button("Ours").clicked() {
                                            actions.push(DialogAction::ResolveSide {
                                                path: conflict.path.clone(),
                                                side: ConflictResolution::Ours,
                                            });
                                        }
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(&conflict.path)
                                                            .monospace(),
                                                    )
                                                    .truncate()
                                                    .selectable(false),
                                                );
                                            },
                                        );
                                    },
                                );
                            });
                        }
                    });
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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

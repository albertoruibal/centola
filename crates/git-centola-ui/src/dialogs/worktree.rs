use std::path::PathBuf;

use eframe::egui;

use super::{DialogAction, footer, header};

#[derive(Debug, Default)]
pub struct WorktreeDialog {
    pub open: bool,
    pub path: String,
    pub branch: String,
    pub start_point: String,
    pub status: String,
}

impl WorktreeDialog {
    pub fn start(&mut self, start_point: String, branch: String) {
        self.open = true;
        self.path.clear();
        self.branch = branch;
        self.start_point = start_point;
        self.status.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("worktree-dialog"), |ui| {
            ui.set_width(500.0);
            let short = super::short(&self.start_point, 8);
            close = header(ui, "Create worktree", &format!("New branch from {short}"));
            egui::Grid::new("worktree-fields")
                .num_columns(2)
                .spacing([10.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Directory");
                    ui.text_edit_singleline(&mut self.path);
                    ui.end_row();
                    ui.label("New branch");
                    ui.text_edit_singleline(&mut self.branch);
                    ui.end_row();
                    ui.label("Start point");
                    ui.text_edit_singleline(&mut self.start_point);
                    ui.end_row();
                });
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            let enabled = !self.path.trim().is_empty() && !self.branch.trim().is_empty();
            if let Some(confirmed) = footer(ui, "Cancel", "Create worktree", enabled) {
                if confirmed {
                    let path = PathBuf::from(self.path.trim());
                    if path.as_os_str().is_empty() {
                        self.status = "Path required".to_owned();
                    } else if self.branch.trim().is_empty() {
                        self.status = "Branch name required".to_owned();
                    } else {
                        actions.push(DialogAction::AddWorktree {
                            path,
                            branch: self.branch.trim().to_owned(),
                            start_point: (!self.start_point.trim().is_empty())
                                .then(|| self.start_point.trim().to_owned()),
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

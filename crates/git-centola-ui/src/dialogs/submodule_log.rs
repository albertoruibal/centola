use eframe::egui;
use git_centola_types::Commit;

use super::header;

#[derive(Debug, Default)]
pub struct SubmoduleLogDialog {
    pub open: bool,
    pub path: String,
    pub commits: Vec<Commit>,
    pub status: String,
}

impl SubmoduleLogDialog {
    pub fn start(&mut self, path: String) {
        self.open = true;
        self.path = path;
        self.commits.clear();
        self.status = "Loading history…".to_owned();
    }

    pub fn load(&mut self, path: String, commits: Vec<Commit>) {
        self.path = path;
        self.commits = commits;
        self.status.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<super::DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("submodule-log-dialog"), |ui| {
            ui.set_width(720.0);
            close = header(
                ui,
                "Submodule history",
                &format!("{} · {} commits", self.path, self.commits.len()),
            );
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            egui::ScrollArea::vertical()
                .max_height(460.0)
                .id_salt("submodule-log")
                .show(ui, |ui| {
                    for commit in &self.commits {
                        ui.horizontal(|ui| {
                            ui.monospace(&commit.short_id);
                            ui.label(&commit.summary);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.weak(&commit.author_name);
                                    ui.weak(&commit.authored_at);
                                },
                            );
                        });
                    }
                });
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
        Vec::new()
    }
}

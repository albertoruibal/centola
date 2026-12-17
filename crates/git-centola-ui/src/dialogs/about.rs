use eframe::egui;

use super::header_title;

#[derive(Debug, Default)]
pub struct AboutDialog {
    pub open: bool,
}

impl AboutDialog {
    pub fn start(&mut self) {
        self.open = true;
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<super::DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("about-dialog"), |ui| {
            ui.set_width(580.0);
            if super::close_button(ui) {
                close = true;
            }
            let logo_size = 64.0;
            let logo_center = egui::pos2(
                ui.max_rect().center().x,
                ui.cursor().top() + logo_size / 2.0,
            );
            crate::icons::paint_logo(
                ui.painter(),
                egui::Rect::from_center_size(logo_center, egui::vec2(logo_size, logo_size)),
            );
            ui.add_space(logo_size);
            header_title(
                ui,
                "About Centola",
                "A native local git GUI with AI agents.",
            );
            ui.add_space(6.0);
            ui.label(format!(
                "Version {} · Build date {}",
                env!("CARGO_PKG_VERSION"),
                env!("CENTOLA_BUILD_DATE")
            ));
            ui.add_space(4.0);
            ui.strong("Features");
            for item in [
                "Interactive commit graph: commit, rebase, cherry-pick, revert, reset",
                "Branch, tag, and stash actions from the graph and detail pane",
                "Unified / split diff viewer and commit search",
                "File-level conflict resolution (current / incoming, line by line)",
                "Submodule status, history, update, sync, and deinit",
                "Multiple repositories, each in its own tab",
                "Generate commit messages with AI",
                "Fix merge conflicts with AI",
            ] {
                ui.label(format!("• {item}"));
            }
            ui.add_space(4.0);

            ui.strong("Agents");
            ui.add_space(2.0);
            ui.weak("Both agents are optimized for small local models and run entirely on your machine.");
            ui.add_space(4.0);

            let agent_logo_size = logo_size;
            let column_width = 240.0;

            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(column_width);
                    ui.vertical_centered(|ui| {
                        let (coder_rect, _) = ui.allocate_exact_size(
                            egui::Vec2::splat(agent_logo_size),
                            egui::Sense::hover(),
                        );
                        crate::icons::paint_coder_logo(ui.painter(), coder_rect);
                        ui.add_space(2.0);
                        ui.strong("Coder (alpha)");
                    });
                    ui.add_space(2.0);
                    for item in [
                        "Writes code in a scratch worktree",
                        "Executes commands in a docker container",
                        "Task modes: Plan/Build",
                        "Todo list tracking per job",
                    ] {
                        ui.label(format!("• {item}"));
                    }
                });
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.set_width(column_width);
                    ui.vertical_centered(|ui| {
                        let (reviewer_rect, _) = ui.allocate_exact_size(
                            egui::Vec2::splat(agent_logo_size),
                            egui::Sense::hover(),
                        );
                        crate::icons::paint_reviewer_logo(ui.painter(), reviewer_rect);
                        ui.add_space(2.0);
                        ui.strong("Reviewer (beta)");
                    });
                    ui.add_space(2.0);
                    for item in [
                        "Review GitLab MRs and GitHub PRs",
                        "Review commits and branch diffs",
                        "Diff and comments panels",
                        "Post inline and file-level comments",
                    ] {
                        ui.label(format!("• {item}"));
                    }
                });
            });
            ui.add_space(6.0);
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

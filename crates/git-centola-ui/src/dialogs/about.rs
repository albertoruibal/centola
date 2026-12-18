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
                "Browse the interactive commit graph: commit, rebase, cherry-pick, revert, reset",
                "Run branch, tag, and stash actions from the graph and detail pane",
                "View unified / split diffs and search commits",
                "Resolve file-level conflicts (current / incoming, line by line)",
                "Inspect, update, sync, and deinit submodules",
                "Open multiple repositories, each in its own tab",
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
                        "Write code in a scratch worktree",
                        "Execute commands in a Docker container",
                        "Work in Plan or Build task modes",
                        "Track todos per job",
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
                        "Browse diffs and comments panels",
                        "Post inline and file-level comments",
                    ] {
                        ui.label(format!("• {item}"));
                    }
                });
            });
            ui.add_space(6.0);
            ui.strong("Keyboard shortcuts");
            ui.add_space(2.0);
            let modifier = if cfg!(target_os = "macos") {
                "⌘"
            } else {
                "Ctrl"
            };
            egui::Grid::new("about-shortcuts")
                .num_columns(2)
                .spacing([16.0, 3.0])
                .show(ui, |ui| {
                    for (keys, description) in [
                        (format!("{modifier}+K"), "Focus commit search"),
                        ("↑ / ↓".to_owned(), "Select previous / next commit"),
                        ("Home / End".to_owned(), "Jump to newest / oldest commit"),
                        ("N / P".to_owned(), "Next / previous diff change"),
                        ("F5".to_owned(), "Refresh repository"),
                        ("Esc".to_owned(), "Clear search or close dialog"),
                    ] {
                        ui.monospace(keys);
                        ui.label(description);
                        ui.end_row();
                    }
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

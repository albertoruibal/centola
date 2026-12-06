use eframe::egui;
use git_centola_types::ResetMode;

use super::{DialogAction, footer, header};

#[derive(Debug)]
pub struct ResetDialog {
    pub open: bool,
    pub target: String,
    pub mode: ResetMode,
    pub status: String,
}

impl Default for ResetDialog {
    fn default() -> Self {
        Self {
            open: false,
            target: String::new(),
            mode: ResetMode::Mixed,
            status: String::new(),
        }
    }
}

impl ResetDialog {
    pub fn start(&mut self, target: String) {
        self.open = true;
        self.target = target;
        self.mode = ResetMode::Mixed;
        self.status.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("reset-dialog"), |ui| {
            ui.set_width(440.0);
            close = header(ui, "Reset branch", "Move the current branch to a commit.");
            ui.horizontal(|ui| {
                ui.label("Target");
                ui.text_edit_singleline(&mut self.target);
            });
            ui.add_space(8.0);
            ui.radio_value(
                &mut self.mode,
                ResetMode::Soft,
                "Soft — keep changes staged",
            );
            ui.radio_value(
                &mut self.mode,
                ResetMode::Mixed,
                "Mixed — keep changes unstaged",
            );
            ui.radio_value(
                &mut self.mode,
                ResetMode::Hard,
                "Hard — discard all changes",
            );
            if self.mode == ResetMode::Hard {
                egui::Frame::new()
                    .fill(
                        crate::theme::active_palette(ui)
                            .warning
                            .gamma_multiply(0.12),
                    )
                    .inner_margin(8)
                    .corner_radius(4.0)
                    .show(ui, |ui| {
                        ui.colored_label(
                            crate::theme::active_palette(ui).warning,
                            "Hard reset permanently discards all uncommitted changes.",
                        );
                    });
            }
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            let enabled = !self.target.trim().is_empty();
            if let Some(confirmed) = footer(ui, "Cancel", "Reset", enabled) {
                if confirmed {
                    actions.push(DialogAction::Reset {
                        target: self.target.trim().to_owned(),
                        mode: self.mode,
                    });
                    self.open = false;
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

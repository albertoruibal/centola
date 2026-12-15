use eframe::egui;

use super::{DialogAction, footer, header};

#[derive(Debug, Default)]
pub struct StashDialog {
    pub open: bool,
    pub message: String,
    pub include_untracked: bool,
    focus_on_open: bool,
}

impl StashDialog {
    pub fn start(&mut self) {
        self.open = true;
        self.message.clear();
        self.include_untracked = false;
        self.focus_on_open = true;
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("stash-dialog"), |ui| {
            ui.set_width(440.0);
            close = header(
                ui,
                "Stash changes",
                "Saves uncommitted changes and restores the working tree.",
            );
            ui.label("Message");
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.message)
                    .hint_text("Optional stash message")
                    .desired_width(f32::INFINITY),
            );
            super::focus_on_open(&response, &mut self.focus_on_open);
            ui.checkbox(&mut self.include_untracked, "Include untracked files (-u)");
            if let Some(confirmed) = footer(ui, "Cancel", "Stash", true) {
                if confirmed {
                    actions.push(DialogAction::Stash {
                        message: self.message.trim().to_owned(),
                        include_untracked: self.include_untracked,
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

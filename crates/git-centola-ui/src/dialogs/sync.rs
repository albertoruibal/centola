use eframe::egui;

#[derive(Debug, Default)]
pub struct SyncDialog {
    pub open: bool,
    pub title: String,
    pub detail: String,
}

impl SyncDialog {
    pub fn start(&mut self, title: impl Into<String>, detail: impl Into<String>) {
        self.open = true;
        self.title = title.into();
        self.detail = detail.into();
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<super::DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let response = super::show_modal(ctx, egui::Id::unique("sync-dialog"), |ui| {
            ui.set_width(380.0);
            ui.heading(if self.title.is_empty() {
                "Working…"
            } else {
                &self.title
            });
            if !self.detail.is_empty() {
                ui.weak(&self.detail);
            }
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Talking to the remote — waiting for git…");
            });
        });
        if response.should_close() {
            self.open = false;
        }
        Vec::new()
    }
}

use eframe::egui;

use super::{DialogAction, footer, header};

#[derive(Debug, Default)]
pub struct CherryPickDialog {
    pub open: bool,
    pub id: String,
    pub branch: String,
    pub parents: Vec<String>,
    pub mainline: Option<u32>,
    pub record: bool,
    pub status: String,
}

impl CherryPickDialog {
    pub fn start(&mut self, id: String, branch: String, parents: Vec<String>) {
        self.open = true;
        self.mainline = (parents.len() >= 2).then_some(1);
        self.parents = parents;
        self.id = id;
        self.branch = branch;
        self.record = false;
        self.status.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("cherry-pick-dialog"), |ui| {
            ui.set_width(460.0);
            let short = super::short(&self.id, 8);
            let branch = if self.branch.is_empty() {
                "the current branch"
            } else {
                self.branch.as_str()
            };
            close = header(
                ui,
                "Cherry-pick commit",
                &format!("Cherry-pick {short} onto {branch}."),
            );
            if self.parents.len() >= 2 {
                ui.label("Mainline parent");
                let selected = self
                    .mainline
                    .map(|value| format!("Parent {value}"))
                    .unwrap_or_else(|| "Parent 1".to_owned());
                egui::ComboBox::from_id_salt("cherry-pick-mainline")
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        for index in 0..self.parents.len() {
                            let number = index as u32 + 1;
                            ui.selectable_value(
                                &mut self.mainline,
                                Some(number),
                                format!("Parent {number}"),
                            );
                        }
                    });
                ui.weak("This is a merge commit; choose which parent to follow.");
            }
            ui.checkbox(&mut self.record, "Record source in the message (-x)");
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            if let Some(confirmed) = footer(ui, "Cancel", "Cherry-pick", true) {
                if confirmed {
                    actions.push(DialogAction::CherryPick {
                        id: self.id.clone(),
                        mainline: self.mainline,
                        record: self.record,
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

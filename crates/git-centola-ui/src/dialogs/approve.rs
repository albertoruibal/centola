use eframe::egui;
use git_centola_types::{ReviewChanges, ReviewRequest};

use super::{DialogAction, header};

#[derive(Debug, Default)]
pub struct ApproveDialog {
    pub open: bool,
    pub requests: Vec<ReviewRequest>,
    pub changes: Option<ReviewChanges>,
    pub selected: u64,
    pub status: String,
}

impl ApproveDialog {
    pub fn start(&mut self) {
        self.open = true;
        self.status.clear();
    }

    pub fn set_requests(&mut self, requests: Vec<ReviewRequest>) {
        if self.selected == 0
            && let Some(first) = requests.first()
        {
            self.selected = first.iid;
        }
        self.requests = requests;
    }

    pub fn set_changes(&mut self, changes: ReviewChanges) {
        self.selected = changes.mr.iid;
        self.changes = Some(changes);
    }

    pub fn set_status(&mut self, status: impl Into<String>) {
        self.status = status.into();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("approve-dialog"), |ui| {
            ui.set_width(560.0);
            let subtitle = self
                .changes
                .as_ref()
                .map(|changes| changes.mr.title.clone())
                .unwrap_or_else(|| "Approve the selected merge/pull request.".to_owned());
            close = header(ui, "Approve merge/pull request?", &subtitle);
            if !self.requests.is_empty() {
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .id_salt("approve-requests")
                    .show(ui, |ui| {
                        for request in &self.requests {
                            ui.horizontal(|ui| {
                                ui.radio_value(
                                    &mut self.selected,
                                    request.iid,
                                    format!("#{} {}", request.iid, request.title),
                                );
                                ui.weak(&request.author);
                            });
                        }
                    });
            } else if self.changes.is_none() {
                ui.weak("Load a merge or pull request first.");
            }
            if let Some(changes) = &self.changes {
                ui.weak(format!(
                    "{} → {}",
                    changes.mr.source_branch, changes.mr.target_branch
                ));
            }
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let enabled = self.selected > 0 || self.changes.is_some();
                if ui
                    .add_enabled(enabled, egui::Button::new("Approve"))
                    .clicked()
                {
                    let iid = self
                        .changes
                        .as_ref()
                        .map(|changes| changes.mr.iid)
                        .unwrap_or(self.selected);
                    if iid > 0 {
                        actions.push(DialogAction::ApproveReview {
                            iid,
                            forge: self.changes.as_ref().map(|changes| changes.forge),
                        });
                    }
                }
                if let Some(changes) = &self.changes
                    && ui.button("Checkout branch").clicked()
                {
                    actions.push(DialogAction::CheckoutReview {
                        iid: changes.mr.iid,
                        kind: Some(changes.forge),
                        branch: changes.mr.source_branch.clone(),
                    });
                }
                if ui.button("Cancel").clicked() {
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

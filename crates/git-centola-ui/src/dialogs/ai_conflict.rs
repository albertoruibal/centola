use eframe::egui;
use git_centola_backend::conflict_fix::CONFLICT_FIX_INSTRUCTIONS;
use git_centola_types::AiConflictFix;

use super::{DialogAction, header};
use crate::widgets::code_editor::show_readonly;

#[derive(Debug, Default)]
pub struct AiConflictDialog {
    pub open: bool,
    pub path: String,
    pub fix: Option<AiConflictFix>,
    pub status: String,
    pub instructions: String,
}

impl AiConflictDialog {
    pub fn start(&mut self, path: String) {
        self.open = true;
        self.path = path;
        self.fix = None;
        self.status = "Asking the model to merge…".to_owned();
        self.instructions = CONFLICT_FIX_INSTRUCTIONS.to_owned();
    }

    pub fn start_with_instructions(&mut self, path: String, instructions: String) {
        self.start(path);
        self.instructions = instructions;
    }

    pub fn load(&mut self, fix: AiConflictFix) {
        if !self.open || fix.path != self.path {
            return;
        }
        self.fix = Some(fix);
        self.status.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("ai-conflict-dialog"), |ui| {
            ui.set_width(760.0);
            let subtitle = self
                .fix
                .as_ref()
                .map(|fix| {
                    let suffix = if fix.kind == git_centola_types::ConflictFixKind::Delete {
                        " · resolves by deletion"
                    } else {
                        ""
                    };
                    format!("Proposed by {}{suffix}", fix.model)
                })
                .unwrap_or_default();
            close = header(ui, &self.path, &subtitle);
            if let Some(fix) = &self.fix {
                if !fix.explanation.is_empty() {
                    ui.label(&fix.explanation);
                }
                if fix.kind == git_centola_types::ConflictFixKind::Delete {
                    ui.label("The model proposes removing this file.");
                } else {
                    ui.allocate_ui(egui::vec2(ui.available_width(), 420.0), |ui| {
                        show_readonly(
                            ui,
                            &fix.path,
                            fix.content.as_deref().unwrap_or_default(),
                            false,
                        );
                    });
                }
            }
            let status = self.status.clone();
            ui.add_space(8.0);
            super::footer_bar(ui, &status, |ui| {
                if let Some(fix) = &self.fix
                    && ui.button("Apply").clicked()
                {
                    actions.push(DialogAction::ApplyConflictFix {
                        path: fix.path.clone(),
                        kind: fix.kind,
                        content: fix.content.clone(),
                    });
                    self.open = false;
                }
                if ui
                    .add(egui::Button::new((crate::icons::coder_icon(16.0), "Regenerate")).gap(6.0))
                    .clicked()
                {
                    actions.push(DialogAction::ProposeConflictFix {
                        path: self.path.clone(),
                        provider_id: None,
                        instructions: Some(self.instructions.clone()),
                    });
                }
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

use super::*;

impl CentolaApp {
    pub(in crate::app) fn operations_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        ui.horizontal(|ui| {
            ui.label("Merge");
            ui.text_edit_singleline(&mut self.state.merge_branch);
            let enabled = self.repo_id().is_some() && !self.state.merge_branch.trim().is_empty();
            if ui
                .add_enabled(enabled, egui::Button::new("Merge"))
                .clicked()
            {
                actions.push(UiAction::MergeBranch);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Reset");
            ui.text_edit_singleline(&mut self.state.reset_target);
            ui.selectable_value(&mut self.state.reset_mode, ResetMode::Soft, "soft");
            ui.selectable_value(&mut self.state.reset_mode, ResetMode::Mixed, "mixed");
            ui.selectable_value(&mut self.state.reset_mode, ResetMode::Hard, "hard");
            let enabled = self.repo_id().is_some() && !self.state.reset_target.trim().is_empty();
            if ui
                .add_enabled(enabled, egui::Button::new("Reset"))
                .clicked()
            {
                actions.push(UiAction::Reset);
            }
        });
        if self.selected_stash().is_none()
            && let Some(id) = &self.state.selected_commit
        {
            ui.horizontal(|ui| {
                ui.monospace(id);
                if ui.button("Cherry-pick").clicked() {
                    actions.push(UiAction::CherryPick(id.clone()));
                }
                if ui.button("Revert").clicked() {
                    actions.push(UiAction::Revert(id.clone()));
                }
            });
        }
        let operation = self
            .state
            .status
            .as_ref()
            .and_then(|status| status.operation);
        ui.horizontal(|ui| {
            match operation {
                Some(operation) => {
                    ui.colored_label(
                        theme::active_palette(ui).warning,
                        format!("{operation:?} in progress"),
                    );
                }
                None => {
                    ui.weak("No operation in progress");
                }
            }
            if ui
                .add_enabled(operation.is_some(), egui::Button::new("Abort operation"))
                .clicked()
            {
                actions.push(UiAction::AbortOperation);
            }
            if self.ai_available
                && operation.is_some()
                && !self.state.conflicts.is_empty()
                && ui.button("Fix conflicts with AI").clicked()
            {
                actions.push(UiAction::FixConflictsWithAi);
            }
        });
        self.apply_actions(actions, None);
    }
}

use super::*;

impl CentolaApp {
    pub(in crate::app) fn status_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let Some(status) = self.state.status.clone() else {
            ui.label("No status yet.");
            return;
        };
        ui.horizontal(|ui| {
            ui.label(format!(
                "Branch: {}",
                status.branch.as_deref().unwrap_or("detached")
            ));
            if let Some(upstream) = &status.upstream {
                ui.label(format!("upstream: {upstream}"));
            }
            if status.ahead > 0 || status.behind > 0 {
                ui.label(format!("ahead {} / behind {}", status.ahead, status.behind));
            }
            if status.clean {
                ui.colored_label(theme::active_palette(ui).success, "clean");
            } else {
                ui.colored_label(
                    theme::active_palette(ui).warning,
                    format!("{} changed", status.files.len()),
                );
            }
            if let Some(operation) = status.operation {
                ui.colored_label(
                    theme::active_palette(ui).warning,
                    format!("{operation:?} in progress"),
                );
            }
        });
        if status.files.is_empty() {
            return;
        }
        for file in &status.files {
            egui::Sides::new().shrink_left().truncate().show(
                ui,
                |ui| {
                    ui.monospace(format!("{}{}", file.status.index, file.status.worktree));
                    let font = egui::FontId::new(
                        egui::TextStyle::Body.resolve(ui.style()).size,
                        egui::FontFamily::Proportional,
                    );
                    let char_width = ui
                        .ctx()
                        .fonts_mut(|fonts| fonts.glyph_width(&font, '0'))
                        .max(1.0);
                    let padding = ui.spacing().button_padding.x * 2.0 + 4.0;
                    let cols =
                        ((ui.available_width() - padding).max(0.0) / char_width).floor() as usize;
                    ui.label(ellipsize_left(&file.path, cols));
                },
                |ui| {
                    if can_stage(file.status) && ui.small_button("stage").clicked() {
                        actions.push(UiAction::StagePaths(vec![file.path.clone()]));
                    }
                    if can_unstage(file.status) && ui.small_button("unstage").clicked() {
                        actions.push(UiAction::UnstagePaths(vec![file.path.clone()]));
                    }
                    if ui.small_button("diff").clicked() {
                        actions.push(UiAction::LoadWorktreeDiff {
                            path: file.path.clone(),
                            old_path: file.old_path.clone(),
                        });
                    }
                    if ui.small_button("edit").clicked() {
                        actions.push(UiAction::OpenWorktreeFile(file.path.clone()));
                    }
                    if ui
                        .small_button("revert")
                        .on_hover_text("Discard all changes to this file")
                        .clicked()
                    {
                        actions.push(UiAction::RevertPaths(vec![file.path.clone()]));
                    }
                },
            );
        }
        self.apply_actions(actions, None);
    }
}

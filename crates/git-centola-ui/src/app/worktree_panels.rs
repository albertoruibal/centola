use super::*;

impl CentolaApp {
    pub(in crate::app) fn submodules_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let submodules = self.state.submodules.clone();
        ui.horizontal(|ui| {
            if ui.small_button("Update all").clicked() {
                actions.push(UiAction::UpdateSubmodule {
                    path: None,
                    remote: false,
                    init: true,
                });
            }
            if ui.small_button("Sync URLs").clicked() {
                actions.push(UiAction::SyncSubmodules);
            }
        });
        ui.weak("Update fetches the recorded commit; Sync rewrites URLs from .gitmodules.");
        if submodules.is_empty() {
            controls::panel_empty_state(
                ui,
                "No submodules.",
                "Submodules track another repository at a pinned commit.",
                None,
            );
        } else {
            egui::ScrollArea::vertical()
                .id_salt("submodules-list")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let columns = SubmoduleColumns::for_width(ui.available_width());
                    let row_height = ui.spacing().interact_size.y.max(28.0);
                    submodules_header(ui, &columns, row_height);
                    let palette = theme::active_palette(ui);
                    for (index, submodule) in submodules.iter().enumerate() {
                        let response = table_row(
                            ui,
                            row_height,
                            index % 2 == 1,
                            false,
                            egui::Sense::click(),
                            |row| {
                                table_cell_with_tooltip(
                                    row,
                                    columns.path,
                                    row_height,
                                    egui::RichText::new(submodule.path.as_str()).monospace(),
                                    submodule.path.as_str(),
                                );
                                let commit = submodule.id.chars().take(8).collect::<String>();
                                table_cell(
                                    row,
                                    columns.commit,
                                    row_height,
                                    egui::RichText::new(commit).monospace(),
                                );
                                table_cell(
                                    row,
                                    columns.state,
                                    row_height,
                                    submodule_state_text(submodule, palette),
                                );
                                let describe = match submodule.describe.as_deref() {
                                    Some(describe) => egui::RichText::new(describe),
                                    None => egui::RichText::new("—").weak(),
                                };
                                table_cell(row, columns.describe, row_height, describe);
                            },
                        );
                        theme::context_menu(&response, |ui| {
                            self.submodule_menu(ui, &submodule.path, &mut actions);
                        });
                    }
                });
        }
        if let Some((path, commits)) = &self.state.submodule_log {
            ui.add_space(8.0);
            ui.label(format!("{path}: {} commits", commits.len()));
            for commit in commits.iter().take(10) {
                ui.monospace(format!("{}  {}", commit.short_id, commit.summary));
            }
        }
        self.apply_actions(actions, None);
    }

    pub(in crate::app) fn worktrees_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let worktrees = self.state.worktrees.clone();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.repo_id().is_some(), egui::Button::new("New worktree…"))
                .clicked()
            {
                self.open_new_worktree();
            }
            if ui.small_button("Prune").clicked() {
                actions.push(UiAction::PruneWorktrees);
            }
        });
        if worktrees.is_empty() {
            let action = (self.repo_id().is_some()).then_some("New worktree…");
            if controls::panel_empty_state(
                ui,
                "No worktrees.",
                "Worktrees let you check out multiple branches at once.",
                action,
            ) {
                self.open_new_worktree();
            }
        } else {
            egui::ScrollArea::vertical()
                .id_salt("worktrees-list")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let columns = WorktreeColumns::for_width(ui.available_width());
                    let row_height = ui.spacing().interact_size.y.max(28.0);
                    worktrees_header(ui, &columns, row_height);
                    let palette = theme::active_palette(ui);
                    for (index, worktree) in worktrees.iter().enumerate() {
                        let response = table_row(
                            ui,
                            row_height,
                            index % 2 == 1,
                            false,
                            egui::Sense::click(),
                            |row| {
                                let path = worktree.path.display().to_string();
                                table_cell_with_tooltip(
                                    row,
                                    columns.path,
                                    row_height,
                                    egui::RichText::new(path.clone()).monospace(),
                                    path,
                                );
                                let branch = match &worktree.branch {
                                    Some(branch) => {
                                        egui::RichText::new(branch.as_str()).color(palette.accent)
                                    }
                                    None if worktree.detached => {
                                        egui::RichText::new("detached").color(palette.warning)
                                    }
                                    None => egui::RichText::new("—").weak(),
                                };
                                table_cell(row, columns.branch, row_height, branch);
                                let head = worktree
                                    .head
                                    .as_deref()
                                    .map(|head| head.chars().take(8).collect::<String>())
                                    .unwrap_or_else(|| "—".to_owned());
                                table_cell(
                                    row,
                                    columns.head,
                                    row_height,
                                    egui::RichText::new(head).monospace(),
                                );
                                table_cell(
                                    row,
                                    columns.state,
                                    row_height,
                                    worktree_state_text(worktree, palette),
                                );
                            },
                        );
                        if response.double_clicked() {
                            actions.push(UiAction::OpenExplorerWorktree(worktree.path.clone()));
                        }
                        theme::context_menu(&response, |ui| {
                            self.worktree_menu(ui, worktree, &mut actions);
                        });
                    }
                });
        }
        self.apply_actions(actions, None);
    }

    pub(in crate::app) fn stashes_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let mut selected_selector = None;
        let selected_stash = self.selected_stash().map(|stash| stash.selector);
        let stashes = self.state.stashes.clone();
        for stash in &stashes {
            let selected = selected_stash.as_deref() == Some(stash.selector.as_str());
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(selected, format!("{}  {}", stash.selector, stash.message))
                    .clicked()
                {
                    selected_selector = Some(stash.selector.clone());
                }
                if ui.small_button("Apply").clicked() {
                    actions.push(UiAction::StashApply(stash.selector.clone()));
                }
                if ui.small_button("Pop").clicked() {
                    actions.push(UiAction::StashPop(stash.selector.clone()));
                }
                if ui.small_button("Drop").clicked() {
                    actions.push(UiAction::StashDrop(stash.selector.clone()));
                }
            });
        }
        if let Some(selector) = selected_selector {
            self.select_stash(&selector);
        }
        if stashes.is_empty() {
            controls::panel_empty_state(
                ui,
                "No stashes.",
                "Stash uncommitted changes to save them for later.",
                None,
            );
        }
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.state.stash_message);
            ui.checkbox(&mut self.state.stash_include_untracked, "include untracked");
            if ui.button("Stash changes").clicked() {
                actions.push(UiAction::StashPush);
            }
        });
        self.apply_actions(actions, None);
    }
}

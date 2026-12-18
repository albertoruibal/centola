use super::*;

impl CentolaApp {
    pub(in crate::app) fn tag_menu(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        target: &str,
        actions: &mut Vec<UiAction>,
    ) {
        theme::menu_title(ui, format!("Tag {name}"));
        if ui.button("Checkout").clicked() {
            actions.push(UiAction::CheckoutBranch {
                name: name.to_owned(),
                remote: false,
                update: false,
            });
            ui.close();
        }
        if ui.button("Create branch here…").clicked() {
            self.open_name(NameMode::Branch, target.to_owned());
            ui.close();
        }
        if ui.button("Create tag here…").clicked() {
            self.open_name(NameMode::Tag, target.to_owned());
            ui.close();
        }
        if ui.button("Cherry-pick…").clicked() {
            self.open_cherry_pick(target.to_owned());
            ui.close();
        }
        if ui.button("Rebase onto this tag").clicked() {
            self.rebase_onto(target.to_owned());
            ui.close();
        }
        if ui.button("Interactive rebase…").clicked() {
            self.open_rebase(target.to_owned());
            ui.close();
        }
        if ui.button("Reset…").clicked() {
            self.open_reset(target.to_owned());
            ui.close();
        }
        if ui.button("Create worktree here…").clicked() {
            self.open_worktree(target.to_owned());
            ui.close();
        }
        ui.add_space(8.0);
        if ui.button("Copy tag name").clicked() {
            ui.ctx().copy_text(name.to_owned());
            ui.close();
        }
        if ui.button("Delete tag").clicked() {
            actions.push(UiAction::DeleteTag(name.to_owned()));
            ui.close();
        }
    }

    pub(in crate::app) fn branch_menu(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        remote: bool,
        actions: &mut Vec<UiAction>,
    ) {
        theme::menu_title(ui, format!("Branch {name}"));
        if ui.button("Checkout").clicked() {
            actions.push(UiAction::CheckoutBranch {
                name: name.to_owned(),
                remote,
                update: false,
            });
            ui.close();
        }
        if ui.button("Copy branch name").clicked() {
            ui.ctx().copy_text(name.to_owned());
            ui.close();
        }
        if ui.button("Compare with this branch").clicked() {
            actions.push(UiAction::CompareWithBranch(name.to_owned()));
            ui.close();
        }
        if ui.button("Rebase onto this branch").clicked() {
            self.rebase_onto(name.to_owned());
            ui.close();
        }
        if ui.button("Interactive rebase…").clicked() {
            self.open_rebase(name.to_owned());
            ui.close();
        }
        ui.add_space(8.0);
        if remote {
            let (remote_name, branch) = name
                .split_once('/')
                .map(|(remote, branch)| (remote.to_owned(), branch.to_owned()))
                .unwrap_or_else(|| ("origin".to_owned(), name.to_owned()));
            if ui.button("Rename remote branch…").clicked() {
                self.dialogs.prompt.start(
                    format!("Rename {name}"),
                    "New name",
                    branch,
                    PromptIntent::RenameRemoteBranch {
                        remote: remote_name,
                        name: name.to_owned(),
                    },
                );
                ui.close();
            }
        } else if ui.button("Rename branch…").clicked() {
            self.dialogs.prompt.start(
                "Rename branch",
                "New name",
                name.to_owned(),
                PromptIntent::RenameBranch {
                    name: name.to_owned(),
                },
            );
            ui.close();
        }
        let delete_label = if remote {
            "Delete remote branch"
        } else {
            "Delete branch"
        };
        if ui.button(delete_label).clicked() {
            actions.push(UiAction::DeleteBranch {
                name: name.to_owned(),
                force: false,
                remote,
            });
            ui.close();
        }
        if !remote && ui.button("Force delete branch").clicked() {
            actions.push(UiAction::DeleteBranch {
                name: name.to_owned(),
                force: true,
                remote: false,
            });
            ui.close();
        }
    }

    pub(in crate::app) fn submodule_menu(
        &mut self,
        ui: &mut egui::Ui,
        path: &str,
        actions: &mut Vec<UiAction>,
    ) {
        theme::menu_title(ui, format!("Submodule {path}"));
        if ui.button("Update").clicked() {
            actions.push(UiAction::UpdateSubmodule {
                path: Some(path.to_owned()),
                remote: false,
                init: true,
            });
            ui.close();
        }
        if ui.button("Log").clicked() {
            actions.push(UiAction::SubmoduleLog(path.to_owned()));
            ui.close();
        }
        if ui.button("Deinit").clicked() {
            actions.push(UiAction::DeinitSubmodule {
                path: path.to_owned(),
                force: false,
            });
            ui.close();
        }
    }

    pub(in crate::app) fn worktree_menu(
        &mut self,
        ui: &mut egui::Ui,
        worktree: &WorktreeInfo,
        actions: &mut Vec<UiAction>,
    ) {
        let path = &worktree.path;
        let current = self
            .state
            .repo
            .as_ref()
            .is_some_and(|repo| repo.path.as_path() == path.as_path());
        theme::menu_title(ui, format!("Worktree {}", path.display()));
        if !current && !worktree.bare && worktree.prunable.is_none() && ui.button("Open").clicked()
        {
            actions.push(UiAction::OpenWorktree(path.clone()));
            ui.close();
        }
        if ui.button("Copy path").clicked() {
            ui.ctx().copy_text(path.display().to_string());
            ui.close();
        }
        ui.separator();
        if worktree.locked.is_some() {
            if ui.button("Unlock").clicked() {
                actions.push(UiAction::UnlockWorktree(path.clone()));
                ui.close();
            }
        } else if ui.button("Lock…").clicked() {
            actions.push(UiAction::LockWorktree(path.clone()));
            ui.close();
        }
        if ui.button("Move…").clicked() {
            self.dialogs.prompt.start(
                "Move worktree",
                "New path",
                path.display().to_string(),
                PromptIntent::MoveWorktree { path: path.clone() },
            );
            ui.close();
        }
        if !current {
            ui.separator();
            if ui.button("Remove").clicked() {
                actions.push(UiAction::RemoveWorktree {
                    path: path.clone(),
                    force: false,
                });
                ui.close();
            }
            if ui.button("Force remove").clicked() {
                actions.push(UiAction::RemoveWorktree {
                    path: path.clone(),
                    force: true,
                });
                ui.close();
            }
        }
    }

    pub(in crate::app) fn conflict_menu(
        &mut self,
        ui: &mut egui::Ui,
        path: &str,
        actions: &mut Vec<UiAction>,
    ) {
        theme::menu_title(ui, format!("Conflict {path}"));
        if ui.button("Open resolver…").clicked() {
            actions.push(UiAction::LoadConflictSides(path.to_owned()));
            ui.close();
        }
        if ui.button("Use current file").clicked() {
            actions.push(UiAction::ResolveConflictSide {
                path: path.to_owned(),
                side: ConflictResolution::Ours,
            });
            ui.close();
        }
        if ui.button("Use incoming file").clicked() {
            actions.push(UiAction::ResolveConflictSide {
                path: path.to_owned(),
                side: ConflictResolution::Theirs,
            });
            ui.close();
        }
        if self.ai_available && ui.button("Fix with AI…").clicked() {
            actions.push(UiAction::ProposeConflictFix(path.to_owned()));
            ui.close();
        }
        ui.add_space(8.0);
        if ui.button("Copy path").clicked() {
            ui.ctx().copy_text(path.to_owned());
            ui.close();
        }
    }
}

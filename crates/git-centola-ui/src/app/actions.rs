use super::*;
use git_centola_backend::conflict_fix::CONFLICT_FIX_INSTRUCTIONS;

impl CentolaApp {
    pub(in crate::app) fn apply_actions(
        &mut self,
        actions: Vec<UiAction>,
        context: Option<&egui::Context>,
    ) {
        let Some(repo) = self.repo_id() else {
            self.apply_actions_without_repo(actions, context);
            return;
        };
        self.apply_actions_with_repo(repo, actions, context);
    }

    fn apply_actions_without_repo(
        &mut self,
        actions: Vec<UiAction>,
        _context: Option<&egui::Context>,
    ) {
        for action in actions {
            if let UiAction::OpenExplorerWorktree(path) = action {
                self.state.explorer.active_worktree = Some(path);
                self.navigate_to(AppPage::Worktrees);
            }
        }
    }

    fn apply_actions_with_repo(
        &mut self,
        repo: RepoId,
        actions: Vec<UiAction>,
        context: Option<&egui::Context>,
    ) {
        for action in actions {
            match action {
                UiAction::ContinueOperation => {
                    self.send(Command::ContinueOperation { repo });
                }
                UiAction::SkipOperation => {
                    self.send(Command::SkipOperation { repo });
                }
                UiAction::AbortOperation => {
                    self.send(Command::AbortOperation { repo });
                }
                UiAction::LoadConflictSides(path) => {
                    self.open_conflict(path);
                }
                UiAction::ResolveConflictSide { path, side } => {
                    self.send(Command::ResolveConflictSide { repo, path, side });
                }
                UiAction::ProposeConflictFix(path) => {
                    if self.ai_available {
                        self.dialogs.ai_conflict.start(path.clone());
                        self.send(Command::ProposeConflictFix {
                            repo,
                            path,
                            provider_id: None,
                            instructions: Some(CONFLICT_FIX_INSTRUCTIONS.to_owned()),
                        });
                    }
                }
                UiAction::CheckoutBranch {
                    name,
                    remote,
                    update,
                } => {
                    self.send(Command::CheckoutBranch {
                        repo,
                        name,
                        remote,
                        update,
                    });
                }
                UiAction::DeleteBranch {
                    name,
                    force,
                    remote,
                } => {
                    let (title, message, label, warning) = if force && !remote {
                        (
                            "Force delete branch?",
                            format!("Force-delete branch {name}?"),
                            "Force delete",
                            Some(
                                "Unmerged commits on this branch will be removed from the branch. They remain in the reflog until they expire."
                                    .to_owned(),
                            ),
                        )
                    } else if remote {
                        (
                            "Delete remote branch?",
                            format!("Delete remote branch {name}?"),
                            "Delete",
                            Some("This deletes the branch on the remote repository.".to_owned()),
                        )
                    } else {
                        (
                            "Delete branch?",
                            format!("Delete branch {name}?"),
                            "Delete",
                            None,
                        )
                    };
                    self.dialogs.confirm.ask(
                        title,
                        message,
                        label,
                        true,
                        warning,
                        ConfirmIntent::DeleteBranch {
                            name,
                            force,
                            remote,
                        },
                    );
                }
                UiAction::DeleteTag(name) => {
                    self.dialogs.confirm.ask(
                        "Delete tag?",
                        format!("Delete tag {name}?"),
                        "Delete",
                        true,
                        None,
                        ConfirmIntent::DeleteTag { name },
                    );
                }
                UiAction::TestRemote(remote) => {
                    self.send(Command::TestRemote { repo, remote });
                }
                UiAction::RemoveRemote(name) => {
                    self.dialogs.confirm.ask(
                        "Remove remote?",
                        format!("Remove remote {name}?"),
                        "Remove",
                        true,
                        Some(
                            "This removes the remote configuration and its remote-tracking branches."
                                .to_owned(),
                        ),
                        ConfirmIntent::RemoveRemote { name },
                    );
                }
                UiAction::UpdateSubmodule { path, remote, init } => {
                    self.send(Command::UpdateSubmodule {
                        repo,
                        path,
                        remote,
                        init,
                    });
                }
                UiAction::SyncSubmodules => {
                    self.send(Command::SyncSubmodules { repo });
                }
                UiAction::DeinitSubmodule { path, force } => {
                    self.send(Command::DeinitSubmodule { repo, path, force });
                }
                UiAction::SubmoduleLog(path) => {
                    self.open_submodule_log(path);
                }
                UiAction::OpenWorktree(path) => {
                    self.send(Command::OpenRepo { path });
                }
                UiAction::LockWorktree(path) => {
                    self.dialogs.prompt.start(
                        "Lock worktree",
                        "Reason (optional)",
                        "",
                        PromptIntent::LockWorktree { path },
                    );
                }
                UiAction::UnlockWorktree(path) => {
                    self.send(Command::UnlockWorktree { repo, path });
                }
                UiAction::RemoveWorktree { path, force } => {
                    self.dialogs.confirm.ask(
                        "Remove worktree?",
                        format!("Remove worktree {}?", path.display()),
                        "Remove",
                        true,
                        None,
                        ConfirmIntent::RemoveWorktree { path, force },
                    );
                }
                UiAction::PruneWorktrees => {
                    self.send(Command::PruneWorktrees { repo });
                }
                UiAction::LoadDiff { id, path } => {
                    let subtitle = self
                        .state
                        .stashes
                        .iter()
                        .find(|stash| stash.id == id)
                        .map(|stash| format!("Stash {}", stash.selector))
                        .unwrap_or_else(|| format!("Commit {}", crate::dialogs::short(&id, 8)));
                    self.open_diff_loading(path.clone(), subtitle);
                    self.send(Command::Diff { repo, id, path });
                }
                UiAction::LoadWorktreeDiff { path, old_path } => {
                    self.open_diff_loading(path.clone(), "Working tree".to_owned());
                    self.send(Command::WorktreeDiff {
                        repo,
                        path,
                        old_path,
                    });
                }
                UiAction::OpenWorktreeFile(path) => {
                    self.open_worktree_file(path);
                }
                UiAction::OpenExplorerWorktree(path) => {
                    self.state.explorer.active_worktree = Some(path);
                    self.navigate_to(AppPage::Worktrees);
                }
                UiAction::RefreshExplorer { worktree } => {
                    self.state
                        .explorer
                        .listings
                        .retain(|(wt, _), _| wt != &worktree);
                    self.state.explorer.failed.retain(|(wt, _)| wt != &worktree);
                }
                UiAction::RefreshExplorerDir { worktree, path } => {
                    self.request_explorer_listing(worktree, path);
                }
                UiAction::ToggleExplorerDir { worktree, path } => {
                    let key = (worktree.clone(), path.clone());
                    if self.state.explorer.expanded.remove(&key) {
                        // Collapsed; nothing to load.
                    } else {
                        self.state.explorer.expanded.insert(key);
                        if !self
                            .state
                            .explorer
                            .listings
                            .contains_key(&(worktree.clone(), path.clone()))
                        {
                            self.request_explorer_listing(worktree, path);
                        }
                    }
                }
                UiAction::OpenExplorerFile { worktree, path } => {
                    self.open_explorer_file(worktree, path);
                }
                UiAction::NewExplorerEntry {
                    worktree,
                    parent,
                    is_dir,
                } => {
                    let title = if is_dir { "New folder" } else { "New file" };
                    let label = if is_dir { "Folder name" } else { "File name" };
                    self.dialogs.prompt.start(
                        title,
                        label,
                        "",
                        PromptIntent::CreateExplorerEntry {
                            worktree,
                            parent,
                            is_dir,
                        },
                    );
                }
                UiAction::RenameExplorerEntry { worktree, path } => {
                    let name = path.rsplit('/').next().unwrap_or(path.as_str());
                    self.dialogs.prompt.start(
                        "Rename",
                        "New name",
                        name.to_owned(),
                        PromptIntent::RenameExplorerEntry { worktree, path },
                    );
                }
                UiAction::DeleteExplorerEntry {
                    worktree,
                    path,
                    is_dir,
                } => {
                    let message = if is_dir {
                        format!("Delete folder {path} and everything inside it?")
                    } else {
                        format!("Delete file {path}?")
                    };
                    self.dialogs.confirm.ask(
                        "Delete entry?",
                        message,
                        "Delete",
                        true,
                        Some("This permanently removes it from the worktree.".to_owned()),
                        ConfirmIntent::DeleteExplorerEntry {
                            worktree,
                            path,
                            is_dir,
                        },
                    );
                }
                UiAction::StagePaths(paths) => {
                    self.send(Command::StagePaths { repo, paths });
                }
                UiAction::UnstagePaths(paths) => {
                    self.send(Command::UnstagePaths { repo, paths });
                }
                UiAction::RevertPaths(paths) => {
                    self.confirm_revert_paths(paths);
                }
                UiAction::AddToGitignore(paths) => {
                    self.send(Command::AddToGitignore { repo, paths });
                }
                UiAction::StashApply(selector) => {
                    self.send(Command::StashApply { repo, selector });
                }
                UiAction::StashPop(selector) => {
                    self.send(Command::StashPop { repo, selector });
                }
                UiAction::StashDrop(selector) => {
                    self.send(Command::StashDrop { repo, selector });
                }
                UiAction::StashPush => {
                    self.send(Command::StashPush {
                        repo,
                        message: self.state.stash_message.clone(),
                        include_untracked: self.state.stash_include_untracked,
                    });
                }
                UiAction::MergeBranch => {
                    self.send(Command::MergeBranch {
                        repo,
                        branch: self.state.merge_branch.trim().to_owned(),
                        no_ff: true,
                    });
                }
                UiAction::Reset => {
                    let target = self.state.reset_target.trim().to_owned();
                    let mode = self.state.reset_mode;
                    if mode == ResetMode::Hard {
                        self.dialogs.confirm.ask(
                            "Hard reset?",
                            format!("Reset to {target} in hard mode?"),
                            "Reset hard",
                            true,
                            Some("All uncommitted changes will be discarded.".to_owned()),
                            ConfirmIntent::HardReset { target },
                        );
                    } else {
                        self.send(Command::Reset { repo, target, mode });
                    }
                }
                UiAction::CherryPick(id) => {
                    self.send(Command::CherryPick {
                        repo,
                        id,
                        mainline: None,
                        record: false,
                    });
                }
                UiAction::Revert(id) => {
                    self.send(Command::Revert {
                        repo,
                        id,
                        mainline: None,
                    });
                }
                UiAction::EditCommitMessage(id) => {
                    self.open_edit_commit_message(id);
                }
                UiAction::EditCommitFile { id, path } => {
                    self.open_edit_commit_file(id, path);
                }
                UiAction::PromptEditCommitFile(id) => {
                    self.prompt_edit_commit_file(id);
                }
                UiAction::ReviewWithAi(id) => {
                    self.review_commit(repo, id);
                }
                UiAction::CompareWithBranch(branch) => {
                    self.compare_with_branch(branch);
                }
            }
        }
        if let Some(context) = context {
            context.request_repaint();
        }
    }
}

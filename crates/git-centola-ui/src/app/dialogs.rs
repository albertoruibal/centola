use super::*;
use git_centola_backend::conflict_fix::CONFLICT_FIX_INSTRUCTIONS;

impl CentolaApp {
    pub(in crate::app) fn open_settings(&mut self) {
        self.dialogs.settings.start(self.theme);
        self.send(Command::GetSettings);
    }

    pub(in crate::app) fn open_conflict(&mut self, path: String) {
        self.dialogs.conflict.operation = self
            .state
            .status
            .as_ref()
            .and_then(|status| status.operation);
        self.dialogs.conflict.start(path.clone());
        if let Some(repo) = self.repo_id() {
            self.send(Command::ConflictSides { repo, path });
        }
    }

    pub(in crate::app) fn open_submodule_log(&mut self, path: String) {
        self.dialogs.submodule_log.start(path.clone());
        if let Some(repo) = self.repo_id() {
            self.send(Command::SubmoduleLog {
                repo,
                path,
                limit: 100,
            });
        }
    }

    pub(in crate::app) fn open_diff_loading(&mut self, path: String, subtitle: String) {
        self.dialogs.diff.start_loading(path, subtitle);
    }

    pub(in crate::app) fn apply_diff_view(&mut self, ctx: &egui::Context, layout: DiffView) {
        self.diff_view = layout;
        self.diff_viewer.layout = layout;
        self.dialogs.diff.viewer.layout = layout;
        self.dialogs.commit.viewer.layout = layout;
        store_layout(ctx, layout);
    }

    pub(in crate::app) fn sync_diff_view(&mut self, ctx: &egui::Context) {
        let Some(layout) = shared_layout(ctx) else {
            return;
        };
        if layout == self.diff_view {
            return;
        }
        self.apply_diff_view(ctx, layout);
        self.send(Command::UpdateSettings {
            patch: Box::new(SettingsPatch {
                ui: Some(UiSettingsPatch {
                    diff_view: Some(layout),
                    ..UiSettingsPatch::default()
                }),
                ..SettingsPatch::default()
            }),
        });
    }

    pub(in crate::app) fn handle_dialog_actions(
        &mut self,
        ctx: &egui::Context,
        actions: Vec<DialogAction>,
    ) {
        let repo = self.repo_id();
        for action in actions {
            match action {
                DialogAction::Commit { message, paths } => {
                    if let Some(repo) = repo {
                        let total = self
                            .state
                            .status
                            .as_ref()
                            .map(|status| status.files.len())
                            .unwrap_or(paths.len());
                        let all = total == paths.len();
                        if !all && !paths.is_empty() {
                            self.send(Command::StagePaths {
                                repo,
                                paths: paths.clone(),
                            });
                        }
                        self.send(Command::Commit { repo, message, all });
                    }
                }
                DialogAction::GenerateCommitMessage { paths } => {
                    if !self.ai_available {
                        continue;
                    }
                    if let Some(repo) = repo {
                        self.send(Command::GenerateCommitMessage {
                            repo,
                            paths,
                            provider_id: None,
                        });
                    }
                }
                DialogAction::EditCommitMessage { id, message } => {
                    if let Some(repo) = repo {
                        self.send(Command::EditCommitMessage { repo, id, message });
                    }
                }
                DialogAction::LoadRebasePlan { onto } => {
                    if let Some(repo) = repo {
                        self.send(Command::RebasePlan { repo, onto });
                    }
                }
                DialogAction::ExecuteRebase { onto, items } => {
                    if let Some(repo) = repo {
                        self.send(Command::ExecuteRebase { repo, onto, items });
                    }
                }
                DialogAction::Reset { target, mode } => {
                    if let Some(repo) = repo {
                        self.send(Command::Reset { repo, target, mode });
                    }
                }
                DialogAction::Stash {
                    message,
                    include_untracked,
                } => {
                    if let Some(repo) = repo {
                        self.send(Command::StashPush {
                            repo,
                            message,
                            include_untracked,
                        });
                    }
                }
                DialogAction::AddWorktree {
                    path,
                    branch,
                    start_point,
                } => {
                    if let Some(repo) = repo {
                        self.send(Command::AddWorktree {
                            repo,
                            path,
                            branch,
                            create_branch: true,
                            start_point,
                        });
                    }
                }
                DialogAction::CreateBranch { name, start_point } => {
                    if let Some(repo) = repo {
                        self.send(Command::CreateBranch {
                            repo,
                            name,
                            start_point,
                        });
                    }
                }
                DialogAction::CreateTag { name, target } => {
                    if let Some(repo) = repo {
                        self.send(Command::CreateTag { repo, name, target });
                    }
                }
                DialogAction::CherryPick {
                    id,
                    mainline,
                    record,
                } => {
                    if let Some(repo) = repo {
                        self.send(Command::CherryPick {
                            repo,
                            id,
                            mainline,
                            record,
                        });
                    }
                }
                DialogAction::UpdateSettings { patch } => {
                    if let Some(layout) = patch.ui.as_ref().and_then(|ui| ui.diff_view) {
                        self.apply_diff_view(ctx, layout);
                    }
                    self.send(Command::UpdateSettings { patch });
                }
                DialogAction::LoadAiModels { provider_id } => {
                    self.send(Command::ListAiModels { provider_id });
                }
                DialogAction::TestAi { provider_id } => {
                    self.send(Command::TestAi { provider_id });
                }
                DialogAction::TestForge { forge } => {
                    self.send(Command::ForgeTest { forge: Some(forge) });
                }
                DialogAction::LoadContents {
                    hash,
                    path,
                    old_path,
                } => {
                    self.dialogs.code.start(path.clone(), hash.clone());
                    if let Some(repo) = repo {
                        self.send(Command::FileContents {
                            repo,
                            hash,
                            path,
                            old_path,
                        });
                    }
                }
                DialogAction::ResolveConflict { path, content } => {
                    if let Some(repo) = repo {
                        self.send(Command::ResolveConflict {
                            repo,
                            path,
                            content,
                        });
                    }
                }
                DialogAction::ResolveSide { path, side } => {
                    if let Some(repo) = repo {
                        self.send(Command::ResolveConflictSide { repo, path, side });
                    }
                }
                DialogAction::ProposeConflictFix {
                    path,
                    provider_id,
                    instructions,
                } => {
                    if !self.ai_available {
                        continue;
                    }
                    let Some(repo) = repo else {
                        continue;
                    };
                    let text = instructions.unwrap_or_else(|| CONFLICT_FIX_INSTRUCTIONS.to_owned());
                    self.dialogs.agent_prompt.start(
                        AgentPromptIntent::ConflictFix {
                            repo,
                            path,
                            provider_id,
                        },
                        "Fix merge conflict with AI",
                        "Review the instructions before asking the model to merge.",
                        "The conflict's BASE, OURS, and THEIRS contents are appended automatically.",
                        text,
                    );
                }
                DialogAction::ApplyConflictFix {
                    path,
                    kind,
                    content,
                } => {
                    if let Some(repo) = repo {
                        self.send(Command::ApplyConflictFix {
                            repo,
                            path,
                            kind,
                            content,
                        });
                    }
                }
                DialogAction::SubmoduleLog { path } => {
                    if let Some(repo) = repo {
                        self.send(Command::SubmoduleLog {
                            repo,
                            path,
                            limit: 100,
                        });
                    }
                }
                DialogAction::ReviewLog { job_id, index } => {
                    let repo = self.dialogs.review_log.repo().or(repo);
                    if let Some(repo) = repo {
                        self.send(Command::ReviewLog {
                            repo,
                            job_id,
                            index: index as u32,
                        });
                    }
                }
                DialogAction::ExportReviewLog {
                    job_id,
                    suggested_name,
                } => {
                    let repo = self.dialogs.review_log.repo().or(repo);
                    if let Some(repo) = repo
                        && let Some(path) = host::save_model_log(&suggested_name)
                    {
                        self.send(Command::ExportReviewLog { repo, job_id, path });
                    }
                }
                DialogAction::ResumeReviewAtStep { job_id, index } => {
                    if let Some(repo) = repo {
                        self.send(Command::ResumeReviewAtStep {
                            repo,
                            job_id,
                            index: index as u32,
                        });
                    }
                }
                DialogAction::CheckoutReview { iid, kind, branch } => {
                    if let Some(repo) = repo {
                        self.send(Command::CheckoutReviewBranch {
                            repo,
                            iid,
                            kind,
                            branch,
                        });
                    }
                }
                DialogAction::ApproveReview { iid, forge } => {
                    if let Some(repo) = repo {
                        self.send(Command::ApproveReview { repo, iid, forge });
                    }
                }
                DialogAction::StartCompareReview { base, head } => {
                    if !self.ai_available {
                        continue;
                    }
                    if let Some(repo) = repo {
                        let subtitle = format!("{base} → {head}");
                        self.dialogs.agent_prompt.start(
                            AgentPromptIntent::CompareReview {
                                repo,
                                base,
                                head,
                            },
                            "Start code review",
                            subtitle,
                            "Instructions for this review run only; other reviewer settings are unchanged.",
                            self.review_rule.instructions.clone(),
                        );
                    }
                }
                DialogAction::Confirm(intent) => {
                    let Some(repo) = repo else {
                        continue;
                    };
                    match intent {
                        ConfirmIntent::DeleteBranch {
                            name,
                            force,
                            remote,
                        } => {
                            self.send(Command::DeleteBranch {
                                repo,
                                name,
                                force,
                                remote,
                            });
                        }
                        ConfirmIntent::DeleteTag { name } => {
                            self.send(Command::DeleteTag { repo, name });
                        }
                        ConfirmIntent::DeleteStash { selector } => {
                            self.send(Command::StashDrop { repo, selector });
                        }
                        ConfirmIntent::RemoveWorktree { path, force } => {
                            self.send(Command::RemoveWorktree { repo, path, force });
                        }
                        ConfirmIntent::HardReset { target } => {
                            self.send(Command::Reset {
                                repo,
                                target,
                                mode: ResetMode::Hard,
                            });
                        }
                        ConfirmIntent::ForcePush { remote, branch } => {
                            self.dialogs.sync.start(
                                "Force-pushing…",
                                format!("{branch} → {remote} (with lease)"),
                            );
                            self.send(Command::Push {
                                repo,
                                remote,
                                branch,
                                set_upstream: false,
                                force_with_lease: true,
                            });
                        }
                        ConfirmIntent::MergeAgentSession { key, job_id } => {
                            if let Some(index) = self.coder.index_of_key(key) {
                                let repo = self.coder.sessions[index].repo;
                                self.send_with(
                                    Command::MergeAgentResult { repo, job_id },
                                    Some(PendingTarget::CoderWindow { key }),
                                );
                            }
                        }
                        ConfirmIntent::DeleteSavedSession { repo, id, window } => {
                            self.send_with(
                                Command::DeleteSavedSession { repo, id },
                                Some(PendingTarget::SavedSessions { repo, kind: window }),
                            );
                        }
                        ConfirmIntent::Generic => {}
                    }
                }
                DialogAction::Prompt { intent, value } => {
                    let Some(repo) = repo else {
                        continue;
                    };
                    match intent {
                        PromptIntent::RenameBranch { name } => {
                            self.send(Command::RenameBranch {
                                repo,
                                name,
                                new_name: value,
                            });
                        }
                        PromptIntent::RenameRemoteBranch { remote, name } => {
                            self.send(Command::RenameRemoteBranch {
                                repo,
                                remote,
                                name,
                                new_name: value,
                            });
                        }
                        PromptIntent::MoveWorktree { path } => {
                            self.send(Command::MoveWorktree {
                                repo,
                                path,
                                to: value.into(),
                            });
                        }
                        PromptIntent::LockWorktree { path } => {
                            self.send(Command::LockWorktree {
                                repo,
                                path,
                                reason: Some(value),
                            });
                        }
                    }
                }
                DialogAction::AgentPrompt { intent, text } => {
                    self.confirm_agent_prompt(intent, text);
                }
                DialogAction::SetTheme(theme) => {
                    self.theme = theme;
                    self.pending_theme = Some(theme);
                    self.send(Command::UpdateSettings {
                        patch: Box::new(SettingsPatch {
                            ui: Some(UiSettingsPatch {
                                theme: Some(theme),
                                ..UiSettingsPatch::default()
                            }),
                            theme: Some(theme),
                            ..SettingsPatch::default()
                        }),
                    });
                }
                DialogAction::CloseAll => {}
            }
        }
    }
}

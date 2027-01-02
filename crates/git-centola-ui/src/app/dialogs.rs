use super::*;

impl CentolaApp {
    pub(in crate::app) fn open_settings(&mut self) {
        self.page = AppPage::Settings;
        self.dialogs.settings.start(self.theme);
        self.sync_web_status_to_dialog();
        self.send(Command::GetSettings);
    }

    pub(in crate::app) fn open_conflict(&mut self, path: String) {
        self.dialogs.conflict.operation = self
            .state
            .status
            .as_ref()
            .and_then(|status| status.operation);
        self.dialogs.conflict.ai_available = self.ai_available;
        self.dialogs.conflict.start(path.clone());
        if let Some(repo) = self.repo_id() {
            self.send(Command::ConflictSides { repo, path });
        }
    }

    /// Start a coder session that resolves every conflicted file of the
    /// in-progress operation in the repository's own checkout and continues
    /// it. The backend builds the task from the operation and its conflicts.
    pub(in crate::app) fn start_conflict_fix_session(&mut self) {
        let Some(repo) = self.repo_id() else {
            return;
        };
        let key = self.coder.add_coder_session(repo, None);
        if let Some(index) = self.coder.index_of_key(key) {
            if let Some(agent) = self.coder.sessions[index].coder.as_mut() {
                agent.starting = true;
                agent.status.set_info("Starting conflict-fix session…");
            }
            self.send_with(
                Command::StartAgentJob {
                    repo,
                    mode: git_centola_types::AgentTaskMode::Build,
                    task: String::new(),
                    images: Vec::new(),
                    base_ref: None,
                    provider_id: None,
                    model: None,
                    network_allowed: None,
                    test_command: None,
                    merge_on_finish: false,
                    fix_conflicts: true,
                    main_worktree: true,
                },
                Some(PendingTarget::CoderWindow { key }),
            );
            self.show_agent_page(AppPage::Coder);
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

    /// Ask for confirmation before discarding working-tree changes to `paths`.
    pub(in crate::app) fn confirm_revert_paths(&mut self, paths: Vec<String>) {
        self.dialogs.confirm.ask(
            "Revert selected files?",
            "The selected files will be restored to the last commit.",
            "Revert",
            true,
            Some(
                "This permanently discards staged and unstaged changes to the selected files, including untracked files."
                    .to_owned(),
            ),
            ConfirmIntent::RevertPaths { paths },
        );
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
                        if !all {
                            let mut unstage = Vec::new();
                            if let Some(status) = &self.state.status {
                                for file in &status.files {
                                    if paths.iter().any(|path| path == &file.path) {
                                        continue;
                                    }
                                    if file.status.index == ' ' || file.status.index == '?' {
                                        continue;
                                    }
                                    if !unstage.contains(&file.path) {
                                        unstage.push(file.path.clone());
                                    }
                                    if let Some(old_path) = &file.old_path
                                        && !unstage.contains(old_path)
                                    {
                                        unstage.push(old_path.clone());
                                    }
                                }
                            }
                            if !unstage.is_empty() {
                                self.send(Command::UnstagePaths {
                                    repo,
                                    paths: unstage,
                                });
                            }
                            if !paths.is_empty() {
                                self.send(Command::StagePaths {
                                    repo,
                                    paths: paths.clone(),
                                });
                            }
                        }
                        self.send(Command::Commit { repo, message, all });
                    }
                }
                DialogAction::RevertPaths { paths } => {
                    self.confirm_revert_paths(paths);
                }
                DialogAction::AddToGitignore { paths } => {
                    if let Some(repo) = repo {
                        self.send(Command::AddToGitignore { repo, paths });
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
                DialogAction::EditCommitFile { id, path, content } => {
                    if let Some(repo) = repo {
                        self.send(Command::EditCommitFile {
                            repo,
                            id,
                            path,
                            content,
                        });
                    }
                }
                DialogAction::OpenWorktreeFile { path } => {
                    self.dialogs.commit.open = false;
                    self.open_worktree_file(path);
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
                DialogAction::AddRemote {
                    name,
                    fetch_url,
                    push_url,
                } => {
                    if let Some(repo) = repo {
                        self.send(Command::AddRemote {
                            repo,
                            name,
                            fetch_url,
                            push_url,
                        });
                    }
                }
                DialogAction::UpdateRemote {
                    name,
                    new_name,
                    fetch_url,
                    push_url,
                } => {
                    if let Some(repo) = repo {
                        self.send(Command::UpdateRemote {
                            repo,
                            name,
                            new_name,
                            fetch_url,
                            push_url,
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
                DialogAction::OpenSkillEditor { id } => {
                    self.navigate_to(AppPage::Skills);
                    self.open_skill_editor(id);
                }
                DialogAction::SaveSkill {
                    id,
                    name,
                    description,
                    body,
                } => {
                    self.dialogs.skill_editor.status = "Saving…".to_owned();
                    self.send(Command::SaveSkill {
                        id,
                        name,
                        description,
                        body,
                    });
                }
                DialogAction::DeleteSkill { id } => {
                    self.confirm_delete_skills(vec![id]);
                }
                DialogAction::DeleteSkills { ids } => {
                    self.confirm_delete_skills(ids);
                }
                DialogAction::SetSkillEnabled { id, enabled } => {
                    if let Some(skill) = self.skills.skills.iter_mut().find(|skill| skill.id == id)
                    {
                        skill.enabled = enabled;
                    }
                    self.send(Command::SetSkillEnabled { id, enabled });
                }
                DialogAction::SetSkillsEnabled { ids, enabled } => {
                    for id in ids {
                        if let Some(skill) =
                            self.skills.skills.iter_mut().find(|skill| skill.id == id)
                        {
                            skill.enabled = enabled;
                        }
                        self.send(Command::SetSkillEnabled {
                            id: id.clone(),
                            enabled,
                        });
                    }
                }
                DialogAction::InstallSkillRepository { repo } => {
                    self.skills.installing = Some(repo.clone());
                    self.skills.error = None;
                    self.skills.status = Some(format!("Installing {repo}…"));
                    self.dialogs
                        .skill_download
                        .set_installing(Some(repo.clone()));
                    self.send(Command::InstallSkillRepository { repo });
                }
                DialogAction::UpdateSettings { patch } => {
                    if let Some(layout) = patch.ui.as_ref().and_then(|ui| ui.diff_view) {
                        self.apply_diff_view(ctx, layout);
                    }
                    if let Some(token) = patch
                        .agent
                        .as_ref()
                        .and_then(|agent| agent.web_token.clone())
                    {
                        self.web.set_token(token);
                    }
                    self.send(Command::UpdateSettings { patch });
                }
                DialogAction::RegenerateWebToken => self.regenerate_web_token(),
                DialogAction::RebuildSandboxImage { clean } => {
                    self.dialogs.sandbox_rebuild.start(clean);
                    self.send(Command::RebuildSandboxImage { clean });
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
                DialogAction::FixConflictsWithAi => {
                    if self.ai_available {
                        self.start_conflict_fix_session();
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
                DialogAction::ReviewTrace { job_id, index } => {
                    let repo = self.dialogs.review_log.repo().or(repo);
                    if let Some(repo) = repo {
                        self.send(Command::ReviewTrace {
                            repo,
                            job_id,
                            index,
                        });
                    }
                }
                DialogAction::AgentTrace { job_id, index } => {
                    let repo = self.dialogs.review_log.repo().or(repo);
                    if let Some(repo) = repo {
                        self.send(Command::AgentTrace {
                            repo,
                            job_id,
                            index,
                        });
                    }
                }
                DialogAction::AuditTrace { job_id, index } => {
                    let repo = self.dialogs.review_log.repo().or(repo);
                    if let Some(repo) = repo {
                        self.send(Command::AuditTrace {
                            repo,
                            job_id,
                            index,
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
                DialogAction::AuditLog { job_id, index } => {
                    let repo = self.dialogs.review_log.repo().or(repo);
                    if let Some(repo) = repo {
                        self.send(Command::AuditLog {
                            repo,
                            job_id,
                            index: index as u32,
                        });
                    }
                }
                DialogAction::ExportAgentLog {
                    job_id,
                    suggested_name,
                } => {
                    let repo = self.dialogs.review_log.repo().or(repo);
                    if let Some(repo) = repo
                        && let Some(path) = host::save_model_log(&suggested_name)
                    {
                        self.send(Command::ExportAgentLog { repo, job_id, path });
                    }
                }
                DialogAction::ExportAuditLog {
                    job_id,
                    suggested_name,
                } => {
                    let repo = self.dialogs.review_log.repo().or(repo);
                    if let Some(repo) = repo
                        && let Some(path) = host::save_model_log(&suggested_name)
                    {
                        self.send(Command::ExportAuditLog { repo, job_id, path });
                    }
                }
                DialogAction::ResumeReviewAtStep { job_id, index } => {
                    let repo = self.dialogs.review_log.repo().or(repo);
                    if let Some(repo) = repo {
                        self.send(Command::ResumeReviewAtStep {
                            repo,
                            job_id,
                            index: index as u32,
                        });
                    }
                }
                DialogAction::ResumeAuditAtStep { job_id, index } => {
                    let repo = self.dialogs.review_log.repo().or(repo);
                    if let Some(repo) = repo {
                        self.send(Command::ResumeAuditAtStep {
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
                        self.dialogs.compare.open = false;
                        self.open_review_prompt(
                            repo,
                            ReviewStartTarget::Compare { base, head },
                            self.review_rule.instructions.clone(),
                        );
                    }
                }
                DialogAction::StartCompareAudit { base, head } => {
                    if !self.ai_available {
                        continue;
                    }
                    if let Some(repo) = repo {
                        self.dialogs.compare.open = false;
                        self.open_audit_prompt(
                            repo,
                            AuditScope::Compare { base, head },
                            self.audit_rule.instructions.clone(),
                        );
                    }
                }
                DialogAction::Confirm(intent) => {
                    if let ConfirmIntent::DeleteSkills { ids } = intent {
                        for id in ids {
                            self.send(Command::DeleteSkill { id });
                        }
                        continue;
                    }
                    if let ConfirmIntent::InitializeRepository { path } = intent {
                        self.send_with_repo(None, Command::InitRepo { path }, None);
                        continue;
                    }
                    let Some(repo) = repo else {
                        continue;
                    };
                    match intent {
                        ConfirmIntent::DeleteBranch {
                            name,
                            force,
                            remote,
                        } => {
                            self.send_with(
                                Command::DeleteBranch {
                                    repo,
                                    name: name.clone(),
                                    force,
                                    remote,
                                },
                                Some(PendingTarget::DeleteBranch {
                                    name,
                                    remote,
                                    force,
                                }),
                            );
                        }
                        ConfirmIntent::DeleteTag { name } => {
                            self.send(Command::DeleteTag { repo, name });
                        }
                        ConfirmIntent::DeleteStash { selector } => {
                            self.send(Command::StashDrop { repo, selector });
                        }
                        ConfirmIntent::RemoveWorktree { path, force } => {
                            self.send_with(
                                Command::RemoveWorktree {
                                    repo,
                                    path: path.clone(),
                                    force,
                                },
                                Some(PendingTarget::RemoveWorktree { path, force }),
                            );
                        }
                        ConfirmIntent::RemoveRemote { name } => {
                            self.send(Command::RemoveRemote { repo, name });
                        }
                        ConfirmIntent::HardReset { target } => {
                            self.send(Command::Reset {
                                repo,
                                target,
                                mode: ResetMode::Hard,
                            });
                        }
                        ConfirmIntent::RevertPaths { paths } => {
                            self.send(Command::RevertPaths { repo, paths });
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
                        ConfirmIntent::RebaseMergeAgentSession { key, job_id } => {
                            if let Some(index) = self.coder.index_of_key(key) {
                                let repo = self.coder.sessions[index].repo;
                                self.send_with(
                                    Command::RebaseAndMergeAgent { repo, job_id },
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
                        ConfirmIntent::CloseEditorTab { key } => {
                            self.close_editor_tab(key);
                        }
                        ConfirmIntent::DeleteExplorerEntry {
                            worktree,
                            path,
                            is_dir,
                        } => {
                            let parent = path
                                .rsplit_once('/')
                                .map(|(parent, _)| parent.to_owned())
                                .unwrap_or_default();
                            self.send_with_repo(
                                Some(repo),
                                Command::DeletePath {
                                    repo,
                                    worktree: worktree.clone(),
                                    path,
                                    recursive: is_dir,
                                },
                                Some(PendingTarget::ExplorerMutation { worktree, parent }),
                            );
                        }
                        ConfirmIntent::DeleteSkills { .. }
                        | ConfirmIntent::InitializeRepository { .. }
                        | ConfirmIntent::Generic => {}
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
                        PromptIntent::EditCommitFile { id } => {
                            self.open_edit_commit_file(id, value);
                        }
                        PromptIntent::CreateExplorerEntry {
                            worktree,
                            parent,
                            is_dir,
                        } => {
                            let path = if parent.is_empty() {
                                value.clone()
                            } else {
                                format!("{parent}/{value}")
                            };
                            let parent_key = parent.clone();
                            self.send_with_repo(
                                Some(repo),
                                Command::CreateFile {
                                    repo,
                                    worktree: worktree.clone(),
                                    path,
                                    is_dir,
                                },
                                Some(PendingTarget::ExplorerMutation {
                                    worktree,
                                    parent: parent_key,
                                }),
                            );
                        }
                        PromptIntent::RenameExplorerEntry { worktree, path } => {
                            let parent = path
                                .rsplit_once('/')
                                .map(|(parent, _)| parent.to_owned())
                                .unwrap_or_default();
                            self.send_with_repo(
                                Some(repo),
                                Command::RenamePath {
                                    repo,
                                    worktree: worktree.clone(),
                                    path,
                                    new_name: value,
                                },
                                Some(PendingTarget::ExplorerMutation { worktree, parent }),
                            );
                        }
                    }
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
                DialogAction::OpenUrl(url) => {
                    if host::is_openable_url(&url) {
                        host::open_external(ctx, &url);
                    }
                }
                DialogAction::CloseAll => {}
            }
        }
    }
}

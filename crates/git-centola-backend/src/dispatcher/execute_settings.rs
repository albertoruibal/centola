use super::*;

impl Backend {
    pub(super) async fn execute_settings(
        &mut self,
        command: Command,
        cancel: &CancellationToken,
    ) -> Result<CommandResult, BackendError> {
        match command {
            Command::GetSettings => Ok(CommandResult::SettingsLoaded {
                settings: self.settings.public(),
            }),
            Command::UpdateSettings { patch } => {
                let comment_prefix = patch
                    .review
                    .as_ref()
                    .and_then(|review| review.comment_prefix.clone());
                let mut next = self.settings.clone();
                next.apply_patch(*patch);
                self.settings = next;
                self.settings.save(&self.paths)?;
                if let Err(warning) = self.settings.validate() {
                    eprintln!("Centola settings warning: {warning}");
                }
                if let Some(prefix) = comment_prefix {
                    self.reviews.set_live_comment_prefix(&prefix);
                }
                Ok(CommandResult::SettingsUpdated {
                    settings: self.settings.public(),
                })
            }
            Command::RebuildSandboxImage => {
                let runtime =
                    crate::agent::sandbox::resolve_runtime(self.settings.sandbox_backend).await;
                let mut image =
                    crate::agent::sandbox::ensure_image(runtime, &self.settings.dockerfile, true)
                        .await?;
                let worktree_roots = [
                    self.settings.worktree_root.clone(),
                    self.settings.agent.worktree_root.clone(),
                    self.settings.reviewer.worktree_root.clone(),
                    self.settings.auditor.worktree_root.clone(),
                ];
                let mut configured_roots: Vec<Option<std::path::PathBuf>> = Vec::new();
                for root in worktree_roots {
                    if !configured_roots.contains(&root) {
                        configured_roots.push(root);
                    }
                }
                for repo in self.registry.list() {
                    let repo_image = crate::agent::sandbox::ensure_repo_image(
                        runtime,
                        &self.settings.dockerfile,
                        &repo.path,
                        true,
                    )
                    .await?;
                    image = repo_image.tag;
                    for root in &configured_roots {
                        crate::agent::sandbox::remove_sandbox_containers(
                            runtime,
                            &repo.path,
                            root.as_deref(),
                        )
                        .await;
                    }
                }
                Ok(CommandResult::SandboxImageRebuilt { image })
            }
            Command::ResolveForge { repo } => {
                let info = self.registry.get(repo)?.clone();
                let origin = repo::origin_url(&info.path, cancel).await?;
                let kind = crate::forge::resolve_forge(
                    self.settings.forge,
                    origin.as_deref(),
                    &self.settings.github.base_url,
                    &self.settings.gitlab.base_url,
                    !self.settings.github_token().is_empty(),
                    !self.settings.gitlab_token().is_empty(),
                );
                let (label, short_label) = crate::forge::forge_label(kind);
                Ok(CommandResult::ForgeResolved {
                    forge: ForgeInfo {
                        kind,
                        label: label.to_owned(),
                        short_label: short_label.to_owned(),
                    },
                })
            }
            Command::ListAiModels { provider_id } => {
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .ok_or_else(|| {
                        BackendError::InvalidInput("No AI provider configured".to_owned())
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let models = crate::ai::list_provider_models(&provider, &api_key, cancel).await?;
                Ok(CommandResult::AiModels { models })
            }
            Command::TestAi { provider_id } => {
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .ok_or_else(|| {
                        BackendError::InvalidInput("No AI provider configured".to_owned())
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let reply = crate::ai::test_provider(&provider, &api_key, cancel).await?;
                Ok(CommandResult::AiTested { reply })
            }
            Command::GenerateCommitMessage {
                repo,
                paths,
                provider_id,
            } => {
                let info = self.registry.get(repo)?.clone();
                if paths.is_empty() {
                    return Err(BackendError::InvalidInput(
                        "No files selected for the commit message".to_owned(),
                    ));
                }
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .ok_or_else(|| {
                        BackendError::InvalidInput("No AI provider configured".to_owned())
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let rule = self.settings.commit.clone();
                let diff = repo::selected_worktree_diffs(
                    &info.path,
                    &paths,
                    rule.max_diff_chars as usize,
                    cancel,
                )
                .await?;
                let history = if rule.include_history {
                    repo::recent_subjects(&info.path, 20, cancel).await?
                } else {
                    Vec::new()
                };
                let branch = repo::current_branch(&info.path, cancel).await?;
                let message = crate::ai::generate_commit_message(
                    &provider,
                    &api_key,
                    &rule,
                    &diff,
                    &history,
                    branch.as_deref(),
                    cancel,
                )
                .await?;
                Ok(CommandResult::CommitMessage { message })
            }
            Command::ListSessions { repo } => {
                let info = self.registry.get(repo)?.clone();
                let sessions = crate::agent::sessions::list(&self.paths.sessions_dir(), &info.path);
                Ok(CommandResult::Sessions { sessions })
            }
            Command::ReadSession { repo, id } => {
                let session = crate::agent::sessions::read(&self.paths.sessions_dir(), &id);
                let session = match (session, repo) {
                    (Some(session), Some(repo)) => {
                        let info = self.registry.get(repo)?;
                        (session.repo_path == info.path).then_some(session)
                    }
                    (session, _) => session,
                };
                Ok(CommandResult::SessionLoaded { session })
            }
            Command::SaveSession { repo, mut session } => {
                let info = self.registry.get(repo)?.clone();
                session.repo_path = info.path.clone();
                crate::agent::sessions::write(&self.paths.sessions_dir(), &session)?;
                Ok(CommandResult::SessionSaved { id: session.id })
            }
            Command::DeleteSession { repo, id } => {
                let sessions_dir = self.paths.sessions_dir();
                let deleted = match repo {
                    Some(repo) => {
                        let info = self.registry.get(repo)?;
                        match crate::agent::sessions::read(&sessions_dir, &id) {
                            Some(session) if session.repo_path == info.path => {
                                crate::agent::sessions::delete(&sessions_dir, &id)
                            }
                            _ => false,
                        }
                    }
                    None => crate::agent::sessions::delete(&sessions_dir, &id),
                };
                Ok(CommandResult::SessionDeleted { id, deleted })
            }
            Command::ForgeTest { forge } => {
                let kind = forge.unwrap_or(ForgeKind::GitLab);
                let account =
                    crate::forge_client::ForgeAccount::from_settings(&self.settings, kind, None);
                let username = crate::forge_client::test(&account, cancel).await?;
                Ok(CommandResult::ForgeTested { username })
            }
            _ => unreachable!("command routed to execute_settings"),
        }
    }
}

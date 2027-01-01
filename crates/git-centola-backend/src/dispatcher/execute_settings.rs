use std::sync::Arc;

use git_centola_types::{Event, LogLevel};
use tokio::sync::mpsc;

use super::*;

const REBUILD_SANDBOX_OPERATION: &str = "rebuild sandboxes";

enum RebuildEvent {
    Progress(String),
    Log(String),
}

struct RebuildProgress {
    sender: Option<mpsc::UnboundedSender<RebuildEvent>>,
    forwarder: Option<tokio::task::JoinHandle<()>>,
}

impl RebuildProgress {
    fn start(progress: Option<&CommandProgress>) -> Self {
        let Some(progress) = progress else {
            return Self {
                sender: None,
                forwarder: None,
            };
        };
        let (sender, mut receiver) = mpsc::unbounded_channel::<RebuildEvent>();
        let events = progress.channel();
        let request_id = progress.request_id();
        let forwarder = tokio::spawn(async move {
            while let Some(item) = receiver.recv().await {
                let event = match item {
                    RebuildEvent::Progress(message) => Event::Progress {
                        request_id: Some(request_id),
                        operation: REBUILD_SANDBOX_OPERATION.to_owned(),
                        message,
                    },
                    RebuildEvent::Log(message) => Event::Log {
                        level: LogLevel::Info,
                        message,
                    },
                };
                if events.send(event).await.is_err() {
                    break;
                }
            }
        });
        Self {
            sender: Some(sender),
            forwarder: Some(forwarder),
        }
    }

    fn stage(&self, message: impl Into<String>) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(RebuildEvent::Progress(message.into()));
        }
    }

    fn log_sink(&self) -> Option<crate::agent::sandbox::BuildLogSink> {
        let sender = self.sender.clone()?;
        Some(Arc::new(move |line: &str| {
            let _ = sender.send(RebuildEvent::Log(line.to_owned()));
        }))
    }

    async fn finish(mut self) {
        drop(self.sender.take());
        if let Some(forwarder) = self.forwarder.take() {
            let _ = forwarder.await;
        }
    }
}

impl Backend {
    pub(super) async fn execute_settings(
        &mut self,
        command: Command,
        cancel: &CancellationToken,
        progress: Option<&CommandProgress>,
    ) -> Result<CommandResult, BackendError> {
        match command {
            Command::GetSettings => {
                Ok(CommandResult::SettingsLoaded {
                    settings: self.settings.public_with_skills(
                        super::execute_skills::public_skills(&self.paths.skills_dir()),
                    ),
                })
            }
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
                    settings: self.settings.public_with_skills(
                        super::execute_skills::public_skills(&self.paths.skills_dir()),
                    ),
                })
            }
            Command::RebuildSandboxImage { clean } => {
                let reporter = RebuildProgress::start(progress);
                let outcome: Result<String, BackendError> = async {
                    reporter.stage("Resolving sandbox runtime…");
                    let runtime =
                        crate::agent::sandbox::resolve_runtime(self.settings.sandbox_backend).await;
                    let log_sink = reporter.log_sink();
                    reporter.stage(if clean {
                        "Rebuilding sandboxes (clean)…"
                    } else {
                        "Rebuilding sandboxes…"
                    });
                    let policy = if clean {
                        crate::agent::sandbox::ImageBuildPolicy::Clean
                    } else {
                        crate::agent::sandbox::ImageBuildPolicy::Refresh
                    };
                    let image = crate::agent::sandbox::ensure_image_with_log(
                        runtime,
                        &self.settings.dockerfile,
                        policy,
                        log_sink.as_ref(),
                    )
                    .await?;
                    // Each repository with `.agents/Dockerfile.agents` gets its
                    // own image built with the repository root as context.
                    for info in self.registry.list() {
                        if crate::agent::sandbox::repo_dockerfile_path(&info.path).is_file() {
                            reporter.stage(format!("Building sandbox image for {}…", info.name));
                            crate::agent::sandbox::ensure_image_for_repo_with_log(
                                runtime,
                                &info.path,
                                &self.settings.dockerfile,
                                policy,
                                log_sink.as_ref(),
                            )
                            .await?;
                        }
                    }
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
                    reporter.stage("Removing sandbox containers…");
                    let repo_paths: Vec<std::path::PathBuf> = self
                        .registry
                        .list()
                        .into_iter()
                        .map(|repo| repo.path)
                        .collect();
                    crate::agent::sandbox::remove_sandbox_containers(
                        runtime,
                        &repo_paths,
                        &configured_roots,
                    )
                    .await;
                    if clean {
                        crate::agent::sandbox::clear_sandbox_build_caches(
                            &repo_paths,
                            &configured_roots,
                        );
                    }
                    Ok(image.tag)
                }
                .await;
                reporter.finish().await;
                let image = outcome?;
                Ok(CommandResult::SandboxImageRebuilt { image })
            }
            Command::ListSandboxContainers => {
                let runtime =
                    crate::agent::sandbox::resolve_runtime(self.settings.sandbox_backend).await;
                let containers = crate::agent::sandbox::list_sandbox_containers(runtime).await?;
                Ok(CommandResult::SandboxContainers { containers })
            }
            Command::StopSandboxContainers { remove } => {
                let runtime =
                    crate::agent::sandbox::resolve_runtime(self.settings.sandbox_backend).await;
                let outcome = crate::agent::sandbox::stop_sandbox_containers(runtime, remove).await;
                if remove {
                    let repo_paths: Vec<std::path::PathBuf> = self
                        .registry
                        .list()
                        .into_iter()
                        .map(|repo| repo.path)
                        .collect();
                    crate::agent::sandbox::remove_worktrees_for_containers(
                        &self.paths.sessions_dir(),
                        &repo_paths,
                        &outcome.removed,
                    )
                    .await;
                }
                Ok(CommandResult::SandboxContainersStopped {
                    stopped: outcome.stopped,
                    removed: outcome.removed,
                })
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

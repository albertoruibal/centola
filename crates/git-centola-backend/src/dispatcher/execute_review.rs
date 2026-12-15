use super::*;

use git_centola_types::SandboxBackend;

use crate::agent::reviewer::ReviewSandboxConfig;
use crate::agent::sandbox::{SandboxRuntime, resolve_runtime};

impl Backend {
    pub(super) async fn execute_review(
        &mut self,
        command: Command,
        cancel: &CancellationToken,
    ) -> Result<CommandResult, BackendError> {
        match command {
            Command::ListReviewRequests { repo } => {
                let info = self.registry.get(repo)?.clone();
                let (kind, origin) = self.forge_target(&info.path, None, cancel).await?;
                let account = crate::forge_client::ForgeAccount::from_settings(
                    &self.settings,
                    kind,
                    origin.as_deref(),
                );
                let requests = crate::forge_client::list_requests(&account, cancel).await?;
                Ok(CommandResult::ReviewRequests { requests })
            }
            Command::GetReviewChanges { repo, iid } => {
                let info = self.registry.get(repo)?.clone();
                let (kind, origin) = self.forge_target(&info.path, None, cancel).await?;
                let account = crate::forge_client::ForgeAccount::from_settings(
                    &self.settings,
                    kind,
                    origin.as_deref(),
                );
                let changes = crate::forge_client::get_changes(&account, iid, cancel).await?;
                Ok(CommandResult::ReviewChanges { changes })
            }
            Command::CompareChanges { repo, base, head } => {
                let info = self.registry.get(repo)?.clone();
                let (forge, _) = self.forge_target(&info.path, None, cancel).await?;
                let changes = crate::agent::reviewer::target::review_changes_for_compare(
                    &info.path, &base, &head, false, forge, cancel,
                )
                .await?;
                Ok(CommandResult::ReviewChanges { changes })
            }
            Command::EnsureReviewRefs { repo, changes } => {
                let info = self.registry.get(repo)?.clone();
                let fetched =
                    crate::forge_client::ensure_refs(&info.path, &changes, cancel).await?;
                Ok(CommandResult::ReviewRefsEnsured { fetched })
            }
            Command::CheckoutReviewBranch {
                repo,
                iid,
                kind,
                branch,
            } => {
                if iid < 1 {
                    return Err(BackendError::InvalidInput(
                        "Missing request number".to_owned(),
                    ));
                }
                let info = self.registry.get(repo)?.clone();
                let (kind, _) = self.forge_target(&info.path, kind, cancel).await?;
                let hidden = crate::forge::hidden_head_ref(kind, iid);
                let message =
                    crate::forge_client::checkout_branch(&info.path, &branch, &hidden, cancel)
                        .await?;
                Ok(CommandResult::ReviewBranchCheckedOut { branch, message })
            }
            Command::ApproveReview { repo, iid, forge } => {
                if iid < 1 {
                    return Err(BackendError::InvalidInput(
                        "Missing request number".to_owned(),
                    ));
                }
                let info = self.registry.get(repo)?.clone();
                let (kind, origin) = self.forge_target(&info.path, forge, cancel).await?;
                let account = crate::forge_client::ForgeAccount::from_settings(
                    &self.settings,
                    kind,
                    origin.as_deref(),
                );
                crate::forge_client::approve(&account, iid, cancel).await?;
                Ok(CommandResult::ReviewApproved)
            }
            Command::StartReview {
                repo,
                changes,
                provider_id,
                rule,
            } => {
                let info = self.registry.get(repo)?.clone();
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "No AI provider configured — add one in Settings".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let rule = resolve_review_rule(rule, &self.settings.review);
                if changes.commit.is_none() && changes.compare.is_none() {
                    // Match the request-review route: make the head commit available
                    // before starting, then fail with an actionable error if it is not.
                    let _ = crate::forge_client::ensure_refs(&info.path, &changes, cancel).await;
                }
                let sandbox =
                    review_sandbox_config(&self.settings.agent, self.review_sandbox_enabled).await;
                let job = self
                    .reviews
                    .start(
                        info.path,
                        *changes,
                        &provider,
                        &api_key,
                        Some(rule),
                        sandbox,
                        cancel,
                    )
                    .await?;
                Ok(CommandResult::ReviewStarted { job })
            }
            Command::StartCommitReview {
                repo,
                hash,
                provider_id,
                rule,
            } => {
                let info = self.registry.get(repo)?.clone();
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "No AI provider configured — add one in Settings".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let (forge, _) = self.forge_target(&info.path, None, cancel).await?;
                let changes = crate::agent::reviewer::target::review_changes_for_commit(
                    &info.path, &hash, forge, cancel,
                )
                .await?;
                let rule = resolve_review_rule(rule, &self.settings.review);
                let sandbox =
                    review_sandbox_config(&self.settings.agent, self.review_sandbox_enabled).await;
                let job = self
                    .reviews
                    .start(
                        info.path,
                        changes.clone(),
                        &provider,
                        &api_key,
                        Some(rule),
                        sandbox,
                        cancel,
                    )
                    .await?;
                Ok(CommandResult::ReviewStartedWithChanges { job, changes })
            }
            Command::StartCompareReview {
                repo,
                base,
                head,
                provider_id,
                rule,
            } => {
                let info = self.registry.get(repo)?.clone();
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "No AI provider configured — add one in Settings".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let (forge, _) = self.forge_target(&info.path, None, cancel).await?;
                let changes = crate::agent::reviewer::target::review_changes_for_compare(
                    &info.path, &base, &head, false, forge, cancel,
                )
                .await?;
                let rule = resolve_review_rule(rule, &self.settings.review);
                let sandbox =
                    review_sandbox_config(&self.settings.agent, self.review_sandbox_enabled).await;
                let job = self
                    .reviews
                    .start(
                        info.path,
                        changes.clone(),
                        &provider,
                        &api_key,
                        Some(rule),
                        sandbox,
                        cancel,
                    )
                    .await?;
                Ok(CommandResult::ReviewStartedWithChanges { job, changes })
            }
            Command::StartAgentJob {
                repo,
                mode,
                task,
                base_ref,
                provider_id,
                network_allowed,
                mount_git,
                test_command,
            } => {
                let info = self.registry.get(repo)?.clone();
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "No AI provider configured — add one in Settings".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let runtime = resolve_runtime(self.settings.agent.sandbox_backend).await;
                self.next_agent_id = self.next_agent_id.wrapping_add(1);
                let config = AgentRunConfig {
                    job_id: format!(
                        "agent-{}-{}",
                        crate::agent::sessions::now_ms(),
                        self.next_agent_id
                    ),
                    repo: info.path.clone(),
                    base_ref: base_ref.unwrap_or_else(|| "HEAD".to_owned()),
                    mode,
                    task,
                    worktree_root: self.settings.agent.worktree_root.clone(),
                    dockerfile: self.settings.agent.dockerfile.clone(),
                    network_allowed: network_allowed.unwrap_or(self.settings.agent.docker_network),
                    mount_git: mount_git.unwrap_or(self.settings.agent.mount_git_in_container),
                    use_docker: true,
                    runtime,
                    exec_timeout_ms: self.settings.agent.exec_timeout_ms,
                    tool_result_chars: provider.tool_result_chars as usize,
                    test_command,
                    question_timeout_ms: self.settings.agent.question_timeout_ms,
                    provider_id: Some(provider.id.clone()),
                    limits: AgentLimits::default(),
                };
                let job = match self
                    .agents
                    .start(config.clone(), provider.clone(), api_key.clone())
                    .await
                {
                    Ok(job) => job,
                    Err(error) => {
                        let auto = self.settings.agent.sandbox_backend == SandboxBackend::Auto;
                        if auto && cfg!(windows) && config.runtime == SandboxRuntime::Docker {
                            let mut wsl = config.clone();
                            wsl.runtime = SandboxRuntime::Wsl;
                            if let Ok(job) = self
                                .agents
                                .start(wsl, provider.clone(), api_key.clone())
                                .await
                            {
                                return Ok(CommandResult::AgentStarted { job });
                            }
                        }
                        if !auto || config.runtime != SandboxRuntime::Docker {
                            return Err(error);
                        }
                        let mut fallback = config;
                        fallback.use_docker = false;
                        self.agents
                            .start(fallback, provider, api_key)
                            .await
                            .map_err(|_| error)?
                    }
                };
                Ok(CommandResult::AgentStarted { job })
            }
            Command::ReviewStatus { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.reviews.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown review job".to_owned()));
                }
                let job = self
                    .reviews
                    .status(&job_id)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown review job".to_owned()))?;
                Ok(CommandResult::ReviewStatus { job })
            }
            Command::ReviewLog {
                repo,
                job_id,
                index,
            } => {
                let info = self.registry.get(repo)?.clone();
                if self.reviews.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown review job".to_owned()));
                }
                let prompt = self
                    .reviews
                    .log(&job_id, index as usize)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown review step".to_owned()))?;
                Ok(CommandResult::ReviewLog { prompt })
            }
            Command::ExportReviewLog { repo, job_id, path } => {
                let info = self.registry.get(repo)?.clone();
                if self.reviews.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown review job".to_owned()));
                }
                let job = self
                    .reviews
                    .export(&job_id)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown review job".to_owned()))?;
                let json = serde_json::to_string_pretty(&job)?;
                std::fs::write(&path, json.as_bytes())?;
                Ok(CommandResult::ReviewLogExported {
                    path,
                    bytes: json.len() as u64,
                })
            }
            Command::PauseReview { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.reviews.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown review job".to_owned()));
                }
                Ok(CommandResult::ReviewPaused {
                    paused: self.reviews.pause(&job_id),
                })
            }
            Command::ResumeReview { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                let saved = self.reviews.provider_id(&job_id).flatten();
                let provider = self
                    .settings
                    .resolve_provider(saved.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "No AI provider configured — add one in Settings".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                self.reviews
                    .set_comment_prefix(&job_id, &self.settings.review.comment_prefix);
                let sandbox =
                    review_sandbox_config(&self.settings.agent, self.review_sandbox_enabled).await;
                let job = self
                    .reviews
                    .resume(&info.path, &job_id, &provider, &api_key, sandbox)
                    .await?;
                Ok(CommandResult::ReviewResumed { job })
            }
            Command::ResumeReviewAtStep {
                repo,
                job_id,
                index,
            } => {
                let info = self.registry.get(repo)?.clone();
                let saved = self.reviews.provider_id(&job_id).flatten();
                let provider = self
                    .settings
                    .resolve_provider(saved.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "No AI provider configured — add one in Settings".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                self.reviews
                    .set_comment_prefix(&job_id, &self.settings.review.comment_prefix);
                let sandbox =
                    review_sandbox_config(&self.settings.agent, self.review_sandbox_enabled).await;
                let job = self
                    .reviews
                    .resume_at_step(
                        &info.path,
                        &job_id,
                        index as usize,
                        &provider,
                        &api_key,
                        sandbox,
                    )
                    .await?;
                Ok(CommandResult::ReviewResumed { job })
            }
            Command::CancelReview { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.reviews.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown review job".to_owned()));
                }
                Ok(CommandResult::ReviewCancelled {
                    cancelled: self.reviews.cancel(&job_id),
                })
            }
            Command::AgentStatus { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                let job = self
                    .agents
                    .status(&job_id)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown agent job".to_owned()))?;
                Ok(CommandResult::AgentStatus { job })
            }
            Command::AgentLog {
                repo,
                job_id,
                index,
            } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                let prompt = self
                    .agents
                    .log(&job_id, index as usize)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown agent log".to_owned()))?;
                Ok(CommandResult::AgentLog { prompt })
            }
            Command::AgentDiff { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                let patch = self.agents.diff(&job_id).await?;
                Ok(CommandResult::AgentDiff { patch })
            }
            Command::AgentHistory { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                Ok(CommandResult::AgentHistory {
                    job_id: job_id.clone(),
                    turns: self.agents.history(&job_id),
                })
            }
            Command::SendAgentPrompt {
                repo,
                job_id,
                prompt,
                mode,
            } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                let saved = self.agents.provider_id(&job_id);
                let provider = self
                    .settings
                    .resolve_provider(saved.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "The agent's provider was deleted — start a new run".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let job = self
                    .agents
                    .send_prompt(&job_id, prompt, mode, provider, api_key)
                    .await?;
                Ok(CommandResult::AgentPromptQueued { job })
            }
            Command::PauseAgent { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                Ok(CommandResult::AgentPaused {
                    paused: self.agents.pause(&job_id),
                })
            }
            Command::ResumeAgent { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                let saved = self.agents.provider_id(&job_id);
                let provider = self
                    .settings
                    .resolve_provider(saved.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "The agent's provider was deleted — start a new run".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let job = self.agents.resume(&job_id, provider, api_key).await?;
                Ok(CommandResult::AgentResumed { job })
            }
            Command::AnswerAgentQuestion {
                repo,
                job_id,
                question_id,
                answer,
            } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                match self.agents.pending_question(&job_id) {
                    Some(question) if question.id == question_id => {}
                    Some(_) => {
                        return Err(BackendError::Conflict(
                            "That agent question is stale".to_owned(),
                        ));
                    }
                    None => {
                        return Err(BackendError::Conflict(
                            "The agent is not waiting for an answer".to_owned(),
                        ));
                    }
                }
                Ok(CommandResult::AgentAnswered {
                    answered: self.agents.answer(&job_id, answer),
                })
            }
            Command::CancelAgent { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                Ok(CommandResult::AgentCancelled {
                    cancelled: self.agents.cancel(&job_id),
                })
            }
            Command::DiscardAgent { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                self.agents.discard(&job_id).await?;
                Ok(CommandResult::AgentDiscarded { discarded: true })
            }
            Command::MergeAgentResult { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                let branch = self
                    .agents
                    .branch(&job_id)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown agent job".to_owned()))?;
                crate::exec::run_git_checked(
                    &info.path,
                    &["merge".to_owned(), "--ff-only".to_owned(), branch],
                    cancel,
                )
                .await?;
                self.agents.discard(&job_id).await?;
                Ok(CommandResult::AgentMerged { merged: true })
            }
            Command::ListAgentSessions { repo } => {
                let info = self.registry.get(repo)?.clone();
                Ok(CommandResult::AgentSessions {
                    sessions: self.agents.list_for_repo(&info.path),
                })
            }
            Command::ListReviewSessions { repo } => {
                let info = self.registry.get(repo)?.clone();
                Ok(CommandResult::ReviewSessions {
                    sessions: self.reviews.list_sessions(&info.path),
                })
            }
            Command::ListSavedSessions { repo } => {
                let info = self.registry.get(repo)?.clone();
                let mut sessions = self.reviews.summaries_for_repo(&info.path);
                sessions.extend(self.agents.summaries_for_repo(&info.path));
                sessions.sort_by(|left, right| {
                    right
                        .updated_at
                        .cmp(&left.updated_at)
                        .then_with(|| left.id.cmp(&right.id))
                });
                Ok(CommandResult::SavedSessions { sessions })
            }
            Command::DeleteSavedSession { repo, id } => {
                let info = self.registry.get(repo)?.clone();
                let sessions_dir = self.paths.sessions_dir();
                let stored = crate::agent::sessions::read(&sessions_dir, &id)
                    .filter(|session| session.repo_path == info.path);
                let deleted = match stored.as_ref().and_then(|session| session.kind()) {
                    Some(git_centola_types::SessionKind::Reviewer) => {
                        self.reviews.delete(&info.path, &id).await
                    }
                    Some(git_centola_types::SessionKind::Coder) => {
                        if self.agents.repo_of(&id).as_deref() == Some(info.path.as_path()) {
                            matches!(self.agents.discard(&id).await, Ok(()))
                        } else {
                            crate::agent::sessions::delete(&sessions_dir, &id)
                        }
                    }
                    None => false,
                };
                Ok(CommandResult::SavedSessionDeleted { id, deleted })
            }
            Command::LoadReviewSession { repo, session_id } => {
                let info = self.registry.get(repo)?.clone();
                let view = self
                    .reviews
                    .load_session(&info.path, &session_id)
                    .ok_or_else(|| {
                        BackendError::InvalidInput("Unknown review session".to_owned())
                    })?;
                Ok(CommandResult::ReviewSessionLoaded { view })
            }
            Command::SaveReviewSessionComments {
                repo,
                session_id,
                comments,
            } => {
                let info = self.registry.get(repo)?.clone();
                Ok(CommandResult::ReviewSessionSaved {
                    saved: self
                        .reviews
                        .save_comments(&info.path, &session_id, &comments),
                })
            }
            Command::DeleteReviewSession { repo, session_id } => {
                let info = self.registry.get(repo)?.clone();
                Ok(CommandResult::ReviewSessionDeleted {
                    deleted: self.reviews.delete(&info.path, &session_id).await,
                })
            }
            Command::PostReviewComments {
                repo,
                iid,
                comments,
                diff_refs,
                forge,
            } => {
                if iid < 1 {
                    return Err(BackendError::InvalidInput(
                        "Missing request number".to_owned(),
                    ));
                }
                let info = self.registry.get(repo)?.clone();
                let (kind, origin) = self.forge_target(&info.path, forge, cancel).await?;
                let account = crate::forge_client::ForgeAccount::from_settings(
                    &self.settings,
                    kind,
                    origin.as_deref(),
                );
                let mut results = Vec::new();
                for comment in comments {
                    if comment.status != git_centola_types::ReviewCommentStatus::Approved {
                        continue;
                    }
                    match crate::forge_client::post_comment(
                        &account, iid, &comment, &diff_refs, cancel,
                    )
                    .await
                    {
                        Ok(discussion_id) => results.push(git_centola_types::ReviewPostResult {
                            id: comment.id,
                            ok: true,
                            discussion_id: Some(discussion_id),
                            error: None,
                        }),
                        Err(error) => results.push(git_centola_types::ReviewPostResult {
                            id: comment.id,
                            ok: false,
                            discussion_id: None,
                            error: Some(error.to_string()),
                        }),
                    }
                }
                Ok(CommandResult::ReviewPosted { results })
            }
            Command::ReviewFileContents {
                repo,
                base_sha,
                head_sha,
                path,
                old_path,
            } => {
                let info = self.registry.get(repo)?.clone();
                let contents = crate::agent::reviewer::target::file_contents_between(
                    &info.path,
                    &base_sha,
                    &head_sha,
                    &path,
                    old_path.as_deref(),
                    cancel,
                )
                .await?;
                Ok(CommandResult::ReviewFileContents { contents })
            }
            _ => unreachable!("command routed to execute_review"),
        }
    }
}

async fn review_sandbox_config(
    settings: &git_centola_types::AgentSettings,
    enabled: bool,
) -> ReviewSandboxConfig {
    let runtime = resolve_runtime(settings.sandbox_backend).await;
    let mut config = ReviewSandboxConfig::from_settings(settings, runtime);
    config.enabled = enabled;
    config
}

use super::*;

use git_centola_types::{AgentTaskMode, AuditRule, AuditScope, SandboxBackend};

use crate::StoredProvider;
use crate::agent::engine::RunSandboxConfig as ReviewSandboxConfig;
use crate::agent::engine::budget::tool_result_chars_for;
use crate::agent::plugins::FunctionPlugins;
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
                model,
                rule,
            } => {
                let info = self.registry.get(repo)?.clone();
                let (provider, api_key) =
                    self.resolve_ai_provider(provider_id.as_deref(), model.as_deref())?;
                let rule =
                    resolve_review_rule(rule, &self.settings.review, &self.settings.ignore_globs);
                if changes.commit.is_none() && changes.compare.is_none() {
                    // Match the request-review route: make the head commit available
                    // before starting, then fail with an actionable error if it is not.
                    let _ = crate::forge_client::ensure_refs(&info.path, &changes, cancel).await;
                }
                let sandbox = harness_sandbox_config(
                    &self.settings.reviewer,
                    &self.settings.dockerfile,
                    self.settings.sandbox_backend,
                    self.settings.docker_network,
                    self.settings.sandbox_memory_mb,
                    self.settings.sandbox_cpus,
                    self.settings.sandbox_tmpfs_mb,
                    self.settings.sandbox_gpu,
                    self.settings.sandbox_dind,
                    self.settings.exec_timeout_ms,
                    self.settings.worktree_root.as_deref(),
                    self.review_sandbox_enabled,
                )
                .await;
                let plugins = FunctionPlugins::resolve_lenient(
                    &self.settings,
                    self.settings.docker_network,
                    &self.paths.skills_dir(),
                );
                let job = self
                    .reviews
                    .start(
                        info.path,
                        *changes,
                        &provider,
                        &api_key,
                        Some(rule),
                        sandbox,
                        plugins,
                        cancel,
                    )
                    .await?;
                Ok(CommandResult::ReviewStarted { job })
            }
            Command::StartCommitReview {
                repo,
                hash,
                provider_id,
                model,
                rule,
            } => {
                let info = self.registry.get(repo)?.clone();
                let (provider, api_key) =
                    self.resolve_ai_provider(provider_id.as_deref(), model.as_deref())?;
                let (forge, _) = self.forge_target(&info.path, None, cancel).await?;
                let changes = crate::agent::reviewer::target::review_changes_for_commit(
                    &info.path, &hash, forge, cancel,
                )
                .await?;
                let rule =
                    resolve_review_rule(rule, &self.settings.review, &self.settings.ignore_globs);
                let sandbox = harness_sandbox_config(
                    &self.settings.reviewer,
                    &self.settings.dockerfile,
                    self.settings.sandbox_backend,
                    self.settings.docker_network,
                    self.settings.sandbox_memory_mb,
                    self.settings.sandbox_cpus,
                    self.settings.sandbox_tmpfs_mb,
                    self.settings.sandbox_gpu,
                    self.settings.sandbox_dind,
                    self.settings.exec_timeout_ms,
                    self.settings.worktree_root.as_deref(),
                    self.review_sandbox_enabled,
                )
                .await;
                let plugins = FunctionPlugins::resolve_lenient(
                    &self.settings,
                    self.settings.docker_network,
                    &self.paths.skills_dir(),
                );
                let job = self
                    .reviews
                    .start(
                        info.path,
                        changes.clone(),
                        &provider,
                        &api_key,
                        Some(rule),
                        sandbox,
                        plugins,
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
                model,
                rule,
            } => {
                let info = self.registry.get(repo)?.clone();
                let (provider, api_key) =
                    self.resolve_ai_provider(provider_id.as_deref(), model.as_deref())?;
                let (forge, _) = self.forge_target(&info.path, None, cancel).await?;
                let changes = crate::agent::reviewer::target::review_changes_for_compare(
                    &info.path, &base, &head, false, forge, cancel,
                )
                .await?;
                let rule =
                    resolve_review_rule(rule, &self.settings.review, &self.settings.ignore_globs);
                let sandbox = harness_sandbox_config(
                    &self.settings.reviewer,
                    &self.settings.dockerfile,
                    self.settings.sandbox_backend,
                    self.settings.docker_network,
                    self.settings.sandbox_memory_mb,
                    self.settings.sandbox_cpus,
                    self.settings.sandbox_tmpfs_mb,
                    self.settings.sandbox_gpu,
                    self.settings.sandbox_dind,
                    self.settings.exec_timeout_ms,
                    self.settings.worktree_root.as_deref(),
                    self.review_sandbox_enabled,
                )
                .await;
                let plugins = FunctionPlugins::resolve_lenient(
                    &self.settings,
                    self.settings.docker_network,
                    &self.paths.skills_dir(),
                );
                let job = self
                    .reviews
                    .start(
                        info.path,
                        changes.clone(),
                        &provider,
                        &api_key,
                        Some(rule),
                        sandbox,
                        plugins,
                        cancel,
                    )
                    .await?;
                Ok(CommandResult::ReviewStartedWithChanges { job, changes })
            }
            Command::StartAgentJob {
                repo,
                mode,
                task,
                images,
                base_ref,
                provider_id,
                model,
                network_allowed,
                test_command,
                merge_on_finish,
                fix_conflicts,
                main_worktree,
            } => {
                let info = self.registry.get(repo)?.clone();
                let (task, merge_command) = git_centola_types::strip_merge_command(&task);
                let merge_on_finish = merge_on_finish || merge_command;
                // Validate the conflict-fix request first so a missing
                // provider is not reported when there is nothing to fix.
                let conflict_fix = if fix_conflicts {
                    let operation = crate::repo::operation_state(&info.path, cancel)
                        .await?
                        .ok_or_else(|| {
                            BackendError::InvalidInput(
                                "no merge, rebase, cherry-pick, or revert is in progress"
                                    .to_owned(),
                            )
                        })?;
                    let paths = crate::repo::conflicts(&info.path, cancel)
                        .await?
                        .into_iter()
                        .map(|entry| entry.path)
                        .collect::<Vec<_>>();
                    Some((operation, paths))
                } else {
                    None
                };
                let (provider, api_key) =
                    self.resolve_ai_provider(provider_id.as_deref(), model.as_deref())?;
                let runtime = resolve_runtime(self.settings.sandbox_backend).await;
                let network_allowed = network_allowed.unwrap_or(self.settings.docker_network);
                let plugins = FunctionPlugins::resolve_lenient(
                    &self.settings,
                    network_allowed,
                    &self.paths.skills_dir(),
                );
                let conflict_fix_active = conflict_fix.is_some();
                let (mode, task, live, main_worktree) = match conflict_fix {
                    Some((operation, paths)) => (
                        AgentTaskMode::Build,
                        crate::agent::coder::conflict_fix_task(operation, &paths),
                        true,
                        true,
                    ),
                    None => (mode, task, main_worktree, main_worktree),
                };
                self.next_agent_id = self.next_agent_id.wrapping_add(1);
                let config = AgentRunConfig {
                    job_id: format!(
                        "agent-{}-{}",
                        crate::agent::sessions::now_ms(),
                        self.next_agent_id
                    ),
                    repo: info.path.clone(),
                    base_ref: base_ref.unwrap_or_else(|| "HEAD".to_owned()),
                    base_ref_spec: None,
                    mode,
                    task,
                    images,
                    worktree_root: self
                        .settings
                        .worktree_root
                        .clone()
                        .or_else(|| self.settings.agent.worktree_root.clone()),
                    dockerfile: self.settings.dockerfile.clone(),
                    network_allowed,
                    use_docker: true,
                    live,
                    main_worktree,
                    conflict_fix: conflict_fix_active,
                    runtime,
                    memory_mb: self.settings.sandbox_memory_mb,
                    cpus: self.settings.sandbox_cpus,
                    tmpfs_mb: self.settings.sandbox_tmpfs_mb,
                    gpu: self.settings.sandbox_gpu,
                    docker_in_docker: self.settings.sandbox_dind,
                    vnc_enabled: self.settings.agent.vnc_enabled,
                    exec_timeout_ms: self.settings.exec_timeout_ms,
                    tool_result_chars: tool_result_chars_for(&provider),
                    test_command,
                    question_timeout_ms: self.settings.agent.question_timeout_ms,
                    context_budget_percent: self.settings.agent.context_budget_percent,
                    include_instructions: self.settings.agent.include_instructions,
                    provider_id: Some(provider.id.clone()),
                    model: (!provider.model.trim().is_empty()).then(|| provider.model.clone()),
                    // A live session has no scratch branch to rebase or merge.
                    merge_on_finish: merge_on_finish && !live,
                    limits: AgentLimits::default(),
                };
                let job = match self
                    .agents
                    .start(
                        config.clone(),
                        provider.clone(),
                        api_key.clone(),
                        plugins.clone(),
                    )
                    .await
                {
                    Ok(job) => job,
                    Err(error) => {
                        if matches!(&error, BackendError::SecretsInGitConfig(_)) {
                            return Err(error);
                        }
                        let auto = self.settings.sandbox_backend == SandboxBackend::Auto;
                        if auto && cfg!(windows) && config.runtime == SandboxRuntime::Docker {
                            let mut wsl = config.clone();
                            wsl.runtime = SandboxRuntime::Wsl;
                            if let Ok(job) = self
                                .agents
                                .start(wsl, provider.clone(), api_key.clone(), plugins.clone())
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
                            .start(fallback, provider, api_key, plugins)
                            .await
                            .map_err(|_| error)?
                    }
                };
                Ok(CommandResult::AgentStarted { job })
            }
            Command::ReviewStatus { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_review_job(&info.path, &job_id)?;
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
                self.ensure_review_job(&info.path, &job_id)?;
                let prompt = self
                    .reviews
                    .log(&job_id, index as usize)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown review step".to_owned()))?;
                Ok(CommandResult::ReviewLog { prompt })
            }
            Command::ReviewTrace {
                repo,
                job_id,
                index,
            } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_review_job(&info.path, &job_id)?;
                let trace = self.reviews.trace(&job_id, index as usize).ok_or_else(|| {
                    BackendError::InvalidInput("Unknown review tool call".to_owned())
                })?;
                Ok(CommandResult::ReviewTrace { job_id, trace })
            }
            Command::ExportReviewLog { repo, job_id, path } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_review_job(&info.path, &job_id)?;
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
                self.ensure_review_job(&info.path, &job_id)?;
                Ok(CommandResult::ReviewPaused {
                    paused: self.reviews.pause(&job_id),
                })
            }
            Command::ResumeReview { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_review_job(&info.path, &job_id)?;
                let saved = self.reviews.provider_id(&job_id).flatten();
                let saved_model = self.reviews.model(&job_id).flatten();
                let (provider, api_key) =
                    self.resolve_ai_provider(saved.as_deref(), saved_model.as_deref())?;
                self.reviews
                    .set_comment_prefix(&job_id, &self.settings.review.comment_prefix);
                let sandbox = harness_sandbox_config(
                    &self.settings.reviewer,
                    &self.settings.dockerfile,
                    self.settings.sandbox_backend,
                    self.settings.docker_network,
                    self.settings.sandbox_memory_mb,
                    self.settings.sandbox_cpus,
                    self.settings.sandbox_tmpfs_mb,
                    self.settings.sandbox_gpu,
                    self.settings.sandbox_dind,
                    self.settings.exec_timeout_ms,
                    self.settings.worktree_root.as_deref(),
                    self.review_sandbox_enabled,
                )
                .await;
                let plugins = FunctionPlugins::resolve_lenient(
                    &self.settings,
                    self.settings.docker_network,
                    &self.paths.skills_dir(),
                );
                let job = self
                    .reviews
                    .resume(&info.path, &job_id, &provider, &api_key, sandbox, plugins)
                    .await?;
                Ok(CommandResult::ReviewResumed { job })
            }
            Command::ResumeReviewAtStep {
                repo,
                job_id,
                index,
            } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_review_job(&info.path, &job_id)?;
                let saved = self.reviews.provider_id(&job_id).flatten();
                let saved_model = self.reviews.model(&job_id).flatten();
                let (provider, api_key) =
                    self.resolve_ai_provider(saved.as_deref(), saved_model.as_deref())?;
                self.reviews
                    .set_comment_prefix(&job_id, &self.settings.review.comment_prefix);
                let sandbox = harness_sandbox_config(
                    &self.settings.reviewer,
                    &self.settings.dockerfile,
                    self.settings.sandbox_backend,
                    self.settings.docker_network,
                    self.settings.sandbox_memory_mb,
                    self.settings.sandbox_cpus,
                    self.settings.sandbox_tmpfs_mb,
                    self.settings.sandbox_gpu,
                    self.settings.sandbox_dind,
                    self.settings.exec_timeout_ms,
                    self.settings.worktree_root.as_deref(),
                    self.review_sandbox_enabled,
                )
                .await;
                let plugins = FunctionPlugins::resolve_lenient(
                    &self.settings,
                    self.settings.docker_network,
                    &self.paths.skills_dir(),
                );
                let job = self
                    .reviews
                    .resume_at_step(
                        &info.path,
                        &job_id,
                        index as usize,
                        &provider,
                        &api_key,
                        sandbox,
                        plugins,
                    )
                    .await?;
                Ok(CommandResult::ReviewResumed { job })
            }
            Command::CancelReview { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_review_job(&info.path, &job_id)?;
                Ok(CommandResult::ReviewCancelled {
                    cancelled: self.reviews.cancel(&job_id),
                })
            }
            Command::AgentStatus { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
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
                self.ensure_agent_job(&info.path, &job_id)?;
                let prompt = self
                    .agents
                    .log(&job_id, index as usize)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown agent log".to_owned()))?;
                Ok(CommandResult::AgentLog { prompt })
            }
            Command::AgentTrace {
                repo,
                job_id,
                index,
            } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                let trace = self.agents.trace(&job_id, index as usize).ok_or_else(|| {
                    BackendError::InvalidInput("Unknown agent tool call".to_owned())
                })?;
                Ok(CommandResult::AgentTrace { job_id, trace })
            }
            Command::ExportAgentLog { repo, job_id, path } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                let log = self
                    .agents
                    .export(&job_id)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown agent job".to_owned()))?;
                let json = serde_json::to_string_pretty(&log)?;
                std::fs::write(&path, json.as_bytes())?;
                Ok(CommandResult::AgentLogExported {
                    path,
                    bytes: json.len() as u64,
                })
            }
            Command::AgentDiff { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                let patch = self.agents.diff(&job_id).await?;
                Ok(CommandResult::AgentDiff { patch })
            }
            Command::AgentHistory { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                Ok(CommandResult::AgentHistory {
                    job_id: job_id.clone(),
                    turns: self.agents.history(&job_id),
                })
            }
            Command::SendAgentPrompt {
                repo,
                job_id,
                prompt,
                images,
                mode,
                merge_on_finish,
            } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                let saved = self.agents.provider_id(&job_id);
                let saved_model = self.agents.model(&job_id);
                let (provider, api_key) =
                    self.resolve_agent_provider(saved.as_deref(), saved_model.as_deref())?;
                let network = self
                    .agents
                    .network_allowed(&job_id)
                    .unwrap_or(self.settings.docker_network);
                let plugins = FunctionPlugins::resolve_lenient(
                    &self.settings,
                    network,
                    &self.paths.skills_dir(),
                );
                let job = self
                    .agents
                    .send_prompt(
                        &job_id,
                        prompt,
                        images,
                        mode,
                        merge_on_finish,
                        provider,
                        api_key,
                        plugins,
                    )
                    .await?;
                Ok(CommandResult::AgentPromptQueued { job })
            }
            Command::SetAgentMode { repo, job_id, mode } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                let job = self.agents.set_mode(&job_id, mode)?;
                Ok(CommandResult::AgentStatus { job })
            }
            Command::SetAgentMergeOnFinish {
                repo,
                job_id,
                merge_on_finish,
            } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                let job = self.agents.set_merge_on_finish(&job_id, merge_on_finish)?;
                Ok(CommandResult::AgentStatus { job })
            }
            Command::PauseAgent { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                Ok(CommandResult::AgentPaused {
                    paused: self.agents.pause(&job_id),
                })
            }
            Command::ResumeAgent { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                let saved = self.agents.provider_id(&job_id);
                let saved_model = self.agents.model(&job_id);
                let (provider, api_key) =
                    self.resolve_agent_provider(saved.as_deref(), saved_model.as_deref())?;
                let network = self
                    .agents
                    .network_allowed(&job_id)
                    .unwrap_or(self.settings.docker_network);
                let plugins = FunctionPlugins::resolve_lenient(
                    &self.settings,
                    network,
                    &self.paths.skills_dir(),
                );
                let job = self
                    .agents
                    .resume(&job_id, provider, api_key, plugins)
                    .await?;
                Ok(CommandResult::AgentResumed { job })
            }
            Command::AnswerAgentQuestion {
                repo,
                job_id,
                question_id,
                answer,
            } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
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
                self.ensure_agent_job(&info.path, &job_id)?;
                Ok(CommandResult::AgentCancelled {
                    cancelled: self.agents.cancel(&job_id),
                })
            }
            Command::DiscardAgent { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                self.agents.discard(&job_id).await?;
                Ok(CommandResult::AgentDiscarded { discarded: true })
            }
            Command::MergeAgentResult { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                if self.agents.rebase_in_progress(&job_id).await? {
                    return Err(BackendError::Conflict(
                        "finish or abort the agent rebase before merging".to_owned(),
                    ));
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
            Command::RebaseAndMergeAgent { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                let saved = self.agents.provider_id(&job_id);
                let saved_model = self.agents.model(&job_id);
                let (provider, api_key) =
                    self.resolve_agent_provider(saved.as_deref(), saved_model.as_deref())?;
                let network = self
                    .agents
                    .network_allowed(&job_id)
                    .unwrap_or(self.settings.docker_network);
                let plugins = FunctionPlugins::resolve_lenient(
                    &self.settings,
                    network,
                    &self.paths.skills_dir(),
                );
                match self
                    .agents
                    .rebase_and_merge(&job_id, provider, api_key, plugins, cancel)
                    .await?
                {
                    crate::agent::coder::RebaseMergeStart::Merged => {
                        Ok(CommandResult::AgentMerged { merged: true })
                    }
                    crate::agent::coder::RebaseMergeStart::FixingConflicts(job) => {
                        Ok(CommandResult::AgentRebaseFixStarted { job: *job })
                    }
                }
            }
            Command::RebaseAgentWorktree { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                let job = self.agents.rebase_onto_head(&job_id, cancel).await?;
                Ok(CommandResult::AgentRebased { job })
            }
            Command::ContinueAgentRebase { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_agent_job(&info.path, &job_id)?;
                let saved = self.agents.provider_id(&job_id);
                let saved_model = self.agents.model(&job_id);
                let (provider, api_key) =
                    self.resolve_agent_provider(saved.as_deref(), saved_model.as_deref())?;
                let network = self
                    .agents
                    .network_allowed(&job_id)
                    .unwrap_or(self.settings.docker_network);
                let plugins = FunctionPlugins::resolve_lenient(
                    &self.settings,
                    network,
                    &self.paths.skills_dir(),
                );
                if self
                    .agents
                    .begin_rebase_conflict_fix(&job_id, cancel)
                    .await?
                    .is_none()
                {
                    let job = self.agents.status(&job_id).ok_or_else(|| {
                        BackendError::InvalidInput("Unknown agent job".to_owned())
                    })?;
                    return Ok(CommandResult::AgentRebased { job });
                }
                match self
                    .agents
                    .send_prompt(
                        &job_id,
                        crate::agent::coder::REBASE_CONFLICT_PROMPT.to_owned(),
                        Vec::new(),
                        None,
                        None,
                        provider,
                        api_key,
                        plugins,
                    )
                    .await
                {
                    Ok(job) => Ok(CommandResult::AgentRebaseFixStarted { job }),
                    Err(error) => {
                        let _ = self.agents.abort_rebase(&job_id).await;
                        Err(error)
                    }
                }
            }
            Command::StartAudit {
                repo,
                scope,
                provider_id,
                model,
                rule,
            } => {
                let info = self.registry.get(repo)?.clone();
                let (provider, api_key) =
                    self.resolve_ai_provider(provider_id.as_deref(), model.as_deref())?;
                let target = self
                    .resolve_audit_target(&info.path, &scope, cancel)
                    .await?;
                let rule =
                    resolve_audit_rule(rule, &self.settings.audit, &self.settings.ignore_globs);
                let sandbox = harness_sandbox_config(
                    &self.settings.auditor,
                    &self.settings.dockerfile,
                    self.settings.sandbox_backend,
                    self.settings.docker_network,
                    self.settings.sandbox_memory_mb,
                    self.settings.sandbox_cpus,
                    self.settings.sandbox_tmpfs_mb,
                    self.settings.sandbox_gpu,
                    self.settings.sandbox_dind,
                    self.settings.exec_timeout_ms,
                    self.settings.worktree_root.as_deref(),
                    self.review_sandbox_enabled,
                )
                .await;
                let plugins = FunctionPlugins::resolve_lenient(
                    &self.settings,
                    self.settings.docker_network,
                    &self.paths.skills_dir(),
                );
                let job = self
                    .audits
                    .start(
                        info.path,
                        scope,
                        target,
                        &provider,
                        &api_key,
                        Some(rule),
                        sandbox,
                        plugins,
                        cancel,
                    )
                    .await?;
                Ok(CommandResult::AuditStarted { job })
            }
            Command::AuditStatus { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_audit_job(&info.path, &job_id)?;
                let job = self
                    .audits
                    .status(&job_id)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown audit job".to_owned()))?;
                Ok(CommandResult::AuditStatus { job })
            }
            Command::AuditLog {
                repo,
                job_id,
                index,
            } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_audit_job(&info.path, &job_id)?;
                let prompt = self
                    .audits
                    .log(&job_id, index as usize)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown audit log".to_owned()))?;
                Ok(CommandResult::AuditLog { prompt })
            }
            Command::AuditTrace {
                repo,
                job_id,
                index,
            } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_audit_job(&info.path, &job_id)?;
                let trace = self.audits.trace(&job_id, index as usize).ok_or_else(|| {
                    BackendError::InvalidInput("Unknown audit tool call".to_owned())
                })?;
                Ok(CommandResult::AuditTrace { job_id, trace })
            }
            Command::ExportAuditLog { repo, job_id, path } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_audit_job(&info.path, &job_id)?;
                let session = self
                    .audits
                    .export(&job_id)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown audit job".to_owned()))?;
                let json = serde_json::to_string_pretty(&session)?;
                std::fs::write(&path, json.as_bytes())?;
                Ok(CommandResult::AuditLogExported {
                    path,
                    bytes: json.len() as u64,
                })
            }
            Command::ExportAuditReport {
                repo,
                job_id,
                format,
                path,
            } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_audit_job(&info.path, &job_id)?;
                let report = self.audits.export_report(&job_id, format)?;
                std::fs::write(&path, report.as_bytes())?;
                Ok(CommandResult::AuditReportExported {
                    path,
                    bytes: report.len() as u64,
                })
            }
            Command::PauseAudit { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_audit_job(&info.path, &job_id)?;
                Ok(CommandResult::AuditPaused {
                    paused: self.audits.pause(&job_id),
                })
            }
            Command::ResumeAudit { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_audit_job(&info.path, &job_id)?;
                let saved = self.audits.provider_id(&job_id).flatten();
                let saved_model = self.audits.model(&job_id).flatten();
                let (provider, api_key) =
                    self.resolve_ai_provider(saved.as_deref(), saved_model.as_deref())?;
                let sandbox = harness_sandbox_config(
                    &self.settings.auditor,
                    &self.settings.dockerfile,
                    self.settings.sandbox_backend,
                    self.settings.docker_network,
                    self.settings.sandbox_memory_mb,
                    self.settings.sandbox_cpus,
                    self.settings.sandbox_tmpfs_mb,
                    self.settings.sandbox_gpu,
                    self.settings.sandbox_dind,
                    self.settings.exec_timeout_ms,
                    self.settings.worktree_root.as_deref(),
                    self.review_sandbox_enabled,
                )
                .await;
                let plugins = FunctionPlugins::resolve_lenient(
                    &self.settings,
                    self.settings.docker_network,
                    &self.paths.skills_dir(),
                );
                let job = self
                    .audits
                    .resume(&info.path, &job_id, &provider, &api_key, sandbox, plugins)
                    .await?;
                Ok(CommandResult::AuditResumed { job })
            }
            Command::ResumeAuditAtStep {
                repo,
                job_id,
                index,
            } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_audit_job(&info.path, &job_id)?;
                let saved = self.audits.provider_id(&job_id).flatten();
                let saved_model = self.audits.model(&job_id).flatten();
                let (provider, api_key) =
                    self.resolve_ai_provider(saved.as_deref(), saved_model.as_deref())?;
                let sandbox = harness_sandbox_config(
                    &self.settings.auditor,
                    &self.settings.dockerfile,
                    self.settings.sandbox_backend,
                    self.settings.docker_network,
                    self.settings.sandbox_memory_mb,
                    self.settings.sandbox_cpus,
                    self.settings.sandbox_tmpfs_mb,
                    self.settings.sandbox_gpu,
                    self.settings.sandbox_dind,
                    self.settings.exec_timeout_ms,
                    self.settings.worktree_root.as_deref(),
                    self.review_sandbox_enabled,
                )
                .await;
                let plugins = FunctionPlugins::resolve_lenient(
                    &self.settings,
                    self.settings.docker_network,
                    &self.paths.skills_dir(),
                );
                let job = self
                    .audits
                    .resume_at_step(
                        &info.path,
                        &job_id,
                        index as usize,
                        &provider,
                        &api_key,
                        sandbox,
                        plugins,
                    )
                    .await?;
                Ok(CommandResult::AuditResumed { job })
            }
            Command::CancelAudit { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                self.ensure_audit_job(&info.path, &job_id)?;
                Ok(CommandResult::AuditCancelled {
                    cancelled: self.audits.cancel(&job_id),
                })
            }
            Command::ListAuditSessions { repo } => {
                let info = self.registry.get(repo)?.clone();
                Ok(CommandResult::AuditSessions {
                    sessions: self.audits.list_sessions(&info.path),
                })
            }
            Command::LoadAuditSession { repo, session_id } => {
                let info = self.registry.get(repo)?.clone();
                let view = self
                    .audits
                    .load_session(&info.path, &session_id)
                    .ok_or_else(|| {
                        BackendError::InvalidInput("Unknown audit session".to_owned())
                    })?;
                Ok(CommandResult::AuditSessionLoaded { view })
            }
            Command::DeleteAuditSession { repo, session_id } => {
                let info = self.registry.get(repo)?.clone();
                Ok(CommandResult::AuditSessionDeleted {
                    deleted: self.audits.delete(&info.path, &session_id).await,
                })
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
                sessions.extend(self.audits.summaries_for_repo(&info.path));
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
                    Some(git_centola_types::SessionKind::Auditor) => {
                        self.audits.delete(&info.path, &id).await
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
    async fn resolve_audit_target(
        &self,
        path: &Path,
        scope: &AuditScope,
        cancel: &CancellationToken,
    ) -> Result<crate::agent::auditor::AuditTarget, BackendError> {
        use crate::agent::auditor::AuditTarget;
        match scope {
            AuditScope::Repository { rev } => {
                let rev = if rev.trim().is_empty() {
                    "HEAD"
                } else {
                    rev.trim()
                };
                let output = crate::exec::run_git_checked(
                    path,
                    &[
                        "rev-parse".to_owned(),
                        "--verify".to_owned(),
                        format!("{rev}^{{commit}}"),
                    ],
                    cancel,
                )
                .await?;
                let head_sha = output.stdout.trim().to_owned();
                if head_sha.is_empty() {
                    return Err(BackendError::InvalidInput(format!(
                        "Cannot resolve audit revision {rev}"
                    )));
                }
                Ok(AuditTarget {
                    head_sha,
                    changes: None,
                })
            }
            AuditScope::Commit { hash } => {
                let (forge, _) = self.forge_target(path, None, cancel).await?;
                let changes = crate::agent::reviewer::target::review_changes_for_commit(
                    path, hash, forge, cancel,
                )
                .await?;
                let head_sha = changes.diff_refs.head_sha.trim().to_owned();
                if head_sha.is_empty() {
                    return Err(BackendError::InvalidInput(
                        "The audited commit head is missing".to_owned(),
                    ));
                }
                Ok(AuditTarget {
                    head_sha,
                    changes: Some(changes),
                })
            }
            AuditScope::Compare { base, head } => {
                let (forge, _) = self.forge_target(path, None, cancel).await?;
                let changes = crate::agent::reviewer::target::review_changes_for_compare(
                    path, base, head, false, forge, cancel,
                )
                .await?;
                let head_sha = changes.diff_refs.head_sha.trim().to_owned();
                if head_sha.is_empty() {
                    return Err(BackendError::InvalidInput(
                        "The audited comparison head is missing".to_owned(),
                    ));
                }
                Ok(AuditTarget {
                    head_sha,
                    changes: Some(changes),
                })
            }
            AuditScope::Request { iid, forge: forced } => {
                if *iid < 1 {
                    return Err(BackendError::InvalidInput(
                        "Missing request number".to_owned(),
                    ));
                }
                let (kind, origin) = self.forge_target(path, *forced, cancel).await?;
                let account = crate::forge_client::ForgeAccount::from_settings(
                    &self.settings,
                    kind,
                    origin.as_deref(),
                );
                let changes = crate::forge_client::get_changes(&account, *iid, cancel).await?;
                let _ = crate::forge_client::ensure_refs(path, &changes, cancel).await;
                let head_sha = changes.diff_refs.head_sha.trim().to_owned();
                if head_sha.is_empty() {
                    return Err(BackendError::InvalidInput(
                        "The audited change request head is missing".to_owned(),
                    ));
                }
                Ok(AuditTarget {
                    head_sha,
                    changes: Some(changes),
                })
            }
        }
    }

    fn resolve_ai_provider(
        &self,
        provider_id: Option<&str>,
        model: Option<&str>,
    ) -> Result<(StoredProvider, String), BackendError> {
        let provider = self
            .settings
            .resolve_provider_model(provider_id, model)
            .ok_or_else(|| {
                BackendError::InvalidInput(
                    "No AI provider configured — add one in Settings".to_owned(),
                )
            })?;
        let api_key = self.settings.provider_api_key(&provider);
        Ok((provider, api_key))
    }

    fn resolve_agent_provider(
        &self,
        provider_id: Option<&str>,
        model: Option<&str>,
    ) -> Result<(StoredProvider, String), BackendError> {
        let provider = self
            .settings
            .resolve_provider_model(provider_id, model)
            .ok_or_else(|| {
                BackendError::InvalidInput(
                    "The agent's provider was deleted — start a new run".to_owned(),
                )
            })?;
        let api_key = self.settings.provider_api_key(&provider);
        Ok((provider, api_key))
    }

    fn ensure_review_job(&self, repo_path: &Path, job_id: &str) -> Result<(), BackendError> {
        if self.reviews.repo_of(job_id).as_deref() != Some(repo_path) {
            return Err(BackendError::InvalidInput("Unknown review job".to_owned()));
        }
        Ok(())
    }

    fn ensure_agent_job(&self, repo_path: &Path, job_id: &str) -> Result<(), BackendError> {
        if self.agents.repo_of(job_id).as_deref() != Some(repo_path) {
            return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
        }
        Ok(())
    }

    fn ensure_audit_job(&self, repo_path: &Path, job_id: &str) -> Result<(), BackendError> {
        if self.audits.repo_of(job_id).as_deref() != Some(repo_path) {
            return Err(BackendError::InvalidInput("Unknown audit job".to_owned()));
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
async fn harness_sandbox_config(
    settings: &git_centola_types::AgentSettings,
    dockerfile: &str,
    sandbox_backend: SandboxBackend,
    docker_network: bool,
    memory_mb: u64,
    cpus: u32,
    tmpfs_mb: u64,
    gpu: bool,
    docker_in_docker: bool,
    exec_timeout_ms: u64,
    worktree_root: Option<&std::path::Path>,
    enabled: bool,
) -> ReviewSandboxConfig {
    let runtime = resolve_runtime(sandbox_backend).await;
    let mut config = ReviewSandboxConfig::from_settings(
        settings,
        dockerfile,
        runtime,
        docker_network,
        memory_mb,
        cpus,
        tmpfs_mb,
        gpu,
        docker_in_docker,
    );
    config.exec_timeout_ms = exec_timeout_ms;
    if let Some(root) = worktree_root {
        config.worktree_root = Some(root.to_path_buf());
    }
    config.enabled = enabled;
    config
}

fn resolve_audit_rule(
    explicit: Option<AuditRule>,
    settings: &AuditRule,
    ignore_globs: &[String],
) -> AuditRule {
    let mut rule = explicit.unwrap_or_else(|| settings.clone());
    rule.ignore_globs = ignore_globs.to_vec();
    rule
}

use super::*;

use git_centola_types::{SessionKind, SessionState, SessionSummary};

use crate::agent::sandbox::{Sandbox, build_image};

/// In-memory job registry beside `ReviewManager`. Persistence/resume after a
/// backend restart is wired through `sessions.rs` in the next step.
#[derive(Debug, Default)]
pub struct AgentManager {
    sessions_dir: PathBuf,
    handles: Mutex<HashMap<String, Arc<AgentHandle>>>,
}

impl AgentManager {
    pub fn new(sessions_dir: PathBuf) -> Self {
        Self {
            sessions_dir,
            handles: Mutex::new(HashMap::new()),
        }
    }

    /// Reload persisted agent sessions after a backend restart. Sessions left
    /// `running`/`awaiting_input` become resumable `Paused` jobs with their
    /// checkpoints intact.
    pub fn restore(&self) -> Result<(), BackendError> {
        sessions::mark_interrupted(&self.sessions_dir);
        let Ok(entries) = std::fs::read_dir(&self.sessions_dir) else {
            return Ok(());
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(id) = name.strip_suffix(".json") else {
                continue;
            };
            let Some(session) = sessions::read(&self.sessions_dir, id) else {
                continue;
            };
            if session.kind() != Some(git_centola_types::SessionKind::Coder) {
                continue;
            }
            let Some(config) = session
                .content
                .get("config")
                .and_then(|value| serde_json::from_value::<AgentRunConfig>(value.clone()).ok())
            else {
                continue;
            };
            let Some(mut job) = session
                .content
                .get("job")
                .and_then(|value| serde_json::from_value::<AgentJob>(value.clone()).ok())
            else {
                continue;
            };
            if job.title.trim().is_empty() {
                job.title = task_title(&config.task).unwrap_or_default();
            }
            let checkpoint = session
                .content
                .get("checkpoint")
                .and_then(|value| serde_json::from_value::<AgentCheckpoint>(value.clone()).ok());
            let legacy_prompts = session
                .content
                .get("prompts")
                .and_then(|value| {
                    serde_json::from_value::<Vec<AgentPromptStep>>(value.clone()).ok()
                })
                .unwrap_or_default();
            let journal = crate::agent::model_log::load_prompt_journal(&self.sessions_dir, id);
            let migrated = journal.is_none() && !legacy_prompts.is_empty();
            let (prompts, journal_lines) = if let Some(journal) = journal {
                journal
            } else {
                let lines = legacy_prompts.len() as u64;
                if !legacy_prompts.is_empty() {
                    let _ = crate::agent::model_log::rewrite_prompt_journal(
                        &self.sessions_dir,
                        id,
                        &legacy_prompts,
                    );
                }
                (legacy_prompts, lines)
            };
            if matches!(
                &job.state,
                AgentJobState::Running | AgentJobState::AwaitingInput { .. }
            ) {
                job.state = AgentJobState::Paused {
                    reason: "interrupted; resume to continue".to_owned(),
                    commits: job.commits.clone(),
                };
                job.resumable = true;
            }
            let root = crate::agent::workspace::worktree_root_for(
                &config.job_id,
                config.worktree_root.as_deref(),
            );
            let workspace = AgentWorkspace {
                root,
                repo: config.repo.clone(),
                base_ref: config.base_ref.clone(),
                branch: crate::agent::workspace::branch_name(&config.job_id),
                run_id: config.job_id.clone(),
            };
            let history = session
                .content
                .get("history")
                .and_then(|value| serde_json::from_value::<Vec<AgentTurn>>(value.clone()).ok())
                .unwrap_or_else(|| reconstruct_history(&config.task, checkpoint.as_ref()));
            let pending_prompts = session
                .content
                .get("pendingPrompts")
                .and_then(|value| serde_json::from_value::<Vec<String>>(value.clone()).ok())
                .unwrap_or_default();
            let handle =
                AgentHandle::new(job, config.clone(), workspace, self.sessions_dir.clone());
            if let Some(checkpoint) = checkpoint {
                handle.set_checkpoint(Some(checkpoint));
            }
            handle.set_journal(prompts, journal_lines);
            handle.set_history(history);
            handle.set_pending_prompts(pending_prompts);
            if migrated {
                handle.persist();
            }
            self.handles
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(config.job_id.clone(), Arc::new(handle));
        }
        Ok(())
    }

    pub async fn start(
        &self,
        mut config: AgentRunConfig,
        provider: StoredProvider,
        api_key: String,
    ) -> Result<AgentJob, BackendError> {
        let workspace = AgentWorkspace::provision(
            &config.repo,
            &config.base_ref,
            &config.job_id,
            config.worktree_root.as_deref(),
        )
        .await?;
        // Freeze the resolved base commit, not a moving ref.
        config.base_ref = workspace.base_ref.clone();
        let sandbox = if config.use_docker {
            let image = match build_image(config.runtime, &config.dockerfile).await {
                Ok(image) => image,
                Err(error) => {
                    let _ = workspace.clone().discard().await;
                    return Err(error);
                }
            };
            match Sandbox::start(
                config.runtime,
                &config.job_id,
                &workspace.root,
                &config.worktree_git_dir(),
                &image,
                config.mount_git,
                config.network_allowed,
            )
            .await
            {
                Ok(sandbox) => Some(sandbox),
                Err(error) => {
                    let _ = workspace.clone().discard().await;
                    return Err(error);
                }
            }
        } else {
            None
        };
        let job = AgentJob {
            id: config.job_id.clone(),
            title: task_title(&config.task).unwrap_or_default(),
            mode: config.mode,
            state: AgentJobState::Running,
            todos: Vec::new(),
            commits: Vec::new(),
            resumable: false,
            prompt_count: 0,
            history_count: 0,
            llm_duration_ms: 0,
            trace: Vec::new(),
            summary: None,
            diff_bytes: 0,
            diff_preview: String::new(),
            error: None,
        };
        let handle = Arc::new(AgentHandle::new(
            job.clone(),
            config,
            workspace,
            self.sessions_dir.clone(),
        ));
        handle.append_user_turn(handle.config().task, 0);
        handle.persist();
        self.handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(job.id.clone(), handle.clone());
        spawn_agent(handle, provider, api_key, sandbox, None);
        Ok(job)
    }

    pub async fn resume(
        &self,
        id: &str,
        provider: StoredProvider,
        api_key: String,
    ) -> Result<AgentJob, BackendError> {
        let handle = self
            .handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(id)
            .cloned()
            .ok_or_else(|| BackendError::InvalidInput(format!("unknown agent job {id}")))?;
        let checkpoint = handle.checkpoint().ok_or_else(|| {
            BackendError::InvalidInput("no resumable checkpoint for this agent job".to_owned())
        })?;
        let status = handle.status();
        if matches!(
            status.state,
            AgentJobState::Done { .. }
                | AgentJobState::Failed { .. }
                | AgentJobState::Cancelled { .. }
        ) {
            return Err(BackendError::InvalidInput(
                "this agent job is not resumable; start a new run".to_owned(),
            ));
        }
        if !handle.workspace().root.is_dir() {
            return Err(BackendError::InvalidInput(
                "the agent worktree is missing; start a new run".to_owned(),
            ));
        }
        let config = handle.config();
        let sandbox = if config.use_docker {
            let image = build_image(config.runtime, &config.dockerfile).await?;
            Some(
                Sandbox::start(
                    config.runtime,
                    &config.job_id,
                    &handle.workspace().root,
                    &config.worktree_git_dir(),
                    &image,
                    config.mount_git,
                    config.network_allowed,
                )
                .await?,
            )
        } else {
            None
        };
        handle.reset_for_resume();
        handle.set_state(AgentJobState::Running);
        spawn_agent(handle.clone(), provider, api_key, sandbox, Some(checkpoint));
        Ok(handle.status())
    }

    /// Add a prompt to a live job or continue a paused/finished one. Running
    /// and awaiting-input jobs queue the prompt for their next safe point;
    /// paused and done jobs re-enter the loop with their checkpoint.
    pub async fn send_prompt(
        &self,
        id: &str,
        prompt: String,
        mode: Option<AgentTaskMode>,
        provider: StoredProvider,
        api_key: String,
    ) -> Result<AgentJob, BackendError> {
        let prompt = prompt.trim().to_owned();
        if prompt.is_empty() {
            return Err(BackendError::InvalidInput(
                "the prompt cannot be empty".to_owned(),
            ));
        }
        let handle = self
            .handle(id)
            .ok_or_else(|| BackendError::InvalidInput(format!("unknown agent job {id}")))?;
        let state = handle.status().state;
        match state {
            AgentJobState::Running | AgentJobState::AwaitingInput { .. } => {
                if let Some(mode) = mode
                    && mode != handle.config().mode
                {
                    return Err(BackendError::Conflict(
                        "the agent mode can only change when the session is paused or finished"
                            .to_owned(),
                    ));
                }
                handle.append_user_turn(prompt.clone(), handle.status().prompt_count + 1);
                handle.enqueue_prompt(prompt);
                handle.persist();
                Ok(handle.status())
            }
            AgentJobState::Paused { .. } | AgentJobState::Done { .. } => {
                let checkpoint = handle.checkpoint().ok_or_else(|| {
                    BackendError::InvalidInput(
                        "no resumable checkpoint for this agent job".to_owned(),
                    )
                })?;
                if !handle.workspace().root.is_dir() {
                    return Err(BackendError::InvalidInput(
                        "the agent worktree is missing; start a new run".to_owned(),
                    ));
                }
                let config = handle.config();
                let sandbox = if config.use_docker {
                    let image = build_image(config.runtime, &config.dockerfile).await?;
                    Some(
                        Sandbox::start(
                            config.runtime,
                            &config.job_id,
                            &handle.workspace().root,
                            &config.worktree_git_dir(),
                            &image,
                            config.mount_git,
                            config.network_allowed,
                        )
                        .await?,
                    )
                } else {
                    None
                };
                if let Some(mode) = mode {
                    handle.set_mode(mode);
                }
                handle.append_user_turn(prompt.clone(), checkpoint.step as u32 + 1);
                handle.enqueue_prompt(prompt);
                handle.reset_for_resume();
                handle.set_state(AgentJobState::Running);
                spawn_agent(handle.clone(), provider, api_key, sandbox, Some(checkpoint));
                Ok(handle.status())
            }
            AgentJobState::Cancelled { .. } | AgentJobState::Failed { .. } => {
                Err(BackendError::InvalidInput(
                    "this agent job cannot continue; start a new run".to_owned(),
                ))
            }
        }
    }

    pub fn history(&self, id: &str) -> Vec<AgentTurn> {
        self.handle(id)
            .map(|handle| handle.history())
            .unwrap_or_default()
    }

    pub fn status(&self, id: &str) -> Option<AgentJob> {
        self.handle(id).map(|handle| handle.status())
    }

    pub fn log(&self, id: &str, index: usize) -> Option<AgentPromptStep> {
        self.handle(id).and_then(|handle| handle.log(index))
    }

    pub fn pause(&self, id: &str) -> bool {
        self.handle(id)
            .map(|handle| {
                handle.pause();
                true
            })
            .unwrap_or(false)
    }

    pub fn cancel(&self, id: &str) -> bool {
        self.handle(id)
            .map(|handle| {
                handle.cancel();
                true
            })
            .unwrap_or(false)
    }

    pub fn answer(&self, id: &str, answer: AgentAnswer) -> bool {
        self.handle(id)
            .map(|handle| handle.answer(answer))
            .unwrap_or(false)
    }

    pub async fn diff(&self, id: &str) -> Result<String, BackendError> {
        let handle = self
            .handle(id)
            .ok_or_else(|| BackendError::InvalidInput(format!("unknown agent job {id}")))?;
        handle.workspace().diff().await
    }

    pub async fn discard(&self, id: &str) -> Result<(), BackendError> {
        let handle = self
            .handle(id)
            .ok_or_else(|| BackendError::InvalidInput(format!("unknown agent job {id}")))?;
        if matches!(
            handle.status().state,
            AgentJobState::Running | AgentJobState::AwaitingInput { .. }
        ) {
            return Err(BackendError::Conflict(
                "pause or cancel the agent before discarding it".to_owned(),
            ));
        }
        self.handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(id);
        let result = handle.workspace().clone().discard().await;
        // The session file is the saved-list entry; remove it with the
        // worktree so a discarded job cannot be restored after a restart.
        sessions::delete(&self.sessions_dir, id);
        result
    }

    pub fn ids(&self) -> Vec<String> {
        self.handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect()
    }

    pub fn repo_of(&self, id: &str) -> Option<PathBuf> {
        self.handle(id).map(|handle| handle.repo.clone())
    }

    pub fn provider_id(&self, id: &str) -> Option<String> {
        self.handle(id)
            .map(|handle| handle.config().provider_id)
            .unwrap_or_default()
    }

    pub fn branch(&self, id: &str) -> Option<String> {
        self.handle(id)
            .map(|handle| handle.workspace().branch.clone())
    }

    pub fn pending_question(&self, id: &str) -> Option<AgentQuestion> {
        self.handle(id).and_then(|handle| {
            handle
                .checkpoint()
                .and_then(|checkpoint| checkpoint.pending_question)
        })
    }

    pub fn list_for_repo(&self, repo: &std::path::Path) -> Vec<AgentJob> {
        let handles: Vec<Arc<AgentHandle>> = self
            .handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        handles
            .into_iter()
            .filter(|handle| handle.repo == repo)
            .map(|handle| handle.status())
            .collect()
    }

    /// Build unified saved-session rows for the coding-agent harness.
    pub fn summaries_for_repo(&self, repo: &std::path::Path) -> Vec<SessionSummary> {
        let handles: Vec<Arc<AgentHandle>> = self
            .handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        handles
            .into_iter()
            .filter(|handle| handle.repo == repo)
            .map(|handle| {
                let job = handle.status();
                let config = handle.config();
                let stored = sessions::read(&self.sessions_dir, &job.id);
                let updated_at = stored
                    .as_ref()
                    .map_or_else(sessions::now_ms, |session| session.updated_at);
                SessionSummary {
                    id: job.id.clone(),
                    kind: SessionKind::Coder,
                    title: agent_title(&config, &job),
                    state: agent_session_state(&job.state),
                    updated_at,
                    review: None,
                    coder: Some(job),
                }
            })
            .collect()
    }

    pub(super) fn handle(&self, id: &str) -> Option<Arc<AgentHandle>> {
        self.handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(id)
            .cloned()
    }
}

fn reconstruct_history(task: &str, checkpoint: Option<&AgentCheckpoint>) -> Vec<AgentTurn> {
    let mut history = Vec::new();
    if !task.trim().is_empty() {
        history.push(AgentTurn {
            role: AgentTurnRole::User,
            text: task.to_owned(),
            step: 0,
            at: 0,
        });
    }
    let Some(checkpoint) = checkpoint else {
        return history;
    };
    let mut assistant_step = 0u32;
    let mut questions: HashMap<String, ()> = HashMap::new();
    for message in &checkpoint.messages {
        match message.role.as_str() {
            "user"
                if message.content.trim() != task.trim()
                    && message.content != TEXT_NUDGE
                    && message.content != ROUND_LIMIT_NUDGE =>
            {
                history.push(AgentTurn {
                    role: AgentTurnRole::User,
                    text: message.content.clone(),
                    step: assistant_step,
                    at: 0,
                });
            }
            "assistant" => {
                if !message.content.trim().is_empty() {
                    assistant_step = assistant_step.saturating_add(1);
                    history.push(AgentTurn {
                        role: AgentTurnRole::Assistant,
                        text: message.content.clone(),
                        step: assistant_step,
                        at: 0,
                    });
                }
                for call in &message.tool_calls {
                    if call.name == "ask_user"
                        && let Some(text) = question_text_from_args(&call.args)
                    {
                        history.push(AgentTurn {
                            role: AgentTurnRole::Question,
                            text,
                            step: assistant_step.saturating_add(1),
                            at: 0,
                        });
                        questions.insert(call.id.clone(), ());
                    }
                }
            }
            "tool" => {
                if let Some(id) = &message.tool_call_id
                    && questions.remove(id).is_some()
                    && !message.content.trim().is_empty()
                {
                    history.push(AgentTurn {
                        role: AgentTurnRole::Answer,
                        text: message.content.clone(),
                        step: assistant_step,
                        at: 0,
                    });
                }
            }
            _ => {}
        }
    }
    history
}

fn question_text_from_args(args: &Value) -> Option<String> {
    let prompt = args.get("question").and_then(Value::as_str)?.trim();
    if prompt.is_empty() {
        return None;
    }
    let mut text = prompt.to_owned();
    if let Some(options) = args.get("options").and_then(Value::as_array)
        && !options.is_empty()
    {
        text.push_str("\n\nOptions:");
        for option in options {
            let Some(label) = option.get("label").and_then(Value::as_str) else {
                continue;
            };
            text.push_str("\n- ");
            text.push_str(label);
            if let Some(description) = option.get("description").and_then(Value::as_str) {
                text.push_str(": ");
                text.push_str(description);
            }
        }
    }
    Some(text)
}

fn agent_title(config: &AgentRunConfig, job: &AgentJob) -> String {
    let title = job.title.trim();
    if !title.is_empty() {
        return title.to_owned();
    }
    task_title(&config.task)
        .or_else(|| job.summary.clone())
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| job.id.clone())
}

fn task_title(task: &str) -> Option<String> {
    task.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(ToOwned::to_owned)
}

fn agent_session_state(state: &AgentJobState) -> SessionState {
    match state {
        AgentJobState::Running => SessionState::Running,
        AgentJobState::AwaitingInput { .. } => SessionState::AwaitingInput,
        AgentJobState::Done { .. } => SessionState::Done,
        AgentJobState::Paused { .. } => SessionState::Paused,
        AgentJobState::Cancelled { .. } => SessionState::Cancelled,
        AgentJobState::Failed { .. } => SessionState::Error,
    }
}

pub(super) fn spawn_agent(
    handle: Arc<AgentHandle>,
    provider: StoredProvider,
    api_key: String,
    sandbox: Option<Sandbox>,
    checkpoint: Option<AgentCheckpoint>,
) {
    let deps = AgentDeps {
        config: handle.config(),
        provider,
        api_key,
        workspace: handle.workspace().clone(),
        sandbox,
        checkpoint,
        handle: handle.clone(),
    };
    tokio::spawn(async move {
        let _ = run_agent_job(deps).await;
    });
}

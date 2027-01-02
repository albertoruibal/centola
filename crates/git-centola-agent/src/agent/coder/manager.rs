use super::*;
use crate::LockExt;

use git_centola_types::{SessionKind, SessionState, SessionSummary};

use crate::agent::engine::sandbox::start_run_sandbox;
use crate::agent::plugins::FunctionPlugins;
use crate::agent::sandbox::Sandbox;

/// Outcome of starting or resuming the unified rebase-and-merge flow.
#[derive(Debug)]
pub enum RebaseMergeStart {
    /// The scratch branch was rebased and fast-forward merged; the worktree and
    /// branch were removed and the session stays open.
    Merged,
    /// The coder session is running to resolve conflicts; the UI keeps polling
    /// and the loop will retry the merge when the turn finishes.
    FixingConflicts(Box<AgentJob>),
}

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
            job.live = config.live || config.main_worktree;
            job.main_worktree = config.main_worktree;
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
            let workspace = if config.live || config.main_worktree {
                AgentWorkspace::live(&config.repo, &config.base_ref, &config.job_id)
            } else {
                let root = crate::agent::workspace::worktree_root_for_restore(
                    &config.repo,
                    &config.job_id,
                    config.worktree_root.as_deref(),
                );
                AgentWorkspace {
                    root,
                    repo: config.repo.clone(),
                    base_ref: config.base_ref.clone(),
                    branch: crate::agent::workspace::branch_name(&config.job_id),
                    run_id: config.job_id.clone(),
                }
            };
            let history = session
                .content
                .get("history")
                .and_then(|value| serde_json::from_value::<Vec<AgentTurn>>(value.clone()).ok())
                .unwrap_or_else(|| reconstruct_history(&config.task, checkpoint.as_ref()));
            let trace = session
                .content
                .get("trace")
                .and_then(|value| {
                    serde_json::from_value::<Vec<ReviewTraceStep>>(value.clone()).ok()
                })
                .unwrap_or_default();
            let pending_prompts = session
                .content
                .get("pendingPrompts")
                .and_then(|value| serde_json::from_value::<Vec<AgentPrompt>>(value.clone()).ok())
                .unwrap_or_default();
            let handle =
                AgentHandle::new(job, config.clone(), workspace, self.sessions_dir.clone());
            handle.set_trace(trace);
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
                .lock_or_recover()
                .insert(config.job_id.clone(), Arc::new(handle));
        }
        Ok(())
    }

    pub async fn start(
        &self,
        mut config: AgentRunConfig,
        provider: StoredProvider,
        api_key: String,
        plugins: FunctionPlugins,
    ) -> Result<AgentJob, BackendError> {
        if config.main_worktree {
            config.live = true;
            config.merge_on_finish = false;
        }
        let workspace = if config.live {
            if config.main_worktree {
                let cancel = CancellationToken::new();
                let base = crate::exec::run_git_checked(
                    &config.repo,
                    &[
                        "rev-parse".to_owned(),
                        "--verify".to_owned(),
                        format!("{}^{{commit}}", config.base_ref),
                    ],
                    &cancel,
                )
                .await?
                .stdout
                .trim()
                .to_owned();
                config.base_ref = base;
            }
            AgentWorkspace::live(&config.repo, &config.base_ref, &config.job_id)
        } else {
            AgentWorkspace::provision(
                &config.repo,
                &config.base_ref,
                &config.job_id,
                config.worktree_root.as_deref(),
            )
            .await?
        };
        // Freeze the resolved base commit, not a moving ref, but remember the
        // spec so a resume can re-resolve it and rebase the worktree forward.
        // A live session has no scratch branch to rebase, so keep the ref.
        let base_spec = config.base_ref.clone();
        if !config.live {
            config.base_ref = workspace.base_ref.clone();
            config.base_ref_spec = Some(base_spec);
        }
        let sandbox = match start_agent_sandbox(&config, &workspace).await {
            Ok(sandbox) => sandbox,
            Err(error) => {
                let _ = workspace.clone().discard().await;
                return Err(error);
            }
        };
        let vnc_port = sandbox.as_ref().and_then(|sandbox| sandbox.vnc_port);
        let context_window = coder_context_window(
            &provider,
            tool_catalogue_with_git(config.mode, &plugins, config.main_worktree).tokens(),
            config.context_budget_percent,
        );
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
            diff_bytes: 0,
            diff_preview: String::new(),
            error: None,
            context_usage: Some(git_centola_types::ContextUsage::new(context_window)),
            merged: false,
            live: config.live,
            main_worktree: config.main_worktree,
            merge_on_finish: config.merge_on_finish,
            merge_in_progress: false,
            vnc_port,
        };
        let handle = Arc::new(AgentHandle::new(
            job.clone(),
            config,
            workspace,
            self.sessions_dir.clone(),
        ));
        handle.append_user_turn_with_images(handle.config().task, handle.config().images, 0);
        handle.persist();
        self.handles
            .lock_or_recover()
            .insert(job.id.clone(), handle.clone());
        spawn_agent(handle, provider, api_key, sandbox, None, plugins);
        Ok(job)
    }

    pub async fn resume(
        &self,
        id: &str,
        provider: StoredProvider,
        api_key: String,
        plugins: FunctionPlugins,
    ) -> Result<AgentJob, BackendError> {
        let handle = self
            .handles
            .lock_or_recover()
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
                | AgentJobState::Running
                | AgentJobState::AwaitingInput { .. }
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
        // Rebase before the session implements so it works on top of the
        // current base branch rather than the commit frozen at start.
        Self::sync_worktree_onto_base(&handle, true, &CancellationToken::new()).await?;
        let config = handle.config();
        let sandbox = start_agent_sandbox(&config, handle.workspace()).await?;
        handle.set_vnc_port(sandbox.as_ref().and_then(|sandbox| sandbox.vnc_port));
        let context_window = coder_context_window(
            &provider,
            tool_catalogue_with_git(config.mode, &plugins, config.main_worktree).tokens(),
            config.context_budget_percent,
        );
        handle.reset_for_resume();
        handle.set_context_window(context_window);
        handle.set_state(AgentJobState::Running);
        spawn_agent(
            handle.clone(),
            provider,
            api_key,
            sandbox,
            Some(checkpoint),
            plugins,
        );
        Ok(handle.status())
    }

    /// Switch a session's task mode without sending a prompt. Any state that
    /// can still continue accepts a switch, including a live run: a running
    /// loop picks the new mode up at its next step.
    pub fn set_mode(&self, id: &str, mode: AgentTaskMode) -> Result<AgentJob, BackendError> {
        let handle = self
            .handle(id)
            .ok_or_else(|| BackendError::InvalidInput(format!("unknown agent job {id}")))?;
        if matches!(
            handle.status().state,
            AgentJobState::Cancelled { .. } | AgentJobState::Failed { .. }
        ) {
            return Err(BackendError::InvalidInput(
                "this agent job cannot continue; start a new run".to_owned(),
            ));
        }
        handle.set_mode(mode);
        Ok(handle.status())
    }

    pub fn set_merge_on_finish(&self, id: &str, enabled: bool) -> Result<AgentJob, BackendError> {
        let handle = self
            .handle(id)
            .ok_or_else(|| BackendError::InvalidInput(format!("unknown agent job {id}")))?;
        if matches!(
            handle.status().state,
            AgentJobState::Cancelled { .. } | AgentJobState::Failed { .. }
        ) {
            return Err(BackendError::InvalidInput(
                "this agent job cannot continue; start a new run".to_owned(),
            ));
        }
        if handle.workspace().is_live() {
            return Err(BackendError::InvalidInput(
                "this session runs on the repository's own checkout and cannot merge its work"
                    .to_owned(),
            ));
        }
        handle.set_merge_on_finish(enabled);
        Ok(handle.status())
    }

    /// Add a prompt to a live job or continue a paused/finished one. A running
    /// job pauses its current turn, adds the prompt and continues from it;
    /// awaiting-input jobs queue the prompt for their next safe point; paused
    /// and done jobs re-enter the loop with their checkpoint.
    #[allow(clippy::too_many_arguments)]
    pub async fn send_prompt(
        &self,
        id: &str,
        prompt: String,
        images: Vec<AgentImage>,
        mode: Option<AgentTaskMode>,
        merge_on_finish: Option<bool>,
        provider: StoredProvider,
        api_key: String,
        plugins: FunctionPlugins,
    ) -> Result<AgentJob, BackendError> {
        let (clean_prompt, merge_command) = git_centola_types::strip_merge_command(prompt.trim());
        let merge_on_finish = merge_on_finish.or(merge_command.then_some(true));
        let prompt = if merge_command {
            clean_prompt
        } else {
            prompt.trim().to_owned()
        };
        if prompt.is_empty() && images.is_empty() && merge_on_finish != Some(true) {
            return Err(BackendError::InvalidInput(
                "the prompt cannot be empty".to_owned(),
            ));
        }
        let mut handle = self
            .handle(id)
            .ok_or_else(|| BackendError::InvalidInput(format!("unknown agent job {id}")))?;
        if let Some(enabled) = merge_on_finish {
            handle.set_merge_on_finish(enabled);
        }
        if prompt.is_empty() && images.is_empty() {
            // A bare `/merge` on a finished or paused run rebases and merges
            // its worktree right away instead of waiting for another prompt.
            let ready = !handle.workspace().is_live()
                && !handle.status().merged
                && match &handle.status().state {
                    AgentJobState::Done { commits } => !commits.is_empty(),
                    AgentJobState::Paused { .. } => true,
                    _ => false,
                };
            if merge_on_finish == Some(true) && ready {
                let cancel = CancellationToken::new();
                return match self
                    .rebase_and_merge(id, provider, api_key, plugins, &cancel)
                    .await?
                {
                    RebaseMergeStart::Merged => Ok(handle.status()),
                    RebaseMergeStart::FixingConflicts(job) => Ok(*job),
                };
            }
            return Ok(handle.status());
        }
        let state = handle.status().state;
        match state {
            AgentJobState::Running | AgentJobState::AwaitingInput { .. } => {
                if let Some(mode) = mode
                    && mode != handle.config().mode
                {
                    // Switch first so the queued prompt and the rest of the
                    // loop run in the requested mode.
                    handle.set_mode(mode);
                }
                handle.append_user_turn_with_images(
                    prompt.clone(),
                    images.clone(),
                    handle.status().prompt_count + 1,
                );
                handle.enqueue_prompt(AgentPrompt {
                    text: prompt,
                    images,
                });
                handle.persist();
                Ok(handle.status())
            }
            AgentJobState::Paused { .. } | AgentJobState::Done { .. } => {
                let checkpoint = if handle.status().merged {
                    let checkpoint = handle.checkpoint().ok_or_else(|| {
                        BackendError::InvalidInput(
                            "no resumable checkpoint for this agent job".to_owned(),
                        )
                    })?;
                    Self::recreate_merged_worktree(&mut handle).await?;
                    let refreshed = handle.checkpoint().unwrap_or(checkpoint);
                    self.handles
                        .lock_or_recover()
                        .insert(handle.job_id.clone(), handle.clone());
                    refreshed
                } else {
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
                    checkpoint
                };
                if let Some(mode) = mode {
                    handle.set_mode(mode);
                }
                let config = handle.config();
                let context_window = coder_context_window(
                    &provider,
                    tool_catalogue_with_git(config.mode, &plugins, config.main_worktree).tokens(),
                    config.context_budget_percent,
                );
                // Record the prompt and flip the job to running right away so
                // the conversation shows the new message immediately. Syncing
                // the worktree onto the base and starting the sandbox can take
                // a long time, so they run in the background below.
                let step = checkpoint.step as u32 + 1;
                handle.append_user_turn_with_images(prompt.clone(), images.clone(), step);
                handle.enqueue_prompt(AgentPrompt {
                    text: prompt,
                    images,
                });
                handle.reset_for_resume();
                handle.set_context_window(context_window);
                handle.set_state(AgentJobState::Running);
                let job = handle.status();
                tokio::spawn(async move {
                    let was_rebasing = handle
                        .workspace()
                        .rebase_in_progress()
                        .await
                        .unwrap_or(false);
                    if let Err(error) =
                        Self::sync_worktree_onto_base(&handle, false, &CancellationToken::new())
                            .await
                    {
                        Self::fail_background_resume(&handle, error);
                        return;
                    }
                    if !was_rebasing
                        && handle
                            .workspace()
                            .rebase_in_progress()
                            .await
                            .unwrap_or(false)
                    {
                        // Leave the worktree stopped at the conflict and tell the
                        // session to resolve it before it implements.
                        handle.prepend_pending_prompt(REBASE_BEFORE_START_PROMPT);
                        handle.persist();
                    }
                    let config = handle.config();
                    let sandbox = match start_agent_sandbox(&config, handle.workspace()).await {
                        Ok(sandbox) => sandbox,
                        Err(error) => {
                            Self::fail_background_resume(&handle, error);
                            return;
                        }
                    };
                    handle.set_vnc_port(sandbox.as_ref().and_then(|sandbox| sandbox.vnc_port));
                    // The user may have paused or cancelled while the worktree
                    // and sandbox were being prepared.
                    if Self::abort_prepared_resume(&handle) {
                        if let Some(sandbox) = sandbox {
                            sandbox.stop().await;
                        }
                        return;
                    }
                    spawn_agent(
                        handle.clone(),
                        provider,
                        api_key,
                        sandbox,
                        Some(checkpoint),
                        plugins,
                    );
                });
                Ok(job)
            }
            AgentJobState::Cancelled { .. } | AgentJobState::Failed { .. } => {
                Err(BackendError::InvalidInput(
                    "this agent job cannot continue; start a new run".to_owned(),
                ))
            }
        }
    }

    /// Mark a session that was resuming in the background as failed, unless
    /// the user paused or cancelled it while its worktree and sandbox were
    /// being prepared.
    fn fail_background_resume(handle: &AgentHandle, error: BackendError) {
        if !matches!(handle.status().state, AgentJobState::Running) {
            return;
        }
        handle.set_state(AgentJobState::Failed {
            error: error.to_string(),
        });
    }

    /// Finish the state of a session that was paused or cancelled before its
    /// background resume could start the loop. Returns true when there is
    /// nothing left to start.
    fn abort_prepared_resume(handle: &AgentHandle) -> bool {
        let status = handle.status();
        if matches!(status.state, AgentJobState::Running) {
            if !handle.is_cancelled() {
                return false;
            }
            handle.set_checkpoint(None);
            handle.set_state(AgentJobState::Cancelled {
                commits: status.commits,
            });
        }
        true
    }

    pub fn history(&self, id: &str) -> Vec<AgentTurn> {
        self.handle(id)
            .map(|handle| handle.history())
            .unwrap_or_default()
    }

    pub fn status(&self, id: &str) -> Option<AgentJob> {
        self.handle(id).map(|handle| handle.status())
    }

    pub fn trace(&self, id: &str, index: usize) -> Option<ReviewTraceStep> {
        self.handle(id).and_then(|handle| handle.trace_step(index))
    }

    pub fn log(&self, id: &str, index: usize) -> Option<AgentPromptStep> {
        self.handle(id).and_then(|handle| handle.log(index))
    }

    pub fn export(&self, id: &str) -> Option<AgentLogExport> {
        self.handle(id).map(|handle| handle.export())
    }

    pub fn pause(&self, id: &str) -> bool {
        self.handle(id).is_some_and(|handle| handle.pause())
    }

    pub fn cancel(&self, id: &str) -> bool {
        let Some(handle) = self.handle(id) else {
            return false;
        };
        let status = handle.status();
        handle.cancel();
        if matches!(
            status.state,
            AgentJobState::Paused { .. } | AgentJobState::Done { .. }
        ) {
            handle.set_checkpoint(None);
            handle.set_state(AgentJobState::Cancelled {
                commits: status.commits,
            });
        }
        true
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
        let base = handle.config().base_ref;
        handle.workspace().diff_from(&base).await
    }

    async fn rebaseable_handle(&self, id: &str) -> Result<Arc<AgentHandle>, BackendError> {
        let handle = self
            .handle(id)
            .ok_or_else(|| BackendError::InvalidInput(format!("unknown agent job {id}")))?;
        let status = handle.status();
        if !matches!(
            status.state,
            AgentJobState::Done { .. } | AgentJobState::Paused { .. }
        ) {
            return Err(BackendError::Conflict(
                "the agent session must be finished or paused to rebase its worktree".to_owned(),
            ));
        }
        if !handle.workspace().root.is_dir() {
            return Err(BackendError::InvalidInput(
                "the agent worktree is missing; start a new run".to_owned(),
            ));
        }
        if handle.workspace().is_live() {
            return Err(BackendError::Conflict(
                "this session runs on the repository's own checkout and cannot be rebased"
                    .to_owned(),
            ));
        }
        if handle.workspace().rebase_in_progress().await? {
            return Err(BackendError::Conflict(
                "an agent rebase is already in progress".to_owned(),
            ));
        }
        if !handle.workspace().is_clean().await? {
            return Err(BackendError::Conflict(
                "commit or finish the agent work before rebasing its worktree".to_owned(),
            ));
        }
        Ok(handle)
    }

    /// Rebase the scratch branch onto whatever the base spec resolves to now,
    /// so a session that is about to implement always works on top of the
    /// current base branch. Returns `Ok(true)` when the worktree moved.
    async fn sync_worktree_onto_base(
        handle: &AgentHandle,
        abort_on_conflict: bool,
        cancel: &CancellationToken,
    ) -> Result<bool, BackendError> {
        let workspace = handle.workspace();
        // A live session works in the user's checkout; it has no scratch
        // branch to realign with the base.
        if workspace.is_live() {
            return Ok(false);
        }
        // A rebase already stopped on conflicts belongs to the conflict-fix
        // session; do not restart it or throw the resolution away.
        if workspace.rebase_in_progress().await? {
            return Ok(false);
        }
        let config = handle.config();
        let spec = config
            .base_ref_spec
            .filter(|spec| !spec.trim().is_empty() && !spec.starts_with('-'))
            .unwrap_or_else(|| config.base_ref.clone());
        let repo = workspace.repo.clone();
        let target = crate::exec::run_git_checked(
            &repo,
            &[
                "rev-parse".to_owned(),
                "--verify".to_owned(),
                format!("{spec}^{{commit}}"),
            ],
            cancel,
        )
        .await?
        .stdout
        .trim()
        .to_owned();
        if target == config.base_ref {
            return Ok(false);
        }
        if !workspace.is_clean().await? {
            return Err(BackendError::Conflict(
                "commit or finish the agent work before rebasing its worktree".to_owned(),
            ));
        }
        Self::rebase_handle_onto(handle, &target, abort_on_conflict, cancel).await
    }

    async fn rebase_handle_onto(
        handle: &AgentHandle,
        target: &str,
        abort_on_conflict: bool,
        cancel: &CancellationToken,
    ) -> Result<bool, BackendError> {
        let old_base = handle.config().base_ref;
        let workspace = handle.workspace();
        match workspace
            .rebase_onto(&old_base, target, abort_on_conflict, cancel)
            .await?
        {
            crate::agent::workspace::RebaseOutcome::Completed => {
                let commits = workspace.commits_from(target).await?;
                let diff = workspace.diff_from(target).await?;
                handle.apply_rebased(target, &commits, &diff);
                Ok(true)
            }
            crate::agent::workspace::RebaseOutcome::Conflict { paths } if abort_on_conflict => {
                Err(BackendError::RebaseConflict(paths))
            }
            crate::agent::workspace::RebaseOutcome::Conflict { .. } => Ok(false),
        }
    }

    /// Rebase the coder scratch branch onto the repository's current HEAD.
    /// Conflicts abort the rebase and are returned as `agent_rebase_conflict`
    /// so the UI can offer a conflict-fix continuation.
    pub async fn rebase_onto_head(
        &self,
        id: &str,
        cancel: &CancellationToken,
    ) -> Result<AgentJob, BackendError> {
        let handle = self.rebaseable_handle(id).await?;
        let repo = handle.workspace().repo.clone();
        let target = current_head_commit(&repo, cancel).await?;
        Self::rebase_handle_onto(&handle, &target, true, cancel).await?;
        Ok(handle.status())
    }

    /// Start the rebase again but leave the worktree stopped at conflicts. The
    /// caller resumes the same coder session with a conflict-resolution prompt.
    /// Returns `None` when the rebase completed without conflicts.
    pub async fn begin_rebase_conflict_fix(
        &self,
        id: &str,
        cancel: &CancellationToken,
    ) -> Result<Option<AgentJob>, BackendError> {
        let handle = self.rebaseable_handle(id).await?;
        let repo = handle.workspace().repo.clone();
        let target = current_head_commit(&repo, cancel).await?;
        if Self::rebase_handle_onto(&handle, &target, false, cancel).await? {
            Ok(None)
        } else {
            Ok(Some(handle.status()))
        }
    }

    pub async fn abort_rebase(&self, id: &str) -> Result<(), BackendError> {
        let handle = self
            .handle(id)
            .ok_or_else(|| BackendError::InvalidInput(format!("unknown agent job {id}")))?;
        handle.workspace().abort_rebase().await
    }

    pub async fn rebase_in_progress(&self, id: &str) -> Result<bool, BackendError> {
        let handle = self
            .handle(id)
            .ok_or_else(|| BackendError::InvalidInput(format!("unknown agent job {id}")))?;
        handle.workspace().rebase_in_progress().await
    }

    /// Recreate a merged session's scratch worktree from the merged commit so a
    /// follow-up prompt can continue in a fresh branch. The handle's workspace
    /// must point at the new worktree.
    async fn recreate_merged_worktree(handle: &mut Arc<AgentHandle>) -> Result<(), BackendError> {
        let config = handle.config();
        if config.live || config.main_worktree {
            return Err(BackendError::InvalidInput(
                "the agent worktree is missing; start a new run".to_owned(),
            ));
        }
        let base_spec = config
            .base_ref_spec
            .clone()
            .filter(|spec| !spec.trim().is_empty() && !spec.starts_with('-'))
            .unwrap_or_else(|| config.base_ref.clone());
        let workspace = AgentWorkspace::provision(
            &config.repo,
            &base_spec,
            &config.job_id,
            config.worktree_root.as_deref(),
        )
        .await?;
        handle.reset_after_merged(&workspace.base_ref);
        let replacement = Arc::new(AgentHandle {
            job_id: handle.job_id.clone(),
            repo: handle.repo.clone(),
            created_at: handle.created_at,
            sessions_dir: handle.sessions_dir.clone(),
            workspace,
            record: Mutex::new(handle.snapshot_record()),
            control: crate::agent::engine::RunControl::new(),
            answer: Mutex::new(None),
            prompt_notify: tokio::sync::Notify::new(),
        });
        *handle = replacement;
        Ok(())
    }

    /// Rebase the coder scratch worktree onto HEAD and fast-forward merge it.
    /// When the rebase conflicts, the same coder session resolves the markers
    /// with `rebase_continue`; the loop then retries the merge up to
    /// `MAX_REBASE_MERGE_ATTEMPTS` times.
    pub async fn rebase_and_merge(
        &self,
        id: &str,
        provider: StoredProvider,
        api_key: String,
        plugins: FunctionPlugins,
        cancel: &CancellationToken,
    ) -> Result<RebaseMergeStart, BackendError> {
        let handle = self
            .handle(id)
            .ok_or_else(|| BackendError::InvalidInput(format!("unknown agent job {id}")))?;
        let state = handle.status().state;
        match state {
            AgentJobState::Done { .. } | AgentJobState::Paused { .. } => {}
            AgentJobState::Running | AgentJobState::AwaitingInput { .. } => {
                return Err(BackendError::Conflict(
                    "finish or pause the agent before merging its worktree".to_owned(),
                ));
            }
            AgentJobState::Cancelled { .. } | AgentJobState::Failed { .. } => {
                return Err(BackendError::InvalidInput(
                    "this agent job cannot continue; start a new run".to_owned(),
                ));
            }
        }
        if handle.workspace().is_live() {
            return Err(BackendError::InvalidInput(
                "this session runs on the repository's own checkout and cannot merge its work"
                    .to_owned(),
            ));
        }
        if !handle.workspace().root.is_dir() {
            return Err(BackendError::InvalidInput(
                "the agent worktree is missing; start a new run".to_owned(),
            ));
        }
        handle.set_merge_attempts(0);
        handle.set_merge_in_progress(true);
        handle.persist();
        self.continue_merge(&handle, provider, api_key, plugins, cancel)
            .await
    }

    /// Drive the rebase -> conflict-fix -> merge loop from the current state.
    /// Re-entrant: after a conflict-fix turn ends, the same handle calls this
    /// again to retry the merge.
    pub(super) async fn continue_merge(
        &self,
        handle: &Arc<AgentHandle>,
        provider: StoredProvider,
        api_key: String,
        plugins: FunctionPlugins,
        cancel: &CancellationToken,
    ) -> Result<RebaseMergeStart, BackendError> {
        if handle.is_cancelled() {
            handle.set_merge_in_progress(false);
            handle.persist();
            return Ok(RebaseMergeStart::FixingConflicts(Box::new(handle.status())));
        }
        loop {
            let attempt = handle.merge_attempts();
            if attempt >= MAX_REBASE_MERGE_ATTEMPTS {
                let message = format!(
                    "could not rebase and merge the agent result after {attempt} attempt(s); the rebase was aborted and the worktree kept"
                );
                return self.fail_merge(handle, message).await;
            }
            let next = attempt + 1;
            handle.set_merge_attempts(next);
            handle.set_merge_in_progress(true);
            let outcome = match try_rebase_and_merge(handle, cancel).await {
                Ok(outcome) => outcome,
                Err(error) => {
                    let message = format!("could not rebase and merge the agent result: {error}");
                    return self.fail_merge(handle, message).await;
                }
            };
            match outcome {
                MergeAttempt::Merged { commits } => {
                    cleanup_merged(handle).await;
                    handle.mark_merged(commits);
                    return Ok(RebaseMergeStart::Merged);
                }
                MergeAttempt::Conflict { paths } => {
                    handle.set_merge_attempts(next);
                    let checkpoint = handle.checkpoint();
                    let workspace = handle.workspace();
                    let sandbox = match start_agent_sandbox(&handle.config(), workspace).await {
                        Ok(sandbox) => sandbox,
                        Err(error) => {
                            let message =
                                format!("could not start the conflict-fix agent sandbox: {error}");
                            return self.fail_merge(handle, message).await;
                        }
                    };
                    handle.set_vnc_port(sandbox.as_ref().and_then(|sandbox| sandbox.vnc_port));
                    let config = handle.config();
                    let context_window = coder_context_window(
                        &provider,
                        tool_catalogue_with_git(config.mode, &plugins, config.main_worktree)
                            .tokens(),
                        config.context_budget_percent,
                    );
                    let step = checkpoint.as_ref().map_or(0, |checkpoint| checkpoint.step);
                    let prompt = if paths.is_empty() {
                        REBASE_CONFLICT_PROMPT.to_owned()
                    } else {
                        format!(
                            "{REBASE_CONFLICT_PROMPT}\n\nConflicted paths: {}",
                            paths.join(", ")
                        )
                    };
                    handle.append_user_turn(prompt.clone(), step as u32 + 1);
                    handle.enqueue_prompt(AgentPrompt::text(prompt));
                    handle.reset_for_resume();
                    handle.set_context_window(context_window);
                    handle.set_state(AgentJobState::Running);
                    spawn_agent(
                        handle.clone(),
                        provider,
                        api_key,
                        sandbox,
                        checkpoint,
                        plugins,
                    );
                    return Ok(RebaseMergeStart::FixingConflicts(Box::new(handle.status())));
                }
                MergeAttempt::Retry { detail, .. } => {
                    if let Some(detail) = detail {
                        handle.push_trace(ReviewTraceStep {
                            batch_index: 0,
                            step: handle.status().prompt_count,
                            tool: "rebase_and_merge".to_owned(),
                            args: Value::Null,
                            result_summary: detail.clone(),
                            result: detail,
                            duration_ms: 0,
                            started_at_ms: crate::agent::sessions::now_ms(),
                        });
                    }
                    continue;
                }
            }
        }
    }

    async fn fail_merge(
        &self,
        handle: &Arc<AgentHandle>,
        message: String,
    ) -> Result<RebaseMergeStart, BackendError> {
        let _ = handle.workspace().abort_rebase().await;
        handle.set_merge_in_progress(false);
        handle.set_merge_error(&message);
        handle.set_state(AgentJobState::Failed {
            error: message.clone(),
        });
        Err(BackendError::Conflict(message))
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
        self.handles.lock_or_recover().remove(id);
        stop_session_containers_for(
            &handle.sessions_dir,
            &handle.repo,
            &handle.job_id,
            handle.config().runtime,
        )
        .await;
        let workspace = handle.workspace().clone();
        let result = if workspace.is_live() {
            // The live checkout belongs to the user; only the session goes.
            Ok(())
        } else {
            workspace.discard().await
        };
        // The session file is the saved-list entry; remove it with the
        // worktree so a discarded job cannot be restored after a restart.
        sessions::delete(&self.sessions_dir, id);
        result
    }

    pub fn ids(&self) -> Vec<String> {
        self.handles.lock_or_recover().keys().cloned().collect()
    }

    /// Ids of the agent jobs still running (or waiting for input) for a repo.
    /// A job whose cancel was requested no longer counts as active.
    pub fn active_ids_for_repo(&self, repo: &std::path::Path) -> Vec<String> {
        let handles: Vec<Arc<AgentHandle>> =
            self.handles.lock_or_recover().values().cloned().collect();
        handles
            .into_iter()
            .filter(|handle| {
                handle.repo == repo
                    && !handle.is_cancelled()
                    && matches!(
                        handle.status().state,
                        AgentJobState::Running | AgentJobState::AwaitingInput { .. }
                    )
            })
            .map(|handle| handle.job_id.clone())
            .collect()
    }

    /// Stop and forget every agent job for `repo`, keeping saved sessions.
    pub fn close_for_repo(&self, repo: &std::path::Path) -> usize {
        let mut handles = self.handles.lock_or_recover();
        let ids: Vec<String> = handles
            .iter()
            .filter(|(_, handle)| handle.repo == repo)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ids {
            if let Some(handle) = handles.remove(id) {
                handle.cancel();
            }
        }
        ids.len()
    }

    /// Stop every live agent run without forgetting its session.
    pub fn shutdown(&self) {
        let handles: Vec<Arc<AgentHandle>> =
            self.handles.lock_or_recover().values().cloned().collect();
        for handle in handles {
            handle.cancel();
        }
    }

    pub fn repo_of(&self, id: &str) -> Option<PathBuf> {
        self.handle(id).map(|handle| handle.repo.clone())
    }

    pub fn network_allowed(&self, id: &str) -> Option<bool> {
        self.handles
            .lock_or_recover()
            .get(id)
            .map(|handle| handle.config().network_allowed)
    }

    pub fn provider_id(&self, id: &str) -> Option<String> {
        self.handle(id)
            .map(|handle| handle.config().provider_id)
            .unwrap_or_default()
    }

    pub fn model(&self, id: &str) -> Option<String> {
        self.handle(id)
            .map(|handle| handle.config().model)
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
        let handles: Vec<Arc<AgentHandle>> =
            self.handles.lock_or_recover().values().cloned().collect();
        handles
            .into_iter()
            .filter(|handle| handle.repo == repo)
            .map(|handle| handle.status())
            .collect()
    }

    /// Build unified saved-session rows for the coding-agent harness.
    pub fn summaries_for_repo(&self, repo: &std::path::Path) -> Vec<SessionSummary> {
        let handles: Vec<Arc<AgentHandle>> =
            self.handles.lock_or_recover().values().cloned().collect();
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
                    auditor: None,
                }
            })
            .collect()
    }

    pub(super) fn handle(&self, id: &str) -> Option<Arc<AgentHandle>> {
        self.handles.lock_or_recover().get(id).cloned()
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
            images: Vec::new(),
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
                    && !is_turn_guard_nudge(&message.content) =>
            {
                history.push(AgentTurn {
                    role: AgentTurnRole::User,
                    text: message.content.clone(),
                    step: assistant_step,
                    at: 0,
                    images: message
                        .images
                        .iter()
                        .map(|image| AgentImage {
                            media_type: image.media_type.clone(),
                            data: image.data.clone(),
                        })
                        .collect(),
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
                        images: Vec::new(),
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
                            images: Vec::new(),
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
                        images: Vec::new(),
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

pub(super) async fn start_agent_sandbox(
    config: &AgentRunConfig,
    workspace: &AgentWorkspace,
) -> Result<Option<Sandbox>, BackendError> {
    let sandbox = crate::agent::engine::RunSandboxConfig {
        enabled: config.use_docker,
        dockerfile: config.dockerfile.clone(),
        runtime: config.runtime,
        network_allowed: config.network_allowed,
        memory_mb: config.memory_mb,
        cpus: config.cpus,
        tmpfs_mb: config.tmpfs_mb,
        gpu: config.gpu,
        docker_in_docker: config.docker_in_docker,
        exec_timeout_ms: config.exec_timeout_ms,
        worktree_root: config.worktree_root.clone(),
        git_write: config.main_worktree,
        vnc_enabled: config.vnc_enabled,
    };
    start_run_sandbox(&config.job_id, &config.repo, workspace, &sandbox).await
}

/// Force-stop every container for a session that is being discarded/deleted,
/// releasing any open-tab hold first.
async fn stop_session_containers_for(
    _sessions_dir: &Path,
    repo: &Path,
    job_id: &str,
    runtime: crate::agent::sandbox::SandboxRuntime,
) {
    crate::agent::sandbox::force_stop_session_containers(runtime, repo, job_id).await;
}

fn spawn_agent(
    handle: Arc<AgentHandle>,
    provider: StoredProvider,
    api_key: String,
    sandbox: Option<Sandbox>,
    checkpoint: Option<AgentCheckpoint>,
    plugins: FunctionPlugins,
) {
    let deps = AgentDeps {
        config: handle.config(),
        provider,
        api_key,
        workspace: handle.workspace().clone(),
        sandbox,
        checkpoint,
        handle: handle.clone(),
        plugins,
    };
    tokio::spawn(async move {
        let _ = run_agent_job(deps).await;
    });
}

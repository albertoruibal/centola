use crate::LockExt;

use super::*;

use crate::agent::engine::budget::provider_context_window;
use crate::agent::engine::registry;
use crate::agent::engine::run::RunSession as _;
use crate::agent::engine::sandbox::start_run_sandbox;
use crate::agent::plugins::FunctionPlugins;
use crate::agent::sandbox::Sandbox;
use crate::agent::workspace::{AgentWorkspace, WorkspaceKind};

pub struct ReviewManager {
    jobs: Mutex<HashMap<String, Arc<JobHandle>>>,
    sessions_dir: PathBuf,
}

impl std::fmt::Debug for ReviewManager {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReviewManager")
            .field("sessions_dir", &self.sessions_dir)
            .finish_non_exhaustive()
    }
}

impl ReviewManager {
    pub fn new(sessions_dir: PathBuf) -> Self {
        Self {
            jobs: Mutex::new(HashMap::new()),
            sessions_dir,
        }
    }

    pub fn sessions_dir(&self) -> &Path {
        &self.sessions_dir
    }

    fn live(&self, id: &str) -> Option<Arc<JobHandle>> {
        registry::live(&self.jobs, id)
    }

    fn insert(&self, handle: Arc<JobHandle>) {
        registry::insert(&self.jobs, handle);
    }

    fn handle_for(&self, id: &str) -> Option<Arc<JobHandle>> {
        registry::load_handle(&self.sessions_dir, &self.jobs, id)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start(
        &self,
        repo_path: PathBuf,
        changes: ReviewChanges,
        provider: &StoredProvider,
        api_key: &str,
        rule: Option<ReviewRule>,
        sandbox_config: ReviewSandboxConfig,
        plugins: FunctionPlugins,
        cancel: &CancellationToken,
    ) -> Result<ReviewJob, BackendError> {
        if provider.model.trim().is_empty() {
            return Err(BackendError::InvalidInput(
                "No model set for the active AI provider".to_owned(),
            ));
        }
        self.ensure_head(&repo_path, &changes, cancel).await?;
        let id = self.new_session_id();
        let provider_id = (!provider.id.is_empty()).then(|| provider.id.clone());
        let review_rule = rule.unwrap_or_default();
        let instructions = review_rule.instructions.clone();
        let worktree =
            provision_review_worktree(&repo_path, &changes, &id, &sandbox_config).await?;
        let session = StoredReviewSession {
            id: id.clone(),
            repo_path,
            created_at: now_ms(),
            updated_at: now_ms(),
            changes,
            rule: review_rule,
            provider_id,
            model: (!provider.model.trim().is_empty()).then(|| provider.model.clone()),
            budget: 4096,
            token_drift: 1.0,
            batches: Vec::new(),
            batch_index: 0,
            checkpoint: None,
            worktree: Some(worktree.clone()),
            sandbox: Some(sandbox_config.clone()),
            trace: Vec::new(),
            job: ReviewJob {
                id: id.clone(),
                instructions,
                state: ReviewJobState::Running,
                batch_index: 0,
                batch_total: 1,
                batch_step: 0,
                trace: Vec::new(),
                prompts: Vec::new(),
                llm_duration_ms: 0,
                comments: Vec::new(),
                error: None,
                stalled_batch: None,
                context_usage: Some(git_centola_types::ContextUsage::new(
                    provider_context_window(provider),
                )),
            },
        };
        let sandbox = match start_review_sandbox(&session, &sandbox_config).await {
            Ok(sandbox) => sandbox,
            Err(error) => {
                let _ = worktree.discard().await;
                return Err(error);
            }
        };
        let handle = Arc::new(JobHandle::new(session, self.sessions_dir.clone(), None));
        self.insert(handle.clone());
        handle.persist();
        spawn_run(
            handle,
            provider.clone(),
            api_key.to_owned(),
            sandbox,
            plugins,
        );
        Ok(self.lean_job(&self.handle_for(&id).expect("job")))
    }

    pub fn status(&self, id: &str) -> Option<ReviewJob> {
        self.handle_for(id).map(|handle| self.lean_job(&handle))
    }

    /// The provider chosen when the session started (resolved again on resume).
    pub fn provider_id(&self, id: &str) -> Option<Option<String>> {
        self.handle_for(id)
            .map(|handle| handle.snapshot().provider_id)
    }

    /// The model chosen when the session started (resolved again on resume).
    pub fn model(&self, id: &str) -> Option<Option<String>> {
        self.handle_for(id).map(|handle| handle.snapshot().model)
    }

    pub fn log(&self, id: &str, index: usize) -> Option<ReviewPromptStep> {
        let handle = self.handle_for(id)?;
        handle.prompt(index)
    }

    /// The full input and output of one tool call, loaded on demand when the
    /// user opens it from the model log.
    pub fn trace(&self, id: &str, index: usize) -> Option<ReviewTraceStep> {
        let handle = self.handle_for(id)?;
        handle.trace_step(index)
    }

    /// The complete job, including the model input text and tool-call output
    /// that status updates strip to keep polling cheap. Used to export a log
    /// for outside diagnosis.
    pub fn export(&self, id: &str) -> Option<git_centola_types::ReviewLogExport> {
        self.handle_for(id).map(|handle| {
            handle.with_record(|record| {
                let mut job = lean_job(record);
                job.prompts = record.job.prompts.clone();
                git_centola_types::ReviewLogExport {
                    job,
                    trace: record.trace.clone(),
                }
            })
        })
    }

    pub fn pause(&self, id: &str) -> bool {
        self.live(id).is_some_and(|handle| registry::pause(&handle))
    }

    pub fn cancel(&self, id: &str) -> bool {
        self.live(id)
            .is_some_and(|handle| registry::cancel(&handle, false))
    }

    /// Update the comment prefix used by a persisted or live review. Returns
    /// true when the session was found and its stored rule changed.
    pub fn set_comment_prefix(&self, id: &str, prefix: &str) -> bool {
        let Some(handle) = self.handle_for(id) else {
            return false;
        };
        let changed = {
            let mut record = handle.record.lock_or_recover();
            if record.rule.comment_prefix == prefix {
                false
            } else {
                record.rule.comment_prefix = prefix.to_owned();
                true
            }
        };
        if changed {
            handle.persist();
        }
        changed
    }

    /// Refresh the comment prefix for every live review so comments generated
    /// after Settings is saved use the new value.
    pub fn set_live_comment_prefix(&self, prefix: &str) -> usize {
        let ids: Vec<String> = self.jobs.lock_or_recover().keys().cloned().collect();
        ids.iter()
            .filter(|id| self.set_comment_prefix(id, prefix))
            .count()
    }

    pub async fn resume(
        &self,
        repo_path: &Path,
        id: &str,
        provider: &StoredProvider,
        api_key: &str,
        sandbox_config: ReviewSandboxConfig,
        plugins: FunctionPlugins,
    ) -> Result<ReviewJob, BackendError> {
        let handle = self
            .handle_for(id)
            .ok_or_else(|| BackendError::InvalidInput("Unknown review job".to_owned()))?;
        let session = handle.snapshot();
        if session.repo_path != repo_path {
            return Err(BackendError::InvalidInput(
                "No paused or errored review to resume".to_owned(),
            ));
        }
        if !matches!(
            session.job.state,
            ReviewJobState::Paused | ReviewJobState::Error
        ) {
            return Err(BackendError::InvalidInput(
                "No paused or errored review to resume".to_owned(),
            ));
        }
        let sandbox_config = session
            .sandbox
            .clone()
            .unwrap_or_else(|| sandbox_config.clone());
        let (worktree, provisioned) = ensure_review_worktree(&session, &sandbox_config).await?;
        let sandbox = match start_review_sandbox_with_worktree(
            &session.id,
            &session.repo_path,
            &worktree,
            &sandbox_config,
        )
        .await
        {
            Ok(sandbox) => sandbox,
            Err(error) => {
                if provisioned {
                    let _ = worktree.discard().await;
                }
                return Err(error);
            }
        };
        registry::prepare_resume(&handle, provider);
        {
            let mut record = handle.record.lock_or_recover();
            record.job.stalled_batch = None;
            record.worktree = Some(worktree);
            record.sandbox = Some(sandbox_config);
        }
        handle.persist();
        spawn_run(
            handle.clone(),
            provider.clone(),
            api_key.to_owned(),
            sandbox,
            plugins,
        );
        Ok(self.lean_job(&handle))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn resume_at_step(
        &self,
        repo_path: &Path,
        id: &str,
        index: usize,
        provider: &StoredProvider,
        api_key: &str,
        sandbox_config: ReviewSandboxConfig,
        plugins: FunctionPlugins,
    ) -> Result<ReviewJob, BackendError> {
        let handle = self
            .handle_for(id)
            .ok_or_else(|| BackendError::InvalidInput("Unknown review job".to_owned()))?;
        let session = handle.snapshot();
        if session.repo_path != repo_path {
            return Err(BackendError::InvalidInput("Unknown review job".to_owned()));
        }
        if session.job.state == ReviewJobState::Running {
            return Err(BackendError::Conflict(
                "Cannot resume from that step — the review is running, or the step log is unavailable"
                    .to_owned(),
            ));
        }
        let prompt = session.job.prompts.get(index).cloned().ok_or_else(|| {
            BackendError::Conflict(
                "Cannot resume from that step — the review is running, or the step log is unavailable"
                    .to_owned(),
            )
        })?;
        let messages = messages_from_prompt(&prompt.text).ok_or_else(|| {
            BackendError::Conflict(
                "Cannot resume from that step — the review is running, or the step log is unavailable"
                    .to_owned(),
            )
        })?;
        let sandbox_config = session
            .sandbox
            .clone()
            .unwrap_or_else(|| sandbox_config.clone());
        let (worktree, provisioned) = ensure_review_worktree(&session, &sandbox_config).await?;
        let sandbox = match start_review_sandbox_with_worktree(
            &session.id,
            &session.repo_path,
            &worktree,
            &sandbox_config,
        )
        .await
        {
            Ok(sandbox) => sandbox,
            Err(error) => {
                if provisioned {
                    let _ = worktree.discard().await;
                }
                return Err(error);
            }
        };
        let batch = prompt.batch_index as usize;
        let step = prompt.step as usize;
        {
            let mut record = handle.record.lock_or_recover();
            record
                .job
                .prompts
                .retain(|item| !(item.batch_index as usize == batch && item.step as usize >= step));
            record
                .trace
                .retain(|item| !(item.batch_index as usize == batch && item.step as usize >= step));
            record.checkpoint = Some(BatchCheckpoint::new(
                batch.saturating_sub(1),
                messages,
                step,
            ));
            record.job.state = ReviewJobState::Running;
            record.job.error = None;
            record.job.stalled_batch = None;
            record.job.batch_index = batch as u32;
            record.job.batch_step = step as u32;
            record.worktree = Some(worktree);
            record.sandbox = Some(sandbox_config);
            record.set_context_window(provider_context_window(provider));
        }
        handle.control.bump_generation();
        handle.control.reset_for_resume();
        handle.persist();
        spawn_run(
            handle.clone(),
            provider.clone(),
            api_key.to_owned(),
            sandbox,
            plugins,
        );
        Ok(self.lean_job(&handle))
    }

    pub fn list_sessions(&self, repo_path: &Path) -> Vec<ReviewSession> {
        registry::sessions_for_repo(&self.sessions_dir, &self.jobs, repo_path)
            .iter()
            .map(public_session)
            .collect()
    }

    /// Build unified saved-session rows for the review harness.
    pub fn summaries_for_repo(&self, repo_path: &Path) -> Vec<git_centola_types::SessionSummary> {
        registry::summaries_for_repo(&self.sessions_dir, &self.jobs, repo_path)
    }

    pub fn load_session(&self, repo_path: &Path, id: &str) -> Option<ReviewSessionView> {
        let handle = self.handle_for(id)?;
        let session = handle.snapshot();
        if session.repo_path != repo_path {
            return None;
        }
        Some(ReviewSessionView {
            session: public_session(&session),
            changes: session.changes.clone(),
            job: lean_job(&session),
        })
    }

    pub fn save_comments(&self, repo_path: &Path, id: &str, comments: &[ReviewComment]) -> bool {
        let Some(handle) = self.handle_for(id) else {
            return false;
        };
        {
            let mut record = handle.record.lock_or_recover();
            if record.repo_path != repo_path {
                return false;
            }
            let incoming: HashMap<&str, &ReviewComment> = comments
                .iter()
                .map(|comment| (comment.id.as_str(), comment))
                .collect();
            for comment in &mut record.job.comments {
                if let Some(next) = incoming.get(comment.id.as_str()) {
                    merge_comment(comment, next);
                }
            }
            record.updated_at = now_ms();
        }
        handle.persist();
        true
    }

    pub async fn delete(&self, repo_path: &Path, id: &str) -> bool {
        registry::delete_session(&self.sessions_dir, &self.jobs, repo_path, id).await
    }

    pub fn repo_of(&self, id: &str) -> Option<PathBuf> {
        registry::repo_of(&self.sessions_dir, &self.jobs, id)
    }

    /// Whether a review for `repo_path` is still running.
    pub fn has_active_for_repo(&self, repo_path: &Path) -> bool {
        registry::has_running_for_repo(&self.jobs, repo_path)
    }

    /// Stop and forget every live review for `repo_path`.
    pub fn close_for_repo(&self, repo_path: &Path) -> usize {
        registry::close_for_repo(&self.jobs, repo_path)
    }

    pub fn shutdown(&self) {
        registry::shutdown(&self.jobs);
    }

    fn lean_job(&self, handle: &Arc<JobHandle>) -> ReviewJob {
        let record = handle.record.lock_or_recover();
        lean_job(&record)
    }

    fn new_session_id(&self) -> String {
        registry::new_session_id(&self.sessions_dir, &self.jobs, "rev")
    }

    async fn ensure_head(
        &self,
        repo_path: &Path,
        changes: &ReviewChanges,
        cancel: &CancellationToken,
    ) -> Result<(), BackendError> {
        let head = changes.diff_refs.head_sha.trim();
        let available = !head.is_empty()
            && crate::forge_client::has_commit(repo_path, head, cancel)
                .await
                .unwrap_or(false);
        if available {
            return Ok(());
        }
        Err(super::missing_head_error(changes))
    }
}

async fn provision_review_worktree(
    repo_path: &Path,
    changes: &ReviewChanges,
    id: &str,
    config: &ReviewSandboxConfig,
) -> Result<AgentWorkspace, BackendError> {
    let head = changes.diff_refs.head_sha.trim();
    if head.is_empty() {
        return Err(BackendError::InvalidInput(
            "The reviewed head commit is missing".to_owned(),
        ));
    }
    AgentWorkspace::provision_kind(
        repo_path,
        head,
        id,
        config.worktree_root(),
        WorkspaceKind::Reviewer,
    )
    .await
}

async fn ensure_review_worktree(
    session: &StoredReviewSession,
    config: &ReviewSandboxConfig,
) -> Result<(AgentWorkspace, bool), BackendError> {
    if let Some(worktree) = &session.worktree
        && worktree.root.is_dir()
    {
        return Ok((worktree.clone(), false));
    }
    let worktree =
        provision_review_worktree(&session.repo_path, &session.changes, &session.id, config)
            .await?;
    Ok((worktree, true))
}

async fn start_review_sandbox(
    session: &StoredReviewSession,
    config: &ReviewSandboxConfig,
) -> Result<Option<Sandbox>, BackendError> {
    let worktree = session.worktree.as_ref().ok_or_else(|| {
        BackendError::InvalidInput(
            "the review worktree is missing; resume to recreate it".to_owned(),
        )
    })?;
    start_review_sandbox_with_worktree(&session.id, &session.repo_path, worktree, config).await
}

async fn start_review_sandbox_with_worktree(
    id: &str,
    repo_path: &Path,
    worktree: &AgentWorkspace,
    config: &ReviewSandboxConfig,
) -> Result<Option<Sandbox>, BackendError> {
    start_run_sandbox(id, repo_path, worktree, config).await
}

pub(super) fn spawn_run(
    handle: Arc<JobHandle>,
    provider: StoredProvider,
    api_key: String,
    sandbox: Option<Sandbox>,
    plugins: FunctionPlugins,
) {
    crate::agent::engine::run::spawn_run(
        handle,
        provider,
        api_key,
        sandbox,
        move |handle, provider, api_key, token, generation, sandbox| {
            let plugins = plugins.clone();
            async move {
                run_review(
                    handle, provider, api_key, token, generation, sandbox, plugins,
                )
                .await
            }
        },
    );
}

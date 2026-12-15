use std::fs;

use super::*;

use crate::agent::sandbox::{Sandbox, build_image};
use crate::agent::workspace::{AgentWorkspace, WorkspaceKind};

pub struct ReviewManager {
    jobs: Mutex<HashMap<String, Arc<JobHandle>>>,
    sessions_dir: PathBuf,
    summaries: SummaryCache,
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
            summaries: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn sessions_dir(&self) -> &Path {
        &self.sessions_dir
    }

    fn live(&self, id: &str) -> Option<Arc<JobHandle>> {
        self.jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(id)
            .cloned()
    }

    fn insert(&self, handle: Arc<JobHandle>) {
        let id = handle.snapshot().id;
        let mut jobs = self
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        jobs.insert(id, handle);
        if jobs.len() > MAX_LIVE_JOBS {
            let removable = jobs.iter().find_map(|(key, value)| {
                let state = value.snapshot().job.state;
                (!matches!(state, ReviewJobState::Running | ReviewJobState::Paused))
                    .then(|| key.clone())
            });
            if let Some(key) = removable {
                jobs.remove(&key);
            }
        }
    }

    fn handle_for(&self, id: &str) -> Option<Arc<JobHandle>> {
        if let Some(handle) = self.live(id) {
            return Some(handle);
        }
        let stored = read(&self.sessions_dir, id)?;
        let mut session = from_stored_session(&stored)?;
        let journal = load_prompt_journal(&self.sessions_dir, id);
        if let Some((prompts, _)) = &journal {
            session.job.prompts = prompts.clone();
        }
        let summary = public_session(&session);
        self.summaries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id.to_owned(), (session.repo_path.clone(), summary));
        let handle = Arc::new(JobHandle::new(
            session,
            self.sessions_dir.clone(),
            Arc::clone(&self.summaries),
            journal,
        ));
        self.insert(handle.clone());
        Some(handle)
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
            budget: 4096,
            token_drift: 1.0,
            batches: Vec::new(),
            batch_index: 0,
            checkpoint: None,
            worktree: Some(worktree.clone()),
            sandbox: Some(sandbox_config.clone()),
            job: ReviewJob {
                id: id.clone(),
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
            },
        };
        let sandbox = match start_review_sandbox(&session, &sandbox_config).await {
            Ok(sandbox) => sandbox,
            Err(error) => {
                let _ = worktree.discard().await;
                return Err(error);
            }
        };
        let handle = Arc::new(JobHandle::new(
            session,
            self.sessions_dir.clone(),
            Arc::clone(&self.summaries),
            None,
        ));
        self.insert(handle.clone());
        handle.persist();
        spawn_run(handle, provider.clone(), api_key.to_owned(), sandbox);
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

    pub fn log(&self, id: &str, index: usize) -> Option<ReviewPromptStep> {
        let handle = self.handle_for(id)?;
        handle.prompt(index)
    }

    /// The complete job, including the model input text that status updates
    /// strip to keep polling cheap. Used to export a log for outside diagnosis.
    pub fn export(&self, id: &str) -> Option<ReviewJob> {
        self.handle_for(id)
            .map(|handle| handle.with_record(|record| record.job.clone()))
    }

    pub fn pause(&self, id: &str) -> bool {
        let Some(handle) = self.live(id) else {
            return false;
        };
        if !handle.running() {
            return false;
        }
        handle.bump_generation();
        {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record.job.state = ReviewJobState::Paused;
        }
        handle.stop(false);
        handle.persist();
        true
    }

    pub fn cancel(&self, id: &str) -> bool {
        let Some(handle) = self.live(id) else {
            return false;
        };
        if !handle.running() {
            return false;
        }
        handle.bump_generation();
        {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record.job.state = ReviewJobState::Cancelled;
            record.checkpoint = None;
        }
        handle.stop(true);
        handle.persist();
        true
    }

    /// Update the comment prefix used by a persisted or live review. Returns
    /// true when the session was found and its stored rule changed.
    pub fn set_comment_prefix(&self, id: &str, prefix: &str) -> bool {
        let Some(handle) = self.handle_for(id) else {
            return false;
        };
        let changed = {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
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
        let ids: Vec<String> = self
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect();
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
        handle.bump_generation();
        handle.paused.store(false, Ordering::SeqCst);
        handle.cancelled.store(false, Ordering::SeqCst);
        handle.replace_token();
        {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record.job.state = ReviewJobState::Running;
            record.job.error = None;
            record.job.stalled_batch = None;
            record.worktree = Some(worktree);
            record.sandbox = Some(sandbox_config);
            if record.provider_id.is_none() && !provider.id.is_empty() {
                record.provider_id = Some(provider.id.clone());
            }
        }
        handle.persist();
        spawn_run(
            handle.clone(),
            provider.clone(),
            api_key.to_owned(),
            sandbox,
        );
        Ok(self.lean_job(&handle))
    }

    pub async fn resume_at_step(
        &self,
        repo_path: &Path,
        id: &str,
        index: usize,
        provider: &StoredProvider,
        api_key: &str,
        sandbox_config: ReviewSandboxConfig,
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
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record
                .job
                .prompts
                .retain(|item| !(item.batch_index as usize == batch && item.step as usize > step));
            record
                .job
                .trace
                .retain(|item| !(item.batch_index as usize == batch && item.step as usize > step));
            record.checkpoint = Some(BatchCheckpoint {
                batch_index: batch.saturating_sub(1),
                messages,
                step,
            });
            record.job.state = ReviewJobState::Running;
            record.job.error = None;
            record.job.stalled_batch = None;
            record.job.batch_index = batch as u32;
            record.job.batch_step = step as u32;
            record.worktree = Some(worktree);
            record.sandbox = Some(sandbox_config);
        }
        handle.bump_generation();
        handle.paused.store(false, Ordering::SeqCst);
        handle.cancelled.store(false, Ordering::SeqCst);
        handle.replace_token();
        handle.persist();
        spawn_run(
            handle.clone(),
            provider.clone(),
            api_key.to_owned(),
            sandbox,
        );
        Ok(self.lean_job(&handle))
    }

    pub fn list_sessions(&self, repo_path: &Path) -> Vec<ReviewSession> {
        let mut sessions: Vec<ReviewSession> = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.sessions_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let Some(id) = name.strip_suffix(".json") else {
                    continue;
                };
                let cached = self
                    .summaries
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(id)
                    .cloned();
                if let Some((cached_repo, session)) = cached {
                    if cached_repo == repo_path {
                        sessions.push(session);
                    }
                    continue;
                }
                let Some(stored) = read(&self.sessions_dir, id) else {
                    continue;
                };
                let Some(stored_session) = from_stored_session(&stored) else {
                    continue;
                };
                let summary = public_session(&stored_session);
                self.summaries
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(
                        id.to_owned(),
                        (stored_session.repo_path.clone(), summary.clone()),
                    );
                if stored_session.repo_path == repo_path {
                    sessions.push(summary);
                }
            }
        }
        let known: HashSet<String> = sessions.iter().map(|session| session.id.clone()).collect();
        let live: Vec<ReviewSession> = self
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .filter_map(|handle| {
                let (repo, session) = handle.summary();
                (repo == repo_path && !known.contains(&session.id)).then_some(session)
            })
            .collect();
        sessions.extend(live);
        sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
        sessions
    }

    /// Build unified saved-session rows for the review harness.
    pub fn summaries_for_repo(&self, repo_path: &Path) -> Vec<git_centola_types::SessionSummary> {
        self.list_sessions(repo_path)
            .into_iter()
            .map(|session| git_centola_types::SessionSummary {
                id: session.id.clone(),
                kind: git_centola_types::SessionKind::Reviewer,
                title: session.title.clone(),
                state: review_session_state(session.state),
                updated_at: session.updated_at,
                review: Some(session),
                coder: None,
            })
            .collect()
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
            job: lean_job(session.job),
        })
    }

    pub fn save_comments(&self, repo_path: &Path, id: &str, comments: &[ReviewComment]) -> bool {
        let Some(handle) = self.handle_for(id) else {
            return false;
        };
        {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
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
        if let Some(handle) = self.live(id) {
            let session = handle.snapshot();
            if session.repo_path != repo_path || session.job.state == ReviewJobState::Running {
                return false;
            }
            let deleted = crate::agent::sessions::delete(&self.sessions_dir, id);
            if deleted {
                self.jobs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(id);
                self.summaries
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(id);
                if let Some(worktree) = session.worktree {
                    let _ = worktree.discard().await;
                }
            }
            return deleted;
        }
        let stored = crate::agent::sessions::read(&self.sessions_dir, id);
        let worktree = stored
            .as_ref()
            .filter(|session| session.repo_path == repo_path)
            .and_then(from_stored_session)
            .and_then(|session| session.worktree);
        let deleted = stored.is_some_and(|session| {
            session.repo_path == repo_path && crate::agent::sessions::delete(&self.sessions_dir, id)
        });
        if deleted {
            self.summaries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(id);
            if let Some(worktree) = worktree {
                let _ = worktree.discard().await;
            }
        }
        deleted
    }

    pub fn repo_of(&self, id: &str) -> Option<PathBuf> {
        if let Some(handle) = self.live(id) {
            return Some(handle.snapshot().repo_path);
        }
        review_job_repo(&self.sessions_dir, id)
    }

    pub fn shutdown(&self) {
        for handle in self
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
        {
            handle.token().cancel();
        }
    }

    fn lean_job(&self, handle: &Arc<JobHandle>) -> ReviewJob {
        let record = handle
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        lean_job_ref(&record.job)
    }

    fn new_session_id(&self) -> String {
        for index in 1.. {
            let id = format!("rev{:x}{:x}", now_ms(), index);
            if read(&self.sessions_dir, &id).is_none()
                && !self
                    .jobs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .contains_key(&id)
            {
                return id;
            }
        }
        unreachable!("session id space exhausted")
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
        let target = if let Some(commit) = &changes.commit {
            format!("commit {}", commit.short_hash)
        } else if let Some(compare) = &changes.compare {
            format!("comparison head {}", compare.head_ref)
        } else {
            format!("{} head commit", crate::forge::forge_label(changes.forge).0)
        };
        let action = if changes.commit.is_some() {
            "start the review again from the commit."
        } else if changes.compare.is_some() {
            "run the comparison again after the ref is available locally."
        } else {
            "use \"Checkout branch\" to fetch it, then start the review again."
        };
        Err(BackendError::InvalidInput(format!(
            "The {target} is not available locally — {action}"
        )))
    }
}

fn review_session_state(state: ReviewJobState) -> git_centola_types::SessionState {
    match state {
        ReviewJobState::Running => git_centola_types::SessionState::Running,
        ReviewJobState::Paused => git_centola_types::SessionState::Paused,
        ReviewJobState::Done => git_centola_types::SessionState::Done,
        ReviewJobState::Error => git_centola_types::SessionState::Error,
        ReviewJobState::Cancelled => git_centola_types::SessionState::Cancelled,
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
    if !config.enabled {
        return Ok(None);
    }
    let image = build_image(config.runtime, &config.dockerfile).await?;
    let git_dir = repo_path.join(".git");
    Sandbox::start(
        config.runtime,
        id,
        &worktree.root,
        &git_dir,
        &image,
        config.mount_git,
        config.network_allowed,
    )
    .await
    .map(Some)
}

pub(super) fn spawn_run(
    handle: Arc<JobHandle>,
    provider: StoredProvider,
    api_key: String,
    sandbox: Option<Sandbox>,
) {
    let token = handle.token();
    let generation = handle.generation();
    tokio::spawn(async move {
        if let Err(error) = run_review(
            handle.clone(),
            provider,
            api_key,
            token,
            generation,
            sandbox,
        )
        .await
        {
            finish_with_error(&handle, error, generation);
        }
    });
}

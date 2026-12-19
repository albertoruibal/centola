use super::*;
use std::fs;

use crate::LockExt;

use crate::agent::model_log::load_prompt_journal;
use crate::agent::sandbox::build_image;
use crate::agent::sessions::{self, now_ms, read};
use crate::agent::workspace::AgentWorkspace;

pub struct AuditManager {
    jobs: Mutex<HashMap<String, Arc<JobHandle>>>,
    sessions_dir: PathBuf,
}

impl std::fmt::Debug for AuditManager {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuditManager")
            .field("sessions_dir", &self.sessions_dir)
            .finish_non_exhaustive()
    }
}

impl AuditManager {
    pub fn new(sessions_dir: PathBuf) -> Self {
        Self {
            jobs: Mutex::new(HashMap::new()),
            sessions_dir,
        }
    }

    /// Reload persisted audit sessions after a backend restart.
    pub fn restore(&self) -> Result<(), BackendError> {
        let Ok(entries) = fs::read_dir(&self.sessions_dir) else {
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
            let Some(stored) = read(&self.sessions_dir, id) else {
                continue;
            };
            if stored.kind() != Some(git_centola_types::SessionKind::Auditor) {
                continue;
            }
            let Some(mut session) = from_stored_session(&stored) else {
                continue;
            };
            if matches!(session.job.state, AuditJobState::Running) {
                session.job.state = AuditJobState::Paused;
                session.job.error = None;
            }
            let journal = load_prompt_journal(&self.sessions_dir, id);
            if let Some((prompts, _)) = &journal {
                session.job.prompts = prompts.clone();
            }
            let handle = Arc::new(JobHandle::new(session, self.sessions_dir.clone(), journal));
            self.jobs.lock_or_recover().insert(id.to_owned(), handle);
        }
        Ok(())
    }

    fn live(&self, id: &str) -> Option<Arc<JobHandle>> {
        self.jobs.lock_or_recover().get(id).cloned()
    }

    fn handle_for(&self, id: &str) -> Option<Arc<JobHandle>> {
        if let Some(handle) = self.live(id) {
            return Some(handle);
        }
        let stored = read(&self.sessions_dir, id)?;
        if stored.kind() != Some(git_centola_types::SessionKind::Auditor) {
            return None;
        }
        let mut session = from_stored_session(&stored)?;
        let journal = load_prompt_journal(&self.sessions_dir, id);
        if let Some((prompts, _)) = &journal {
            session.job.prompts = prompts.clone();
        }
        let handle = Arc::new(JobHandle::new(session, self.sessions_dir.clone(), journal));
        self.jobs
            .lock_or_recover()
            .insert(id.to_owned(), handle.clone());
        Some(handle)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start(
        &self,
        repo_path: PathBuf,
        scope: AuditScope,
        target: AuditTarget,
        provider: &StoredProvider,
        api_key: &str,
        rule: Option<AuditRule>,
        sandbox_config: crate::agent::engine::RunSandboxConfig,
        cancel: &CancellationToken,
    ) -> Result<AuditJob, BackendError> {
        if provider.model.trim().is_empty() {
            return Err(BackendError::InvalidInput(
                "No model set for the active AI provider".to_owned(),
            ));
        }
        let id = self.new_session_id();
        let rule = rule.unwrap_or_default();
        let instructions = rule.instructions.clone();
        let worktree = AgentWorkspace::provision_kind(
            &repo_path,
            &target.head_sha,
            &id,
            sandbox_config.worktree_root(),
            WorkspaceKind::Auditor,
        )
        .await?;
        let batches = build_batches(&worktree, target.changes.as_ref(), &rule, cancel).await?;
        let session = StoredAuditSession {
            id: id.clone(),
            repo_path,
            created_at: now_ms(),
            updated_at: now_ms(),
            scope: scope.clone(),
            head_sha: target.head_sha.clone(),
            changes: target.changes,
            rule,
            provider_id: (!provider.id.is_empty()).then(|| provider.id.clone()),
            batches,
            batch_index: 0,
            checkpoint: None,
            worktree: Some(worktree.clone()),
            sandbox: Some(sandbox_config.clone()),
            job: AuditJob {
                id: id.clone(),
                instructions,
                scope,
                state: AuditJobState::Running,
                batch_index: 0,
                batch_total: session_batch_total(&worktree),
                batch_step: 0,
                trace: Vec::new(),
                prompts: Vec::new(),
                findings: Vec::new(),
                llm_duration_ms: 0,
                error: None,
                stalled_batch: None,
            },
        };
        let mut session = session;
        session.job.batch_total = session.batches.len().max(1) as u32;
        let sandbox = match start_sandbox(&session, &worktree, &sandbox_config).await {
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
            handle.clone(),
            provider.clone(),
            api_key.to_owned(),
            sandbox,
        );
        Ok(lean_job(&handle.snapshot().job))
    }

    fn insert(&self, handle: Arc<JobHandle>) {
        let id = handle.snapshot().id;
        let mut jobs = self.jobs.lock_or_recover();
        jobs.insert(id, handle);
        if jobs.len() > MAX_LIVE_JOBS {
            let removable = jobs.iter().find_map(|(key, value)| {
                let state = value.snapshot().job.state;
                (!matches!(state, AuditJobState::Running | AuditJobState::Paused))
                    .then(|| key.clone())
            });
            if let Some(key) = removable {
                jobs.remove(&key);
            }
        }
    }

    pub fn status(&self, id: &str) -> Option<AuditJob> {
        self.handle_for(id)
            .map(|handle| lean_job(&handle.snapshot().job))
    }

    pub fn provider_id(&self, id: &str) -> Option<Option<String>> {
        self.handle_for(id)
            .map(|handle| handle.with_record(|record| record.provider_id.clone()))
    }

    pub fn log(&self, id: &str, index: usize) -> Option<ReviewPromptStep> {
        self.handle_for(id)?.prompt(index)
    }

    pub fn export(&self, id: &str) -> Option<StoredAuditSession> {
        self.handle_for(id).map(|handle| handle.snapshot())
    }

    pub fn pause(&self, id: &str) -> bool {
        let Some(handle) = self.live(id) else {
            return false;
        };
        if handle.snapshot().job.state != AuditJobState::Running {
            return false;
        }
        handle.control.stop(false);
        {
            let mut record = handle.record.lock_or_recover();
            record.job.state = AuditJobState::Paused;
        }
        handle.persist();
        true
    }

    pub fn cancel(&self, id: &str) -> bool {
        let Some(handle) = self.live(id) else {
            return false;
        };
        if !matches!(
            handle.snapshot().job.state,
            AuditJobState::Running | AuditJobState::Paused
        ) {
            return false;
        }
        handle.control.stop(true);
        {
            let mut record = handle.record.lock_or_recover();
            record.job.state = AuditJobState::Cancelled;
            record.checkpoint = None;
        }
        handle.persist();
        true
    }

    pub async fn resume(
        &self,
        repo_path: &Path,
        id: &str,
        provider: &StoredProvider,
        api_key: &str,
        sandbox_config: crate::agent::engine::RunSandboxConfig,
    ) -> Result<AuditJob, BackendError> {
        let handle = self
            .handle_for(id)
            .ok_or_else(|| BackendError::InvalidInput("Unknown audit job".to_owned()))?;
        let session = handle.snapshot();
        if session.repo_path != repo_path {
            return Err(BackendError::InvalidInput("Unknown audit job".to_owned()));
        }
        if !matches!(
            session.job.state,
            AuditJobState::Paused | AuditJobState::Error
        ) {
            return Err(BackendError::InvalidInput(
                "No paused or errored audit to resume".to_owned(),
            ));
        }
        let config = session.sandbox.clone().unwrap_or(sandbox_config);
        let (worktree, provisioned) = if let Some(worktree) = &session.worktree
            && worktree.root.is_dir()
        {
            (worktree.clone(), false)
        } else {
            (
                AgentWorkspace::provision_kind(
                    repo_path,
                    &session.head_sha,
                    id,
                    config.worktree_root(),
                    WorkspaceKind::Auditor,
                )
                .await?,
                true,
            )
        };
        let sandbox = match start_sandbox(&session, &worktree, &config).await {
            Ok(sandbox) => sandbox,
            Err(error) => {
                if provisioned {
                    let _ = worktree.discard().await;
                }
                return Err(error);
            }
        };
        handle.control.reset_for_resume();
        handle.control.bump_generation();
        {
            let mut record = handle.record.lock_or_recover();
            record.job.state = AuditJobState::Running;
            record.job.error = None;
            record.job.stalled_batch = None;
            record.worktree = Some(worktree);
            record.sandbox = Some(config);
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
        Ok(lean_job(&handle.snapshot().job))
    }

    pub fn list_sessions(&self, repo_path: &Path) -> Vec<AuditSession> {
        let mut sessions = Vec::new();
        let mut seen = HashSet::new();
        if let Ok(entries) = fs::read_dir(&self.sessions_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let Some(id) = name.strip_suffix(".json") else {
                    continue;
                };
                let Some(stored) = read(&self.sessions_dir, id) else {
                    continue;
                };
                if stored.kind() != Some(git_centola_types::SessionKind::Auditor) {
                    continue;
                }
                let Some(session) = from_stored_session(&stored) else {
                    continue;
                };
                if session.repo_path == repo_path {
                    seen.insert(session.id.clone());
                    sessions.push(public_session(&session));
                }
            }
        }
        for handle in self.jobs.lock_or_recover().values() {
            let session = handle.snapshot();
            if session.repo_path == repo_path && seen.insert(session.id.clone()) {
                sessions.push(public_session(&session));
            }
        }
        sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
        sessions
    }

    pub fn summaries_for_repo(&self, repo_path: &Path) -> Vec<git_centola_types::SessionSummary> {
        let mut out = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.sessions_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let Some(id) = name.strip_suffix(".json") else {
                    continue;
                };
                let Some(stored) = read(&self.sessions_dir, id) else {
                    continue;
                };
                if stored.kind() != Some(git_centola_types::SessionKind::Auditor) {
                    continue;
                }
                let Some(session) = from_stored_session(&stored) else {
                    continue;
                };
                if session.repo_path == repo_path {
                    out.push(summary_from_session(&session));
                }
            }
        }
        let known: HashSet<String> = out.iter().map(|summary| summary.id.clone()).collect();
        for handle in self.jobs.lock_or_recover().values() {
            let session = handle.snapshot();
            if session.repo_path == repo_path && !known.contains(&session.id) {
                out.push(summary_from_session(&session));
            }
        }
        out.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
        out
    }

    pub fn load_session(&self, repo_path: &Path, id: &str) -> Option<AuditSessionView> {
        let handle = self.handle_for(id)?;
        let session = handle.snapshot();
        if session.repo_path != repo_path {
            return None;
        }
        Some(AuditSessionView {
            session: public_session(&session),
            job: lean_job(&session.job),
        })
    }

    pub async fn delete(&self, repo_path: &Path, id: &str) -> bool {
        if let Some(handle) = self.live(id) {
            let session = handle.snapshot();
            if session.repo_path != repo_path || session.job.state == AuditJobState::Running {
                return false;
            }
            let deleted = sessions::delete(&self.sessions_dir, id);
            if deleted {
                self.jobs.lock_or_recover().remove(id);
                if let Some(worktree) = session.worktree {
                    let _ = worktree.discard().await;
                }
            }
            return deleted;
        }
        let stored = read(&self.sessions_dir, id);
        let worktree = stored
            .as_ref()
            .filter(|session| session.repo_path == repo_path)
            .and_then(from_stored_session)
            .and_then(|session| session.worktree);
        let deleted = stored.is_some_and(|session| {
            session.repo_path == repo_path
                && session.kind() == Some(git_centola_types::SessionKind::Auditor)
                && sessions::delete(&self.sessions_dir, id)
        });
        if deleted && let Some(worktree) = worktree {
            let _ = worktree.discard().await;
        }
        deleted
    }

    pub fn repo_of(&self, id: &str) -> Option<PathBuf> {
        self.handle_for(id)
            .map(|handle| handle.with_record(|record| record.repo_path.clone()))
    }

    pub fn export_report(
        &self,
        id: &str,
        format: AuditReportFormat,
    ) -> Result<String, BackendError> {
        let handle = self
            .handle_for(id)
            .ok_or_else(|| BackendError::InvalidInput("Unknown audit job".to_owned()))?;
        export_report(&handle.snapshot(), format)
    }

    pub fn shutdown(&self) {
        for handle in self.jobs.lock_or_recover().values() {
            handle.control.token().cancel();
        }
    }

    fn new_session_id(&self) -> String {
        for index in 1.. {
            let id = format!("aud{:x}{:x}", now_ms(), index);
            if read(&self.sessions_dir, &id).is_none()
                && !self.jobs.lock_or_recover().contains_key(&id)
            {
                return id;
            }
        }
        unreachable!("audit session id space exhausted")
    }
}

fn summary_from_session(session: &StoredAuditSession) -> git_centola_types::SessionSummary {
    git_centola_types::SessionSummary {
        id: session.id.clone(),
        kind: git_centola_types::SessionKind::Auditor,
        title: session.title(),
        state: audit_session_state(session.job.state),
        updated_at: session.updated_at,
        review: None,
        coder: None,
        auditor: Some(lean_job(&session.job)),
    }
}

fn session_batch_total(_worktree: &AgentWorkspace) -> u32 {
    1
}

fn audit_session_state(state: AuditJobState) -> git_centola_types::SessionState {
    match state {
        AuditJobState::Running => git_centola_types::SessionState::Running,
        AuditJobState::Paused => git_centola_types::SessionState::Paused,
        AuditJobState::Done => git_centola_types::SessionState::Done,
        AuditJobState::Error => git_centola_types::SessionState::Error,
        AuditJobState::Cancelled => git_centola_types::SessionState::Cancelled,
    }
}

async fn build_batches(
    worktree: &AgentWorkspace,
    changes: Option<&ReviewChanges>,
    rule: &AuditRule,
    cancel: &CancellationToken,
) -> Result<Vec<Vec<String>>, BackendError> {
    let mut files: Vec<(String, usize)> = Vec::new();
    if let Some(changes) = changes {
        for file in &changes.files {
            let path = if file.new_path.is_empty() {
                &file.old_path
            } else {
                &file.new_path
            };
            if path.is_empty() || matches_any_glob(path, &rule.ignore_globs) {
                continue;
            }
            let cost = ((file.diff.len() + path.len()) as f64 / 3.5).ceil() as usize + 16;
            files.push((path.clone(), cost));
        }
    } else {
        let output = crate::exec::run_git_checked(
            &worktree.root,
            &["ls-files".to_owned(), "-z".to_owned()],
            cancel,
        )
        .await?;
        for path in output.stdout.split('\0').filter(|value| !value.is_empty()) {
            if matches_any_glob(path, &rule.ignore_globs) {
                continue;
            }
            let size = std::fs::metadata(worktree.root.join(path))
                .map(|metadata| metadata.len() as usize)
                .unwrap_or(0);
            files.push((path.to_owned(), (size / 4).max(16)));
        }
    }
    if files.is_empty() {
        return Ok(vec![Vec::new()]);
    }
    let mut batches = Vec::new();
    let mut current = Vec::new();
    let mut tokens = 0usize;
    for (path, cost) in files {
        if !current.is_empty()
            && (current.len() >= AUDIT_BATCH_FILES || tokens + cost > AUDIT_BATCH_TOKENS)
        {
            batches.push(std::mem::take(&mut current));
            tokens = 0;
        }
        current.push(path);
        tokens += cost;
    }
    if !current.is_empty() {
        batches.push(current);
    }
    if batches.is_empty() {
        batches.push(Vec::new());
    }
    Ok(batches)
}

async fn start_sandbox(
    session: &StoredAuditSession,
    worktree: &AgentWorkspace,
    config: &crate::agent::engine::RunSandboxConfig,
) -> Result<Option<Sandbox>, BackendError> {
    if !config.enabled {
        return Ok(None);
    }
    let image = build_image(config.runtime, &config.dockerfile).await?;
    let git_dir = session.repo_path.join(".git");
    Sandbox::start(
        config.runtime,
        &session.id,
        &worktree.root,
        &git_dir,
        &image,
        config.network_allowed,
    )
    .await
    .map(Some)
}

fn spawn_run(
    handle: Arc<JobHandle>,
    provider: StoredProvider,
    api_key: String,
    sandbox: Option<Sandbox>,
) {
    let token = handle.token();
    let generation = handle.generation();
    tokio::spawn(async move {
        if let Err(error) = run_audit(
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

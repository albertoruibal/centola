use super::*;
use crate::LockExt;

use crate::agent::engine::budget::{BATCH_BUDGET_FRACTION, provider_context_window};
use crate::agent::engine::registry;
use crate::agent::engine::sandbox::start_run_sandbox;
use crate::agent::plugins::FunctionPlugins;
use crate::agent::sandbox::Sandbox;
use crate::agent::sessions::now_ms;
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
        registry::restore(&self.sessions_dir, &self.jobs)
    }

    fn live(&self, id: &str) -> Option<Arc<JobHandle>> {
        registry::live(&self.jobs, id)
    }

    fn handle_for(&self, id: &str) -> Option<Arc<JobHandle>> {
        registry::load_handle(&self.sessions_dir, &self.jobs, id)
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
        plugins: FunctionPlugins,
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
        let budget = configured_budget(provider, &plugins);
        let batch_budget = ((budget as f64) * BATCH_BUDGET_FRACTION).floor() as usize;
        let batches = match build_batches(
            &worktree,
            target.changes.as_ref(),
            &rule.ignore_globs,
            cancel,
            batch_budget,
            rule.batch_by_file,
        )
        .await
        {
            Ok(batches) => batches,
            Err(error) => {
                let _ = worktree.discard().await;
                return Err(error);
            }
        };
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
            model: (!provider.model.trim().is_empty()).then(|| provider.model.clone()),
            budget,
            token_drift: 1.0,
            batches,
            batch_index: 0,
            checkpoint: None,
            worktree: Some(worktree.clone()),
            sandbox: Some(sandbox_config.clone()),
            trace: Vec::new(),
            job: AuditJob {
                id: id.clone(),
                instructions,
                scope,
                state: AuditJobState::Running,
                batch_index: 0,
                batch_total: 1,
                batch_step: 0,
                trace: Vec::new(),
                prompts: Vec::new(),
                findings: Vec::new(),
                llm_duration_ms: 0,
                error: None,
                stalled_batch: None,
                context_usage: Some(git_centola_types::ContextUsage::new(
                    provider_context_window(provider),
                )),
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
            plugins,
        );
        Ok(lean_job(&handle.snapshot()))
    }

    fn insert(&self, handle: Arc<JobHandle>) {
        registry::insert(&self.jobs, handle);
    }

    pub fn status(&self, id: &str) -> Option<AuditJob> {
        self.handle_for(id)
            .map(|handle| lean_job(&handle.snapshot()))
    }

    pub fn provider_id(&self, id: &str) -> Option<Option<String>> {
        self.handle_for(id)
            .map(|handle| handle.with_record(|record| record.provider_id.clone()))
    }

    pub fn model(&self, id: &str) -> Option<Option<String>> {
        self.handle_for(id)
            .map(|handle| handle.with_record(|record| record.model.clone()))
    }

    pub fn log(&self, id: &str, index: usize) -> Option<ReviewPromptStep> {
        self.handle_for(id)?.prompt(index)
    }

    /// The full input and output of one tool call, loaded on demand.
    pub fn trace(&self, id: &str, index: usize) -> Option<git_centola_types::ReviewTraceStep> {
        let handle = self.handle_for(id)?;
        handle.trace_step(index)
    }

    pub fn export(&self, id: &str) -> Option<StoredAuditSession> {
        self.handle_for(id).map(|handle| handle.snapshot())
    }

    pub fn pause(&self, id: &str) -> bool {
        self.live(id).is_some_and(|handle| registry::pause(&handle))
    }

    pub fn cancel(&self, id: &str) -> bool {
        self.live(id)
            .is_some_and(|handle| registry::cancel(&handle, true))
    }

    pub async fn resume(
        &self,
        repo_path: &Path,
        id: &str,
        provider: &StoredProvider,
        api_key: &str,
        sandbox_config: crate::agent::engine::RunSandboxConfig,
        plugins: FunctionPlugins,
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
        let (worktree, provisioned) =
            ensure_audit_worktree(&session, repo_path, id, &config).await?;
        let sandbox = match start_sandbox(&session, &worktree, &config).await {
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
            record.sandbox = Some(config);
        }
        handle.persist();
        spawn_run(
            handle.clone(),
            provider.clone(),
            api_key.to_owned(),
            sandbox,
            plugins,
        );
        Ok(lean_job(&handle.snapshot()))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn resume_at_step(
        &self,
        repo_path: &Path,
        id: &str,
        index: usize,
        provider: &StoredProvider,
        api_key: &str,
        sandbox_config: crate::agent::engine::RunSandboxConfig,
        plugins: FunctionPlugins,
    ) -> Result<AuditJob, BackendError> {
        let handle = self
            .handle_for(id)
            .ok_or_else(|| BackendError::InvalidInput("Unknown audit job".to_owned()))?;
        let session = handle.snapshot();
        if session.repo_path != repo_path {
            return Err(BackendError::InvalidInput("Unknown audit job".to_owned()));
        }
        if session.job.state == AuditJobState::Running {
            return Err(BackendError::Conflict(
                "Cannot resume from that step — the audit is running, or the step log is unavailable"
                    .to_owned(),
            ));
        }
        let prompt = session.job.prompts.get(index).cloned().ok_or_else(|| {
            BackendError::Conflict(
                "Cannot resume from that step — the audit is running, or the step log is unavailable"
                    .to_owned(),
            )
        })?;
        let messages = messages_from_prompt(&prompt.text).ok_or_else(|| {
            BackendError::Conflict(
                "Cannot resume from that step — the audit is running, or the step log is unavailable"
                    .to_owned(),
            )
        })?;
        let config = session.sandbox.clone().unwrap_or(sandbox_config);
        let (worktree, provisioned) =
            ensure_audit_worktree(&session, repo_path, id, &config).await?;
        let sandbox = match start_sandbox(&session, &worktree, &config).await {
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
        registry::prepare_resume(&handle, provider);
        {
            let mut record = handle.record.lock_or_recover();
            record
                .job
                .prompts
                .retain(|item| !(item.batch_index as usize == batch && item.step as usize >= step));
            record
                .trace
                .retain(|item| !(item.batch_index as usize == batch && item.step as usize >= step));
            record.checkpoint = Some(AuditCheckpoint::new(
                batch.saturating_sub(1),
                messages,
                step,
            ));
            record.job.stalled_batch = None;
            record.job.batch_index = batch as u32;
            record.job.batch_step = step as u32;
            record.worktree = Some(worktree);
            record.sandbox = Some(config);
        }
        handle.persist();
        spawn_run(
            handle.clone(),
            provider.clone(),
            api_key.to_owned(),
            sandbox,
            plugins,
        );
        Ok(lean_job(&handle.snapshot()))
    }

    pub fn list_sessions(&self, repo_path: &Path) -> Vec<AuditSession> {
        registry::sessions_for_repo(&self.sessions_dir, &self.jobs, repo_path)
            .iter()
            .map(public_session)
            .collect()
    }

    pub fn summaries_for_repo(&self, repo_path: &Path) -> Vec<git_centola_types::SessionSummary> {
        registry::summaries_for_repo(&self.sessions_dir, &self.jobs, repo_path)
    }

    pub fn load_session(&self, repo_path: &Path, id: &str) -> Option<AuditSessionView> {
        let handle = self.handle_for(id)?;
        let session = handle.snapshot();
        if session.repo_path != repo_path {
            return None;
        }
        Some(AuditSessionView {
            session: public_session(&session),
            job: lean_job(&session),
        })
    }

    pub async fn delete(&self, repo_path: &Path, id: &str) -> bool {
        registry::delete_session(&self.sessions_dir, &self.jobs, repo_path, id).await
    }

    pub fn repo_of(&self, id: &str) -> Option<PathBuf> {
        registry::repo_of(&self.sessions_dir, &self.jobs, id)
    }

    /// Whether an audit for `repo_path` is still running.
    pub fn has_active_for_repo(&self, repo_path: &Path) -> bool {
        registry::has_running_for_repo(&self.jobs, repo_path)
    }

    /// Stop and forget every live audit for `repo_path`.
    pub fn close_for_repo(&self, repo_path: &Path) -> usize {
        registry::close_for_repo(&self.jobs, repo_path)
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
        registry::shutdown(&self.jobs);
    }

    fn new_session_id(&self) -> String {
        registry::new_session_id(&self.sessions_dir, &self.jobs, "aud")
    }
}

pub(super) async fn build_batches(
    worktree: &AgentWorkspace,
    changes: Option<&ReviewChanges>,
    ignore_globs: &[String],
    cancel: &CancellationToken,
    budget_tokens: usize,
    batch_by_file: bool,
) -> Result<Vec<Vec<String>>, BackendError> {
    let mut files: Vec<(String, usize)> = Vec::new();
    if let Some(changes) = changes {
        for file in &changes.files {
            let path = if file.new_path.is_empty() {
                &file.old_path
            } else {
                &file.new_path
            };
            if path.is_empty() || matches_any_glob(path, ignore_globs) {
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
            if matches_any_glob(path, ignore_globs) {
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
    if !batch_by_file {
        return Ok(vec![files.into_iter().map(|(path, _)| path).collect()]);
    }
    let budget_tokens = budget_tokens.max(1);
    let mut batches = Vec::new();
    let mut current = Vec::new();
    let mut tokens = 0usize;
    for (path, cost) in files {
        if !current.is_empty()
            && (current.len() >= AUDIT_BATCH_FILES || tokens + cost > budget_tokens)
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

async fn ensure_audit_worktree(
    session: &StoredAuditSession,
    repo_path: &Path,
    id: &str,
    config: &crate::agent::engine::RunSandboxConfig,
) -> Result<(AgentWorkspace, bool), BackendError> {
    if let Some(worktree) = &session.worktree
        && worktree.root.is_dir()
    {
        return Ok((worktree.clone(), false));
    }
    Ok((
        AgentWorkspace::provision_kind(
            repo_path,
            &session.head_sha,
            id,
            config.worktree_root(),
            WorkspaceKind::Auditor,
        )
        .await?,
        true,
    ))
}

async fn start_sandbox(
    session: &StoredAuditSession,
    worktree: &AgentWorkspace,
    config: &crate::agent::engine::RunSandboxConfig,
) -> Result<Option<Sandbox>, BackendError> {
    start_run_sandbox(&session.id, &session.repo_path, worktree, config).await
}

fn spawn_run(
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
                run_audit(
                    handle, provider, api_key, token, generation, sandbox, plugins,
                )
                .await
            }
        },
    );
}

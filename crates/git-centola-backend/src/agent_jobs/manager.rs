use super::*;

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
            if session.content.get("kind").and_then(Value::as_str) != Some("agent") {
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
            let checkpoint = session
                .content
                .get("checkpoint")
                .and_then(|value| serde_json::from_value::<AgentCheckpoint>(value.clone()).ok());
            let prompts = session
                .content
                .get("prompts")
                .and_then(|value| {
                    serde_json::from_value::<Vec<AgentPromptStep>>(value.clone()).ok()
                })
                .unwrap_or_default();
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
            let root = crate::agent_workspace::worktree_root_for(
                &config.job_id,
                config.worktree_root.as_deref(),
            );
            let workspace = AgentWorkspace {
                root,
                repo: config.repo.clone(),
                base_ref: config.base_ref.clone(),
                branch: format!("centola/agent-{}", config.job_id),
                run_id: config.job_id.clone(),
            };
            let handle =
                AgentHandle::new(job, config.clone(), workspace, self.sessions_dir.clone());
            if let Some(checkpoint) = checkpoint {
                handle.set_checkpoint(Some(checkpoint));
            }
            for prompt in prompts {
                handle.push_prompt(prompt);
            }
            handle.persist();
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
            match DockerSandbox::start(
                &config.job_id,
                &workspace.root,
                &config.worktree_git_dir(),
                &config.docker_image,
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
            mode: config.mode,
            state: AgentJobState::Running,
            todos: Vec::new(),
            commits: Vec::new(),
            resumable: false,
            prompt_count: 0,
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
            Some(
                DockerSandbox::start(
                    &config.job_id,
                    &handle.workspace().root,
                    &config.worktree_git_dir(),
                    &config.docker_image,
                    config.mount_git,
                    config.network_allowed,
                )
                .await?,
            )
        } else {
            None
        };
        handle.reset_for_resume();
        spawn_agent(handle.clone(), provider, api_key, sandbox, Some(checkpoint));
        Ok(handle.status())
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
            .handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(id);
        let Some(handle) = handle else {
            return Err(BackendError::InvalidInput(format!(
                "unknown agent job {id}"
            )));
        };
        handle.workspace().clone().discard().await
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

    pub(super) fn handle(&self, id: &str) -> Option<Arc<AgentHandle>> {
        self.handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(id)
            .cloned()
    }
}

pub(super) fn spawn_agent(
    handle: Arc<AgentHandle>,
    provider: StoredProvider,
    api_key: String,
    sandbox: Option<DockerSandbox>,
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

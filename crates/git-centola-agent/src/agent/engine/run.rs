use std::path::{Path, PathBuf};
use std::sync::Mutex;

use git_centola_types::{
    ContextUsage, LeanTraceStep, ReviewOutputKind, ReviewOutputSegment, ReviewPromptStep,
    ReviewTraceStep, RunJobState, SessionKind, SessionState, SessionSummary, StoredSession,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::LockExt;
use crate::agent::engine::RunControl;
use crate::agent::model_log::{drop_prompts, sync_prompt_journal};
use crate::agent::sessions::now_ms;
use crate::agent::tools::ChatMessage;
use crate::agent::workspace::AgentWorkspace;
use crate::error::BackendError;

const CHECKPOINT_VERSION: u32 = 1;

fn default_checkpoint_version() -> u32 {
    CHECKPOINT_VERSION
}

/// Shared checkpoint for the Reviewer and Auditor batch harnesses.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchCheckpoint {
    #[serde(default = "default_checkpoint_version")]
    pub version: u32,
    pub batch_index: usize,
    pub messages: Vec<ChatMessage>,
    pub step: usize,
}

impl BatchCheckpoint {
    pub(crate) fn new(batch_index: usize, messages: Vec<ChatMessage>, step: usize) -> Self {
        Self {
            version: CHECKPOINT_VERSION,
            batch_index,
            messages,
            step,
        }
    }
}

/// Persisted session fields shared by the batch harnesses.
pub(crate) trait RunSession:
    Clone + Serialize + DeserializeOwned + Send + Sync + 'static
{
    fn kind() -> SessionKind;
    fn id(&self) -> &str;
    fn repo_path(&self) -> &Path;
    fn updated_at(&self) -> u64;
    fn set_updated_at(&mut self, updated_at: u64);
    fn prompts(&self) -> &[ReviewPromptStep];
    fn prompts_mut(&mut self) -> &mut Vec<ReviewPromptStep>;
    fn worktree(&self) -> Option<&AgentWorkspace>;
    fn sandbox_config(&self) -> Option<&crate::agent::engine::RunSandboxConfig>;
    fn job_state(&self) -> RunJobState;
    fn set_job_state(&mut self, state: RunJobState);
    fn set_job_error(&mut self, error: Option<String>);
    fn batch_index(&self) -> u32;
    fn set_batch_index(&mut self, index: u32);
    fn set_batch_total(&mut self, total: u32);
    fn set_stalled_batch(&mut self, batch: Option<u32>);
    fn set_batch_step(&mut self, step: u32);
    fn trace(&self) -> &[ReviewTraceStep];
    fn trace_mut(&mut self) -> &mut Vec<ReviewTraceStep>;
    fn llm_duration_ms(&self) -> u64;
    fn set_llm_duration_ms(&mut self, duration: u64);
    fn checkpoint(&self) -> Option<&BatchCheckpoint>;
    fn set_checkpoint(&mut self, checkpoint: Option<BatchCheckpoint>);
    fn session_summary(&self) -> SessionSummary;
    fn record_token_drift(&mut self, _drift: f64) {}
    fn ensure_provider_id(&mut self, _provider_id: &str) {}
    fn set_context_window(&mut self, _window: u32) {}

    fn to_stored(&self) -> Option<StoredSession> {
        let value = serde_json::to_value(self).ok()?;
        let mut object = value.as_object()?.clone();
        let id = object.remove("id")?.as_str()?.to_owned();
        let repo_path = object.remove("repoPath")?.as_str()?.to_owned();
        let created_at = object.remove("createdAt")?.as_u64()?;
        let updated_at = object.remove("updatedAt")?.as_u64()?;
        object.insert(
            "kind".to_owned(),
            Value::String(Self::kind().as_str().to_owned()),
        );
        Some(StoredSession {
            id,
            repo_path: PathBuf::from(repo_path),
            created_at,
            updated_at,
            content: object,
        })
    }

    fn from_stored(stored: &StoredSession) -> Option<Self> {
        if stored.kind() != Some(Self::kind()) {
            return None;
        }
        let mut object = stored.content.clone();
        object.insert("id".to_owned(), Value::String(stored.id.clone()));
        object.insert(
            "repoPath".to_owned(),
            Value::String(stored.repo_path.to_string_lossy().into_owned()),
        );
        object.insert("createdAt".to_owned(), Value::from(stored.created_at));
        object.insert("updatedAt".to_owned(), Value::from(stored.updated_at));
        serde_json::from_value(Value::Object(object)).ok()
    }

    /// Mark a session interrupted by a process restart as paused.
    fn restore_interrupted(&mut self) {
        if self.job_state() == RunJobState::Running {
            self.set_job_state(RunJobState::Paused);
            self.set_job_error(None);
        }
    }
}

#[derive(Debug, Default, Clone)]
pub(crate) struct JournalCache {
    prompts: Vec<ReviewPromptStep>,
    lines: u64,
}

impl JournalCache {
    pub(crate) fn new(prompts: Vec<ReviewPromptStep>, lines: u64) -> Self {
        Self { prompts, lines }
    }

    pub(crate) fn sync(&mut self, sessions_dir: &Path, id: &str, prompts: &[ReviewPromptStep]) {
        sync_prompt_journal(
            sessions_dir,
            id,
            prompts,
            &mut self.prompts,
            &mut self.lines,
        );
    }
}

pub(crate) struct RunHandle<S: RunSession> {
    pub(crate) record: Mutex<S>,
    pub(crate) control: RunControl,
    pub(crate) sessions_dir: PathBuf,
    journal: Mutex<JournalCache>,
}

impl<S: RunSession> std::fmt::Debug for RunHandle<S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RunHandle")
            .field("sessions_dir", &self.sessions_dir)
            .finish_non_exhaustive()
    }
}

impl<S: RunSession> RunHandle<S> {
    pub(crate) fn new(
        mut session: S,
        sessions_dir: PathBuf,
        journal: Option<(Vec<ReviewPromptStep>, u64)>,
    ) -> Self {
        let journal = match journal {
            Some((prompts, lines)) => {
                *session.prompts_mut() = prompts.clone();
                JournalCache::new(prompts, lines)
            }
            None => JournalCache::default(),
        };
        Self {
            record: Mutex::new(session),
            control: RunControl::new(),
            sessions_dir,
            journal: Mutex::new(journal),
        }
    }

    pub(crate) fn snapshot(&self) -> S {
        self.record.lock_or_recover().clone()
    }

    pub(crate) fn with_record<T>(&self, read: impl FnOnce(&S) -> T) -> T {
        let record = self.record.lock_or_recover();
        read(&record)
    }

    pub(crate) fn batch_index(&self) -> u32 {
        self.with_record(|record| record.batch_index())
    }

    pub(crate) fn prompt(&self, index: usize) -> Option<ReviewPromptStep> {
        self.with_record(|record| record.prompts().get(index).cloned())
    }

    pub(crate) fn trace_step(&self, index: usize) -> Option<ReviewTraceStep> {
        self.with_record(|record| record.trace().get(index).cloned())
    }

    pub(crate) fn token(&self) -> tokio_util::sync::CancellationToken {
        self.control.token()
    }

    pub(crate) fn generation(&self) -> u64 {
        self.control.generation()
    }

    pub(crate) fn stop(&self, cancelled: bool) {
        self.control.stop(cancelled);
    }

    pub(crate) fn running(&self) -> bool {
        self.with_record(|record| record.job_state() == RunJobState::Running)
    }

    pub(crate) fn persist(&self) {
        let (stored, prompts, id, sessions_dir) = {
            let mut record = self.record.lock_or_recover();
            record.set_updated_at(now_ms());
            let prompts = std::mem::take(record.prompts_mut());
            let mut stored = record.to_stored();
            *record.prompts_mut() = prompts.clone();
            if let Some(stored) = stored.as_mut() {
                drop_prompts(stored);
            }
            (
                stored,
                prompts,
                record.id().to_owned(),
                self.sessions_dir.clone(),
            )
        };
        run_blocking(move || {
            if let Some(stored) = &stored {
                let _ = crate::agent::sessions::write(&sessions_dir, stored);
            }
            self.journal
                .lock_or_recover()
                .sync(&sessions_dir, &id, &prompts);
        });
    }
}

macro_rules! impl_run_session {
    ($ty:ty, $kind:path, $summary:expr $(, $extra:item )* ) => {
        impl $crate::agent::engine::run::RunSession for $ty {
            fn kind() -> git_centola_types::SessionKind {
                $kind
            }
            fn id(&self) -> &str {
                &self.id
            }
            fn repo_path(&self) -> &std::path::Path {
                &self.repo_path
            }
            fn updated_at(&self) -> u64 {
                self.updated_at
            }
            fn set_updated_at(&mut self, updated_at: u64) {
                self.updated_at = updated_at;
            }
            fn prompts(&self) -> &[git_centola_types::ReviewPromptStep] {
                &self.job.prompts
            }
            fn prompts_mut(&mut self) -> &mut Vec<git_centola_types::ReviewPromptStep> {
                &mut self.job.prompts
            }
            fn worktree(&self) -> Option<&$crate::agent::workspace::AgentWorkspace> {
                self.worktree.as_ref()
            }
            fn sandbox_config(&self) -> Option<&crate::agent::engine::RunSandboxConfig> {
                self.sandbox.as_ref()
            }
            fn job_state(&self) -> git_centola_types::RunJobState {
                self.job.state
            }
            fn set_job_state(&mut self, state: git_centola_types::RunJobState) {
                self.job.state = state;
            }
            fn set_job_error(&mut self, error: Option<String>) {
                self.job.error = error;
            }
            fn set_stalled_batch(&mut self, batch: Option<u32>) {
                self.job.stalled_batch = batch;
            }
            fn batch_index(&self) -> u32 {
                self.job.batch_index
            }
            fn set_batch_index(&mut self, index: u32) {
                self.job.batch_index = index;
            }
            fn set_batch_total(&mut self, total: u32) {
                self.job.batch_total = total;
            }
            fn set_batch_step(&mut self, step: u32) {
                self.job.batch_step = step;
            }
            fn trace(&self) -> &[git_centola_types::ReviewTraceStep] {
                &self.trace
            }
            fn trace_mut(&mut self) -> &mut Vec<git_centola_types::ReviewTraceStep> {
                &mut self.trace
            }
            fn llm_duration_ms(&self) -> u64 {
                self.job.llm_duration_ms
            }
            fn set_llm_duration_ms(&mut self, duration: u64) {
                self.job.llm_duration_ms = duration;
            }
            fn checkpoint(&self) -> Option<&$crate::agent::engine::run::BatchCheckpoint> {
                self.checkpoint.as_ref()
            }
            fn set_checkpoint(&mut self, checkpoint: Option<$crate::agent::engine::run::BatchCheckpoint>) {
                self.checkpoint = checkpoint;
            }
            fn session_summary(&self) -> git_centola_types::SessionSummary {
                ($summary)(self)
            }
            fn ensure_provider_id(&mut self, provider_id: &str) {
                if self.provider_id.is_none() && !provider_id.is_empty() {
                    self.provider_id = Some(provider_id.to_owned());
                }
            }
            fn set_context_window(&mut self, window: u32) {
                match self.job.context_usage.as_mut() {
                    Some(usage) => usage.window = window,
                    None => self.job.context_usage = Some(git_centola_types::ContextUsage::new(window)),
                }
            }
            fn record_token_drift(&mut self, drift: f64) {
                if drift.is_finite() && drift > self.token_drift {
                    self.token_drift = drift.min($crate::agent::tools::MAX_TOKEN_DRIFT);
                }
            }
            $( $extra )*
        }
    };
}
pub(crate) use impl_run_session;

pub(crate) fn run_blocking(task: impl FnOnce()) {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(task);
        }
        _ => task(),
    }
}

pub(crate) fn finish_with_error<S: RunSession>(
    handle: &RunHandle<S>,
    error: BackendError,
    generation: u64,
) {
    if handle.generation() != generation {
        return;
    }
    let paused = handle.control.is_paused();
    let cancelled = handle.control.is_cancelled();
    {
        let mut record = handle.record.lock_or_recover();
        if paused {
            record.set_job_state(RunJobState::Paused);
        } else if cancelled || matches!(error, BackendError::Cancelled) {
            record.set_job_state(RunJobState::Cancelled);
        } else {
            record.set_job_state(RunJobState::Error);
            record.set_job_error(Some(error.to_string()));
        }
    }
    handle.persist();
}

pub(crate) fn now_duration_ms(started: u64) -> u64 {
    now_ms().saturating_sub(started)
}

/// Keep the stored context window while refreshing usage from the prompts the
/// job currently holds.
pub(crate) fn refreshed_context_usage(
    usage: Option<ContextUsage>,
    prompts: &[ReviewPromptStep],
) -> Option<ContextUsage> {
    let mut usage = usage?;
    usage.refresh_from_prompts(prompts);
    Some(usage)
}

/// Cap the tool-call trace sent in every live status poll, and turn each call
/// into a lean row that carries only the identifying argument. The full input
/// and output stay on the backend and are fetched when the user opens a call.
pub(crate) const MAX_STATUS_TRACE_STEPS: usize = 400;

pub(crate) fn lean_trace_tail(trace: &[ReviewTraceStep]) -> Vec<LeanTraceStep> {
    let start = trace.len().saturating_sub(MAX_STATUS_TRACE_STEPS);
    trace
        .iter()
        .enumerate()
        .skip(start)
        .map(|(index, step)| LeanTraceStep::from_step(index, step))
        .collect()
}

pub(crate) fn lean_prompt_steps(prompts: &[ReviewPromptStep]) -> Vec<ReviewPromptStep> {
    let last = prompts.len().saturating_sub(1);
    prompts
        .iter()
        .enumerate()
        .map(|(index, prompt)| ReviewPromptStep {
            batch_index: prompt.batch_index,
            step: prompt.step,
            text: String::new(),
            chars: prompt.chars,
            truncated: prompt.truncated,
            duration_ms: prompt.duration_ms,
            started_at_ms: prompt.started_at_ms,
            prompt_tokens: prompt.prompt_tokens,
            completion_tokens: prompt.completion_tokens,
            usage_estimated: prompt.usage_estimated,
            nudges: prompt.nudges,
            error: prompt.error.clone(),
            segments: if index == last {
                prompt.segments.clone()
            } else {
                prompt
                    .segments
                    .iter()
                    .map(|segment| ReviewOutputSegment {
                        kind: segment.kind,
                        text: String::new(),
                    })
                    .collect()
            },
        })
        .collect()
}

pub(crate) fn prompt_step(
    batch_index: u32,
    step: u32,
    request: &Value,
    nudges: u32,
) -> ReviewPromptStep {
    let text = serde_json::to_string_pretty(&redact_images(request)).unwrap_or_default();
    let chars = text.chars().count();
    ReviewPromptStep {
        batch_index,
        step,
        text,
        chars: chars as u32,
        truncated: false,
        duration_ms: 0,
        started_at_ms: 0,
        prompt_tokens: None,
        completion_tokens: None,
        usage_estimated: false,
        nudges,
        segments: Vec::new(),
        error: None,
    }
}

/// Replace bulky base64 image payloads in a logged model request with a short
/// marker, so the prompt journal and model log do not duplicate megabytes of
/// image data per step. The live request and the session checkpoint keep the
/// full image.
fn redact_images(value: &Value) -> Value {
    match value {
        Value::String(text) => {
            let payload = text.len();
            if payload > 256
                && text.starts_with("data:")
                && let Some((meta, _)) = text.split_once(',')
            {
                return Value::String(format!("{meta},<image data omitted, {payload} bytes>"));
            }
            Value::String(text.clone())
        }
        Value::Array(items) => Value::Array(items.iter().map(redact_images).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), redact_images(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub(crate) fn push_segment(
    segments: &mut Vec<ReviewOutputSegment>,
    kind: ReviewOutputKind,
    text: &str,
) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = segments.last_mut()
        && last.kind == kind
    {
        last.text.push_str(text);
        return;
    }
    segments.push(ReviewOutputSegment {
        kind,
        text: text.to_owned(),
    });
}

pub(crate) fn session_state(state: RunJobState) -> SessionState {
    match state {
        RunJobState::Running => SessionState::Running,
        RunJobState::Paused => SessionState::Paused,
        RunJobState::Done => SessionState::Done,
        RunJobState::Error => SessionState::Error,
        RunJobState::Cancelled => SessionState::Cancelled,
    }
}

pub(crate) fn chat_error(error: crate::ai::ChatError) -> BackendError {
    match error {
        crate::ai::ChatError::Backend(error) => error,
        crate::ai::ChatError::ContextOverflow { message, .. } => BackendError::Upstream(message),
    }
}

pub(crate) fn spawn_run<S, F, Fut>(
    handle: std::sync::Arc<RunHandle<S>>,
    provider: crate::config::StoredProvider,
    api_key: String,
    sandbox: Option<crate::agent::sandbox::Sandbox>,
    run: F,
) where
    S: RunSession,
    F: FnOnce(
            std::sync::Arc<RunHandle<S>>,
            crate::config::StoredProvider,
            String,
            tokio_util::sync::CancellationToken,
            u64,
            Option<crate::agent::sandbox::Sandbox>,
        ) -> Fut
        + Send
        + 'static,
    Fut: std::future::Future<Output = Result<(), BackendError>> + Send + 'static,
{
    let token = handle.token();
    let generation = handle.generation();
    tokio::spawn(async move {
        if let Err(error) = run(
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

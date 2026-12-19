use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use git_centola_types::{
    AuditConfidence, AuditFinding, AuditJob, AuditJobState, AuditReportFormat, AuditRule,
    AuditScope, AuditSession, AuditSessionView, AuditSeverity, ReviewChanges, ReviewOutputKind,
    ReviewOutputSegment, ReviewPromptStep, ReviewTraceStep,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::LockExt;
use crate::agent::engine::RunControl;
use crate::agent::sandbox::Sandbox;
use crate::agent::sessions::{now_ms, write};
use crate::agent::tools::{
    ChatMessage, estimate_tokens, matches_any_glob, messages_tokens, summarize_result,
};
use crate::agent::workspace::{AgentWorkspace, WorkspaceKind};
use crate::ai::{ChatError, CompletionResult, CompletionUsage, chat_completion};
use crate::config::StoredProvider;
use crate::engine::loop_utils::{
    MAX_REPEAT_PERIOD, MAX_REPEAT_ROUNDS, MAX_SIGNATURE_OCCURRENCES, call_key, prune_messages,
    repeats_cycle, round_signature, signature_occurrences, to_wire,
};
use crate::error::BackendError;

use crate::agent::engine::budget::{MAX_NUDGES, SAFETY_MARGIN_TOKENS, output_reserve_for};
use crate::agent::engine::guards::{
    MAX_CAPPED_ROUNDS, MAX_WRAPUP_NUDGES, batch_limits_hit, capped_round_refusal,
    empty_search_budget_output, is_close_path_typos, typo_read_blocked, typo_read_budget_output,
    was_suggested,
};

const CHECKPOINT_VERSION: u32 = 1;
const MAX_EMPTY_SEARCHES: usize = 8;
const AUDIT_BATCH_FILES: usize = 24;
const AUDIT_BATCH_TOKENS: usize = 48_000;
const MAX_FINDINGS_PER_BATCH: usize = 40;
const MAX_LIVE_JOBS: usize = 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditCheckpoint {
    pub version: u32,
    pub batch_index: usize,
    pub messages: Vec<ChatMessage>,
    pub step: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAuditSession {
    pub id: String,
    pub repo_path: PathBuf,
    pub created_at: u64,
    pub updated_at: u64,
    pub scope: AuditScope,
    pub head_sha: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<ReviewChanges>,
    pub rule: AuditRule,
    pub provider_id: Option<String>,
    #[serde(default)]
    pub batches: Vec<Vec<String>>,
    #[serde(default)]
    pub batch_index: usize,
    #[serde(default)]
    pub checkpoint: Option<AuditCheckpoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<AgentWorkspace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<crate::agent::engine::RunSandboxConfig>,
    pub job: AuditJob,
}

/// Resolved audit target produced by the dispatcher from the requested scope.
#[derive(Debug, Clone)]
pub struct AuditTarget {
    pub head_sha: String,
    pub changes: Option<ReviewChanges>,
}

impl StoredAuditSession {
    pub fn title(&self) -> String {
        self.scope.summary()
    }
}

fn to_stored_session(session: &StoredAuditSession) -> Option<git_centola_types::StoredSession> {
    let value = serde_json::to_value(session).ok()?;
    let mut object = value.as_object()?.clone();
    let id = object.remove("id")?.as_str()?.to_owned();
    let repo_path = object.remove("repoPath")?.as_str()?.to_owned();
    let created_at = object.remove("createdAt")?.as_u64()?;
    let updated_at = object.remove("updatedAt")?.as_u64()?;
    object.insert("kind".to_owned(), Value::String("audit".to_owned()));
    Some(git_centola_types::StoredSession {
        id,
        repo_path: PathBuf::from(repo_path),
        created_at,
        updated_at,
        content: object,
    })
}

fn from_stored_session(stored: &git_centola_types::StoredSession) -> Option<StoredAuditSession> {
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

pub struct JobHandle {
    pub(crate) record: Mutex<StoredAuditSession>,
    pub(crate) control: RunControl,
    pub(crate) sessions_dir: PathBuf,
    pub(crate) journaled: Mutex<Vec<ReviewPromptStep>>,
    pub(crate) journal_lines: std::sync::atomic::AtomicU64,
}

impl std::fmt::Debug for JobHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuditJobHandle")
            .finish_non_exhaustive()
    }
}

impl JobHandle {
    fn new(
        session: StoredAuditSession,
        sessions_dir: PathBuf,
        journal: Option<(Vec<ReviewPromptStep>, u64)>,
    ) -> Self {
        let (journaled, journal_lines) = match journal {
            Some((prompts, lines)) => {
                let mut session = session;
                session.job.prompts = prompts.clone();
                return Self {
                    record: Mutex::new(session),
                    control: RunControl::new(),
                    sessions_dir,
                    journaled: Mutex::new(prompts.clone()),
                    journal_lines: std::sync::atomic::AtomicU64::new(lines),
                };
            }
            None => (Vec::new(), 0),
        };
        Self {
            record: Mutex::new(session),
            control: RunControl::new(),
            sessions_dir,
            journaled: Mutex::new(journaled),
            journal_lines: std::sync::atomic::AtomicU64::new(journal_lines),
        }
    }

    pub(crate) fn with_record<T>(&self, read: impl FnOnce(&StoredAuditSession) -> T) -> T {
        let record = self.record.lock_or_recover();
        read(&record)
    }

    pub(crate) fn snapshot(&self) -> StoredAuditSession {
        self.record.lock_or_recover().clone()
    }

    pub(crate) fn batch_index(&self) -> u32 {
        self.with_record(|record| record.job.batch_index)
    }

    pub(crate) fn prompt(&self, index: usize) -> Option<ReviewPromptStep> {
        self.with_record(|record| record.job.prompts.get(index).cloned())
    }

    pub(crate) fn persist(&self) {
        let (stored, prompts, id, sessions_dir, journaled, journal_lines) = {
            let mut record = self.record.lock_or_recover();
            record.updated_at = now_ms();
            let prompts = std::mem::take(&mut record.job.prompts);
            let mut stored = to_stored_session(&record);
            record.job.prompts = prompts.clone();
            if let Some(stored) = stored.as_mut() {
                crate::agent::model_log::drop_prompts(stored);
            }
            (
                stored,
                prompts,
                record.id.clone(),
                self.sessions_dir.clone(),
                self.journaled.lock_or_recover().clone(),
                self.journal_lines
                    .load(std::sync::atomic::Ordering::Relaxed),
            )
        };
        let write_all = move || {
            if let Some(stored) = &stored {
                let _ = write(&sessions_dir, stored);
            }
            let mut journaled = journaled;
            let mut lines = journal_lines;
            crate::agent::model_log::sync_prompt_journal(
                &sessions_dir,
                &id,
                &prompts,
                &mut journaled,
                &mut lines,
            );
        };
        match tokio::runtime::Handle::try_current() {
            Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
                tokio::task::block_in_place(write_all);
            }
            _ => write_all(),
        }
    }

    pub(crate) fn token(&self) -> CancellationToken {
        self.control.token()
    }

    pub(crate) fn generation(&self) -> u64 {
        self.control.generation()
    }
}

mod findings;
mod manager;
mod run;
#[cfg(test)]
mod tests;
mod tools;

pub use findings::{export_report, finding_from_tool, redact_secrets};
pub use manager::AuditManager;
pub(crate) use run::run_audit;

pub(crate) fn chat_error(error: ChatError) -> BackendError {
    match error {
        ChatError::Backend(error) => error,
        ChatError::ContextOverflow { message, .. } => BackendError::Upstream(message),
    }
}

pub(crate) fn now_duration_ms(started: u64) -> u64 {
    now_ms().saturating_sub(started)
}

pub(crate) fn lean_job(job: &AuditJob) -> AuditJob {
    let last = job.prompts.len().saturating_sub(1);
    AuditJob {
        id: job.id.clone(),
        instructions: job.instructions.clone(),
        scope: job.scope.clone(),
        state: job.state,
        batch_index: job.batch_index,
        batch_total: job.batch_total,
        batch_step: job.batch_step,
        trace: job.trace.clone(),
        prompts: job
            .prompts
            .iter()
            .enumerate()
            .map(|(index, prompt)| ReviewPromptStep {
                batch_index: prompt.batch_index,
                step: prompt.step,
                text: String::new(),
                chars: prompt.chars,
                truncated: prompt.truncated,
                duration_ms: prompt.duration_ms,
                prompt_tokens: prompt.prompt_tokens,
                completion_tokens: prompt.completion_tokens,
                usage_estimated: prompt.usage_estimated,
                nudges: prompt.nudges,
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
            .collect(),
        findings: job.findings.clone(),
        llm_duration_ms: job.llm_duration_ms,
        error: job.error.clone(),
        stalled_batch: job.stalled_batch,
    }
}

pub(crate) fn public_session(session: &StoredAuditSession) -> AuditSession {
    AuditSession {
        id: session.id.clone(),
        title: session.title(),
        scope: session.scope.clone(),
        state: session.job.state,
        updated_at: session.updated_at,
        provider_id: session.provider_id.clone(),
        finding_count: session.job.findings.len() as u32,
        batch_index: session.job.batch_index,
        batch_total: session.job.batch_total,
        llm_duration_ms: session.job.llm_duration_ms,
    }
}

pub(crate) fn finish_with_error(handle: &JobHandle, error: BackendError, generation: u64) {
    if handle.generation() != generation {
        return;
    }
    let paused = handle.control.is_paused();
    let cancelled = handle.control.is_cancelled();
    {
        let mut record = handle.record.lock_or_recover();
        if paused {
            record.job.state = AuditJobState::Paused;
        } else if cancelled || matches!(error, BackendError::Cancelled) {
            record.job.state = AuditJobState::Cancelled;
        } else {
            record.job.state = AuditJobState::Error;
            record.job.error = Some(error.to_string());
        }
    }
    handle.persist();
}

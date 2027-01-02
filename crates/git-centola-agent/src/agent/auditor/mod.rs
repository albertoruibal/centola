use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use git_centola_types::{
    AuditConfidence, AuditFinding, AuditJob, AuditJobState, AuditReportFormat, AuditRule,
    AuditScope, AuditSession, AuditSessionView, AuditSeverity, ReviewChanges, ReviewPromptStep,
    ReviewTraceStep,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::LockExt;
use crate::agent::engine::run::{
    BatchCheckpoint as EngineCheckpoint, RunHandle, lean_prompt_steps,
};
use crate::agent::plugins::FunctionPlugins;
use crate::agent::sandbox::Sandbox;
#[cfg(test)]
use crate::agent::sessions::write;
use crate::agent::tools::{ChatMessage, matches_any_glob};
use crate::agent::workspace::{AgentWorkspace, WorkspaceKind};
use crate::config::StoredProvider;
use crate::engine::loop_utils::messages_from_prompt;
use crate::error::BackendError;

use crate::agent::engine::budget::prompt_budget;

const AUDIT_BATCH_FILES: usize = 24;
const MAX_FINDINGS_PER_BATCH: usize = 40;

fn default_budget() -> usize {
    4096
}

fn default_drift() -> f64 {
    1.0
}

/// Message budget for a fresh audit based on the active model's context.
pub(super) fn configured_budget(provider: &StoredProvider, plugins: &FunctionPlugins) -> usize {
    prompt_budget(
        provider.context_window as usize,
        provider,
        tools::tools_tokens().saturating_add(plugins.tools_tokens()),
    )
}

pub(super) fn effective_budget(session: &StoredAuditSession) -> usize {
    ((session.budget as f64) / session.token_drift.max(1.0))
        .floor()
        .max(1024.0) as usize
}

pub type AuditCheckpoint = EngineCheckpoint;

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default = "default_budget")]
    pub budget: usize,
    #[serde(default = "default_drift")]
    pub token_drift: f64,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trace: Vec<ReviewTraceStep>,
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

#[cfg(test)]
fn to_stored_session(session: &StoredAuditSession) -> Option<git_centola_types::StoredSession> {
    use crate::agent::engine::run::RunSession as _;
    session.to_stored()
}

crate::agent::engine::run::impl_run_session!(
    StoredAuditSession,
    git_centola_types::SessionKind::Auditor,
    |session: &StoredAuditSession| git_centola_types::SessionSummary {
        id: session.id.clone(),
        kind: git_centola_types::SessionKind::Auditor,
        title: session.title(),
        state: crate::agent::engine::run::session_state(session.job.state),
        updated_at: session.updated_at,
        review: None,
        coder: None,
        auditor: Some(lean_job(session)),
    }
);

pub(crate) type JobHandle = RunHandle<StoredAuditSession>;

mod findings;
mod manager;
mod run;
#[cfg(test)]
mod tests;
mod tools;

pub use findings::{export_report, finding_from_tool, redact_secrets};
pub use manager::AuditManager;
pub(crate) use run::run_audit;

pub(crate) fn lean_job(session: &StoredAuditSession) -> AuditJob {
    lean_job_with(session, &session.trace)
}

fn lean_job_with(session: &StoredAuditSession, trace: &[ReviewTraceStep]) -> AuditJob {
    let job = &session.job;
    AuditJob {
        id: job.id.clone(),
        instructions: job.instructions.clone(),
        scope: job.scope.clone(),
        state: job.state,
        batch_index: job.batch_index,
        batch_total: job.batch_total,
        batch_step: job.batch_step,
        trace: crate::agent::engine::run::lean_trace_tail(trace),
        prompts: lean_prompt_steps(&job.prompts),
        findings: job.findings.clone(),
        llm_duration_ms: job.llm_duration_ms,
        error: job.error.clone(),
        stalled_batch: job.stalled_batch,
        context_usage: crate::agent::engine::run::refreshed_context_usage(
            job.context_usage,
            &job.prompts,
        ),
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

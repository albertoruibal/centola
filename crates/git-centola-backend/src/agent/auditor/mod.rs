use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use git_centola_types::{
    AuditConfidence, AuditFinding, AuditJob, AuditJobState, AuditReportFormat, AuditRule,
    AuditScope, AuditSession, AuditSessionView, AuditSeverity, ReviewChanges, ReviewPromptStep,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::LockExt;
use crate::agent::engine::run::{
    BatchCheckpoint as EngineCheckpoint, RunHandle, lean_prompt_steps,
};
use crate::agent::sandbox::Sandbox;
#[cfg(test)]
use crate::agent::sessions::write;
use crate::agent::tools::{ChatMessage, matches_any_glob};
use crate::agent::workspace::{AgentWorkspace, WorkspaceKind};
use crate::config::StoredProvider;
use crate::error::BackendError;

use crate::agent::engine::budget::{SAFETY_MARGIN_TOKENS, output_reserve_for};

const AUDIT_BATCH_FILES: usize = 24;
const AUDIT_BATCH_TOKENS: usize = 48_000;
const MAX_FINDINGS_PER_BATCH: usize = 40;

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
        auditor: Some(lean_job(&session.job)),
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

pub(crate) fn lean_job(job: &AuditJob) -> AuditJob {
    AuditJob {
        id: job.id.clone(),
        instructions: job.instructions.clone(),
        scope: job.scope.clone(),
        state: job.state,
        batch_index: job.batch_index,
        batch_total: job.batch_total,
        batch_step: job.batch_step,
        trace: job.trace.clone(),
        prompts: lean_prompt_steps(&job.prompts),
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

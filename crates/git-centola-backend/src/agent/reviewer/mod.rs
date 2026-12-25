use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use git_centola_types::{
    ReviewChanges, ReviewComment, ReviewCommentStage, ReviewCommentStatus, ReviewFile, ReviewJob,
    ReviewJobState, ReviewPromptStep, ReviewRule, ReviewSession, ReviewSessionView,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(test)]
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::agent::engine::run::{
    BatchCheckpoint as EngineCheckpoint, RunHandle, lean_prompt_steps,
};
use crate::agent::reviewer::comments::comment_from_tool;
use crate::agent::sandbox::Sandbox;
use crate::agent::sessions::{now_ms, read};
use crate::agent::tools::{
    ChatMessage, MAX_TOKEN_DRIFT, estimate_tokens, matches_any_glob, messages_tokens,
};
use crate::agent::workspace::AgentWorkspace;
use crate::config::StoredProvider;
use crate::engine::loop_utils::messages_from_prompt;
use crate::error::BackendError;

pub type BatchCheckpoint = EngineCheckpoint;

/// Frozen runtime settings for the reviewer's worktree and sandbox.
pub use crate::agent::engine::RunSandboxConfig as ReviewSandboxConfig;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredReviewSession {
    pub id: String,
    pub repo_path: PathBuf,
    pub created_at: u64,
    pub updated_at: u64,
    pub changes: ReviewChanges,
    pub rule: ReviewRule,
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default = "default_budget")]
    pub budget: usize,
    #[serde(default = "default_drift")]
    pub token_drift: f64,
    #[serde(default)]
    pub batches: Vec<Vec<usize>>,
    #[serde(default)]
    pub batch_index: usize,
    #[serde(default)]
    pub checkpoint: Option<BatchCheckpoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<AgentWorkspace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<ReviewSandboxConfig>,
    pub job: ReviewJob,
}

fn default_budget() -> usize {
    4096
}

fn default_drift() -> f64 {
    1.0
}

crate::agent::engine::run::impl_run_session!(
    StoredReviewSession,
    git_centola_types::SessionKind::Reviewer,
    |session: &StoredReviewSession| git_centola_types::SessionSummary {
        id: session.id.clone(),
        kind: git_centola_types::SessionKind::Reviewer,
        title: session.changes.mr.title.clone(),
        state: crate::agent::engine::run::session_state(session.job.state),
        updated_at: session.updated_at,
        review: Some(public_session(session)),
        coder: None,
        auditor: None,
    },
    fn record_token_drift(&mut self, drift: f64) {
        if drift.is_finite() && drift > self.token_drift {
            self.token_drift = drift.min(MAX_TOKEN_DRIFT);
        }
    }
);

#[cfg(test)]
fn to_stored_session(session: &StoredReviewSession) -> Option<git_centola_types::StoredSession> {
    use crate::agent::engine::run::RunSession as _;
    session.to_stored()
}

#[cfg(test)]
fn from_stored_session(stored: &git_centola_types::StoredSession) -> Option<StoredReviewSession> {
    use crate::agent::engine::run::RunSession as _;
    StoredReviewSession::from_stored(stored)
}

/// The repository a review job (live or persisted) belongs to.
pub fn review_job_repo(sessions_dir: &Path, id: &str) -> Option<PathBuf> {
    read(sessions_dir, id).map(|session| session.repo_path)
}

pub(super) fn missing_head_error(changes: &ReviewChanges) -> BackendError {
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
    BackendError::InvalidInput(format!("The {target} is not available locally — {action}"))
}

mod batch;
mod comments;
mod context;
mod guards;
mod job;
mod manager;
mod run;
mod session;
pub(crate) mod target;
#[cfg(test)]
mod tests;
mod tools;

pub use manager::ReviewManager;

use batch::*;
use context::*;
use guards::*;
use job::*;
use run::*;
use session::*;
use tools::*;

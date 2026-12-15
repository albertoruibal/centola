use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use git_centola_types::{
    AgentSettings, ReviewChanges, ReviewComment, ReviewCommentStage, ReviewCommentStatus,
    ReviewFile, ReviewJob, ReviewJobState, ReviewOutputKind, ReviewOutputSegment, ReviewPromptStep,
    ReviewRule, ReviewSession, ReviewSessionView, ReviewTraceStep,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::agent::reviewer::comments::comment_from_tool;
use crate::agent::sandbox::{Sandbox, SandboxRuntime};
use crate::agent::sessions::{now_ms, read, write};
use crate::agent::tools::{
    ChatMessage, MAX_TOKEN_DRIFT, estimate_tokens, matches_any_glob, message_tokens,
    messages_tokens, summarize_result,
};
use crate::agent::workspace::AgentWorkspace;
use crate::ai::{ChatError, CompletionResult, CompletionUsage, chat_completion};
use crate::config::StoredProvider;
use crate::engine::loop_utils::{
    MAX_REPEAT_PERIOD, MAX_REPEAT_ROUNDS, MAX_SIGNATURE_OCCURRENCES, call_key, looks_repeated,
    messages_from_prompt, prune_messages, repeats_cycle, round_signature, signature_occurrences,
    to_wire,
};
use crate::error::BackendError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchCheckpoint {
    pub batch_index: usize,
    pub messages: Vec<ChatMessage>,
    pub step: usize,
}

/// Frozen runtime settings for the reviewer's worktree and sandbox.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewSandboxConfig {
    pub enabled: bool,
    pub dockerfile: String,
    pub runtime: SandboxRuntime,
    pub network_allowed: bool,
    pub mount_git: bool,
    pub exec_timeout_ms: u64,
    pub worktree_root: Option<PathBuf>,
}

impl ReviewSandboxConfig {
    pub fn from_settings(settings: &AgentSettings, runtime: SandboxRuntime) -> Self {
        Self {
            enabled: true,
            dockerfile: settings.dockerfile.clone(),
            runtime,
            network_allowed: settings.docker_network,
            mount_git: settings.mount_git_in_container,
            exec_timeout_ms: settings.exec_timeout_ms,
            worktree_root: settings.worktree_root.clone(),
        }
    }

    #[cfg(test)]
    pub fn disabled(root: Option<PathBuf>) -> Self {
        Self {
            enabled: false,
            dockerfile: String::new(),
            runtime: SandboxRuntime::Docker,
            network_allowed: false,
            mount_git: false,
            exec_timeout_ms: 120_000,
            worktree_root: root,
        }
    }

    pub fn worktree_root(&self) -> Option<&Path> {
        self.worktree_root.as_deref()
    }
}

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

fn to_stored_session(session: &StoredReviewSession) -> Option<git_centola_types::StoredSession> {
    let value = serde_json::to_value(session).ok()?;
    let mut object = value.as_object()?.clone();
    let id = object.remove("id")?.as_str()?.to_owned();
    let repo_path = object.remove("repoPath")?.as_str()?.to_owned();
    let created_at = object.remove("createdAt")?.as_u64()?;
    let updated_at = object.remove("updatedAt")?.as_u64()?;
    object.insert("kind".to_owned(), Value::String("review".to_owned()));
    Some(git_centola_types::StoredSession {
        id,
        repo_path: PathBuf::from(repo_path),
        created_at,
        updated_at,
        content: object,
    })
}

fn from_stored_session(stored: &git_centola_types::StoredSession) -> Option<StoredReviewSession> {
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

fn run_blocking(task: impl FnOnce()) {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(task);
        }
        _ => task(),
    }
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

use crate::agent::model_log::*;

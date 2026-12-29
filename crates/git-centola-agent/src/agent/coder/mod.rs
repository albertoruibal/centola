use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use git_centola_types::{
    AgentAnswer, AgentImage, AgentJob, AgentJobState, AgentLogExport, AgentPromptStep,
    AgentQuestion, AgentTaskMode, AgentTodo, AgentTodoStatus, AgentTurn, AgentTurnRole,
    DEFAULT_CONTEXT_BUDGET_PERCENT, ReviewTraceStep, StoredSession,
};

#[cfg(test)]
use git_centola_types::ReviewOutputKind;

use crate::agent::coder::tools::{
    AgentToolContext, AgentToolOutcome, AskUserRequest, tool_definitions_with_git,
};
use crate::agent::engine::budget::prompt_budget;
use crate::agent::engine::guards::{MAX_CAPPED_ROUNDS, MAX_EMPTY_SEARCHES, MAX_TYPO_READ_RETRIES};
use crate::agent::engine::run::chat_error;
use crate::agent::plugins::FunctionPlugins;
use crate::agent::sandbox::{Sandbox, SandboxRuntime};
use crate::agent::sessions;
use crate::agent::tools::{ChatImage, ChatMessage, summarize_result, truncate_head_tail};
use crate::agent::workspace::AgentWorkspace;
use crate::ai::ChatError;
use crate::config::StoredProvider;
use crate::engine::loop_utils::{LoopDetector, call_key, prune_messages};
use crate::error::BackendError;

const CHECKPOINT_VERSION: u32 = 1;
const DIFF_PREVIEW_CHARS: usize = 4_000;
const ROUND_LIMIT_NUDGE: &str = "The run reached its round or time limit. Exploration is over: only finish and ask_user are executable now. Call finish with a summary of what changed, which checks ran, and any remaining risk; if a decision blocks you, call ask_user first.";
const PLAN_MAX_ROUNDS: u32 = 24;
const PLAN_MAX_LLM_MS: u64 = 5 * 60 * 1000;
const PLAN_ROUND_LIMIT_NUDGE: &str = "The plan reached its round or time limit. Exploration is over: only finish and ask_user are executable now. Call finish with the concrete implementation plan; if a decision blocks the plan, call ask_user first. Do not run more commands.";
const ASK_MAX_ROUNDS: u32 = 24;
const ASK_MAX_LLM_MS: u64 = 5 * 60 * 1000;
const ASK_ROUND_LIMIT_NUDGE: &str = "The answer reached its round or time limit. Exploration is over: only finish and ask_user are executable now. Call finish with the answer from what you have found; if a decision blocks the answer, call ask_user first. Do not run more commands.";
const BUILD_PROGRESS_ROUNDS: usize = 24;
const BUILD_PROGRESS_LLM_MS: u64 = 3 * 60 * 1000;
const BUILD_PROGRESS_NUDGE: &str = "You have spent many inspection rounds without changing the worktree. Make the requested change now, or call finish if no change is needed; do not keep re-reading the same files.";
const BUILD_MUTATION_NUDGE: &str = "Stop exploring: enough context has been gathered. Call edit_file or write_file to make the change now, or finish if no change is needed.";
const BUILD_POLL_GUARD_NUDGE: &str = "Repeated shell timeouts or background log polling were detected. Stop backgrounding commands and polling logs; run bounded foreground commands, make the change, and finish.";
const TEXT_NUDGE: &str =
    "Continue by calling a tool (or finish when the task is complete). Do not answer in prose.";
pub const REBASE_CONFLICT_PROMPT: &str = "The rebase of this scratch branch onto the repository's current HEAD stopped with merge conflicts. Resolve every conflict marker in the worktree while preserving both the repository's changes and the coder's intended changes. Run the checks you need, then call rebase_continue. If more conflicts appear, resolve them and call rebase_continue again until it reports the rebase completed, then call finish with a summary of the conflict resolution. Do not call finish before the rebase completes.";
/// Prompt used when the automatic pre-run rebase of the scratch branch onto
/// the current base stopped on conflicts, so the session resolves them before
/// implementing.
pub const REBASE_BEFORE_START_PROMPT: &str = "Before implementing, rebase this scratch branch onto the repository's current base. The automatic rebase stopped with merge conflicts: resolve every conflict marker in the worktree while preserving both the repository's changes and the coder's intended changes, then call rebase_continue until it reports the rebase completed. Only then continue with the task and call finish when the implementation is complete.";

/// Chat note appended after the coder result is rebased and merged into HEAD.
pub const MERGED_MESSAGE: &str = "The changes were merged into the repository.";
const REBASE_NUDGE: &str = "The rebase is still in progress. Resolve the conflict markers, call rebase_continue, and only call finish after it reports the rebase completed.";
/// Maximum rebase -> conflict-fix -> merge attempts for one integration run.
pub(super) const MAX_REBASE_MERGE_ATTEMPTS: u32 = 5;
/// Prompt for a session started with `fix_conflicts`: the repository's own
/// checkout is stopped on an interrupted merge, rebase, cherry-pick or revert.
pub const CONFLICT_FIX_PROMPT: &str = "The {operation} in this repository stopped with merge conflicts in: {paths}. Resolve every conflict marker in every one of those files, preserving the intent of both sides and the surrounding code. Do not commit, abort, or skip the operation yourself. Run the checks you need, then call continue_operation (it stages the unmerged files for you). If more conflicts appear, resolve them and call continue_operation again until it reports the operation completed, then call finish with a summary of the conflict resolution. Do not call finish while the {operation} is still in progress.";
/// Nudge used when a live session stopped on an unfinished operation.
pub const CONFLICT_NUDGE: &str = "A merge, rebase, cherry-pick, or revert is still in progress. Resolve and stage every remaining conflict, call continue_operation, and only call finish after it reports the operation completed.";

/// Build the conflict-fix task for an in-progress operation.
pub fn conflict_fix_task(operation: git_centola_types::OperationKind, paths: &[String]) -> String {
    let operation = match operation {
        git_centola_types::OperationKind::Merge => "merge",
        git_centola_types::OperationKind::CherryPick => "cherry-pick",
        git_centola_types::OperationKind::Revert => "revert",
        git_centola_types::OperationKind::Rebase => "rebase",
    };
    let paths = if paths.is_empty() {
        "(run `git diff --name-only --diff-filter=U` to list them)".to_owned()
    } else {
        paths.join(", ")
    };
    CONFLICT_FIX_PROMPT
        .replace("{operation}", operation)
        .replace("{paths}", &paths)
}

pub(super) async fn current_head_commit(
    repo: &Path,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let output = crate::exec::run_git_checked(
        repo,
        &[
            "rev-parse".to_owned(),
            "--verify".to_owned(),
            "HEAD^{commit}".to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(output.stdout.trim().to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentLimits {
    pub max_rounds: u32,
    pub max_llm_ms: u64,
    pub max_capped_rounds: u32,
    pub max_empty_searches: u32,
    pub max_typo_reads: u32,
    pub max_questions: u32,
}

impl Default for AgentLimits {
    fn default() -> Self {
        Self {
            max_rounds: 512,
            max_llm_ms: 3600 * 60 * 1000,
            max_capped_rounds: MAX_CAPPED_ROUNDS,
            max_empty_searches: MAX_EMPTY_SEARCHES as u32,
            max_typo_reads: MAX_TYPO_READ_RETRIES as u32,
            max_questions: 12,
        }
    }
}

fn default_context_budget_percent() -> u32 {
    DEFAULT_CONTEXT_BUDGET_PERCENT
}

fn default_include_instructions() -> bool {
    git_centola_types::DEFAULT_INCLUDE_INSTRUCTIONS
}

/// Everything frozen at job start (settings changes mid-run must not mutate an
/// in-flight run).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRunConfig {
    pub job_id: String,
    pub repo: PathBuf,
    pub base_ref: String,
    /// The moving ref the base was resolved from (e.g. `HEAD` or a branch).
    /// Re-resolved before a paused/finished session starts implementing so the
    /// worktree is rebased onto whatever the branch points at now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_ref_spec: Option<String>,
    pub mode: AgentTaskMode,
    pub task: String,
    /// Images attached to the task prompt.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<AgentImage>,
    pub worktree_root: Option<PathBuf>,
    pub dockerfile: String,
    pub network_allowed: bool,
    pub use_docker: bool,
    /// Run in the repository's own checkout instead of a scratch worktree.
    /// Used by conflict-fix sessions, whose in-progress operation only exists
    /// in the live checkout, and by opt-in main-worktree sessions.
    #[serde(default)]
    pub live: bool,
    /// Run in the repository's main worktree with writable git access.
    #[serde(default)]
    pub main_worktree: bool,
    /// This session resolves conflicts for an in-progress merge, rebase,
    /// cherry-pick, or revert. Shares the main-worktree mode.
    #[serde(default)]
    pub conflict_fix: bool,
    #[serde(default)]
    pub runtime: SandboxRuntime,
    #[serde(default)]
    pub memory_mb: u64,
    #[serde(default)]
    pub cpus: u32,
    #[serde(default)]
    pub tmpfs_mb: u64,
    /// Share the host GPUs with the sandbox container.
    #[serde(default)]
    pub gpu: bool,
    /// Allow Docker commands inside the sandbox by mounting the host Docker
    /// socket.
    #[serde(default)]
    pub docker_in_docker: bool,
    /// Publish a VNC server from the sandbox container on a unique loopback
    /// port and show the VNC viewer tab for this session.
    #[serde(default)]
    pub vnc_enabled: bool,
    pub exec_timeout_ms: u64,
    pub tool_result_chars: usize,
    pub test_command: Option<String>,
    pub question_timeout_ms: u64,
    #[serde(default = "default_context_budget_percent")]
    pub context_budget_percent: u32,
    /// Include repository instruction files (AGENTS.md, CLAUDE.md, GEMINI.md,
    /// .cursorrules, and similar) from the worktree root in the coder system
    /// prompt. Enabled by default.
    #[serde(default = "default_include_instructions")]
    pub include_instructions: bool,
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Automatically rebase and fast-forward merge when the run finishes.
    #[serde(default)]
    pub merge_on_finish: bool,
    pub limits: AgentLimits,
}

pub struct AgentDeps {
    pub config: AgentRunConfig,
    pub provider: StoredProvider,
    pub api_key: String,
    pub workspace: AgentWorkspace,
    pub sandbox: Option<Sandbox>,
    pub checkpoint: Option<AgentCheckpoint>,
    pub handle: Arc<AgentHandle>,
    pub plugins: FunctionPlugins,
}

/// A queued follow-up prompt with its attached images. Sessions written before
/// images existed stored plain strings; deserialization accepts both forms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentPrompt {
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<AgentImage>,
}

impl AgentPrompt {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            images: Vec::new(),
        }
    }
}

impl<'de> Deserialize<'de> for AgentPrompt {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Text(String),
            Full {
                text: String,
                #[serde(default)]
                images: Vec<AgentImage>,
            },
        }
        Ok(match Repr::deserialize(deserializer)? {
            Repr::Text(text) => Self {
                text,
                images: Vec::new(),
            },
            Repr::Full { text, images } => Self { text, images },
        })
    }
}

pub(super) fn chat_images(images: &[AgentImage]) -> Vec<ChatImage> {
    images
        .iter()
        .map(|image| ChatImage {
            media_type: image.media_type.clone(),
            data: image.data.clone(),
        })
        .collect()
}

mod checkpoint;
mod handle;
mod instructions;
mod loop_helpers;
mod manager;
mod merge;
mod policy;
mod run;
#[cfg(test)]
mod tests;
mod tools;

pub use manager::{AgentManager, RebaseMergeStart};

use checkpoint::*;
use handle::*;
use loop_helpers::*;
use merge::*;
use policy::*;
use run::*;

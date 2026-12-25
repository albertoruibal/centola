use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use git_centola_types::{
    AgentAnswer, AgentJob, AgentJobState, AgentLogExport, AgentPromptStep, AgentQuestion,
    AgentTaskMode, AgentTodo, AgentTodoStatus, AgentTurn, AgentTurnRole, ReviewTraceStep,
    StoredSession,
};

#[cfg(test)]
use git_centola_types::ReviewOutputKind;

use crate::agent::coder::tools::{
    AgentToolContext, AgentToolOutcome, AskUserRequest, tool_definitions,
};
use crate::agent::engine::budget::prompt_budget;
use crate::agent::engine::guards::{MAX_CAPPED_ROUNDS, MAX_EMPTY_SEARCHES, MAX_TYPO_READ_RETRIES};
use crate::agent::engine::run::chat_error;
use crate::agent::plugins::FunctionPlugins;
use crate::agent::sandbox::{Sandbox, SandboxRuntime};
use crate::agent::sessions;
use crate::agent::tools::{ChatMessage, summarize_result, truncate_head_tail};
use crate::agent::workspace::AgentWorkspace;
use crate::ai::ChatError;
use crate::config::StoredProvider;
use crate::engine::loop_utils::{LoopDetector, call_key, prune_messages};
use crate::error::BackendError;

const CHECKPOINT_VERSION: u32 = 1;
const DIFF_PREVIEW_CHARS: usize = 4_000;
const ROUND_LIMIT_NUDGE: &str = "The run reached its round or time limit. Exploration is over: only finish is executable now. Call finish with a summary of what changed, which checks ran, and any remaining risk.";
const PLAN_MAX_ROUNDS: u32 = 24;
const PLAN_MAX_LLM_MS: u64 = 5 * 60 * 1000;
const PLAN_ROUND_LIMIT_NUDGE: &str = "The plan reached its round or time limit. Exploration is over: only finish is executable now. Call finish with the concrete implementation plan; do not run more commands.";
const ASK_MAX_ROUNDS: u32 = 24;
const ASK_MAX_LLM_MS: u64 = 5 * 60 * 1000;
const ASK_ROUND_LIMIT_NUDGE: &str = "The answer reached its round or time limit. Exploration is over: only finish is executable now. Call finish with the answer from what you have found; do not run more commands.";
const BUILD_PROGRESS_ROUNDS: usize = 24;
const BUILD_PROGRESS_LLM_MS: u64 = 3 * 60 * 1000;
const BUILD_PROGRESS_NUDGE: &str = "You have spent many inspection rounds without changing the worktree. Make the requested change now, or call finish if no change is needed; do not keep re-reading the same files.";
const BUILD_MUTATION_NUDGE: &str = "Stop exploring: enough context has been gathered. Call edit_file or write_file to make the change now, or finish if no change is needed.";
const BUILD_POLL_GUARD_NUDGE: &str = "Repeated shell timeouts or background log polling were detected. Stop backgrounding commands and polling logs; run bounded foreground commands, make the change, and finish.";
/// Message-token budget for coder prompts on small/medium context windows.
/// Prefill is amortized by server-side prefix caching, so the cap exists to
/// keep estimation drift manageable, not to save wall time; large windows can
/// pay for more in-prompt history (fewer compaction-erased reads) and use
/// [`LARGE_CODER_PROMPT_TOKENS`] instead.
pub(super) const MAX_CODER_PROMPT_TOKENS: usize = 16 * 1024;
/// Prompt budget for windows of [`LARGE_CODER_WINDOW`] tokens and above.
pub(super) const LARGE_CODER_PROMPT_TOKENS: usize = 64 * 1024;
/// Context sizes that qualify for the large prompt budget: past 32k the
/// window spends enough headroom on history that erasing tool results is
/// avoidable (strictly greater, matching the compaction-trigger threshold
/// semantics chosen for '>32k').
pub(super) const LARGE_CODER_WINDOW: usize = 32 * 1024;
const TEXT_NUDGE: &str =
    "Continue by calling a tool (or finish when the task is complete). Do not answer in prose.";
pub const REBASE_CONFLICT_PROMPT: &str = "The rebase of this scratch branch onto the repository's current HEAD stopped with merge conflicts. Resolve every conflict marker in the worktree while preserving both the repository's changes and the coder's intended changes. Run the checks you need, then call rebase_continue. If more conflicts appear, resolve them and call rebase_continue again until it reports the rebase completed, then call finish with a summary of the conflict resolution. Do not call finish before the rebase completes.";
/// Prompt used when the automatic pre-run rebase of the scratch branch onto
/// the current base stopped on conflicts, so the session resolves them before
/// implementing.
pub const REBASE_BEFORE_START_PROMPT: &str = "Before implementing, rebase this scratch branch onto the repository's current base. The automatic rebase stopped with merge conflicts: resolve every conflict marker in the worktree while preserving both the repository's changes and the coder's intended changes, then call rebase_continue until it reports the rebase completed. Only then continue with the task and call finish when the implementation is complete.";
const REBASE_NUDGE: &str = "The rebase is still in progress. Resolve the conflict markers, call rebase_continue, and only call finish after it reports the rebase completed.";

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
    pub worktree_root: Option<PathBuf>,
    pub dockerfile: String,
    pub network_allowed: bool,
    pub use_docker: bool,
    #[serde(default)]
    pub runtime: SandboxRuntime,
    #[serde(default)]
    pub memory_mb: u64,
    pub exec_timeout_ms: u64,
    pub tool_result_chars: usize,
    pub test_command: Option<String>,
    pub question_timeout_ms: u64,
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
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

mod checkpoint;
mod handle;
mod loop_helpers;
mod manager;
mod policy;
mod run;
#[cfg(test)]
mod tests;
mod tools;

pub use manager::AgentManager;

use checkpoint::*;
use handle::*;
use loop_helpers::*;
use policy::*;
use run::*;

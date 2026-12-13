use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use git_centola_types::{AgentOption, AgentTodo, AgentTodoStatus};

use crate::agent::docker::DockerSandbox;
use crate::agent::tools::{
    ToolCall, ToolDefinition, glob_matches, missing_path_result, safe_repo_path, truncate_head_tail,
};
use crate::agent::workspace::AgentWorkspace;
use crate::error::BackendError;
use crate::exec::{run_git, run_git_checked};

/// Everything a tool call needs from the running job.
pub struct AgentToolContext<'a> {
    pub workspace: &'a AgentWorkspace,
    pub sandbox: Option<&'a DockerSandbox>,
    pub exec_timeout_ms: u64,
    pub tool_result_chars: usize,
}

/// A request to ask the human a question; the job loop fills in the persisted
/// ids when it parks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskUserRequest {
    pub prompt: String,
    pub options: Vec<AgentOption>,
    pub allow_free_text: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentToolOutcome {
    Result(String),
    Finish { summary: String },
    AskUser(AskUserRequest),
    UpdateTodos(Vec<AgentTodo>),
}

mod definitions;
mod edit;
mod execute;
mod files;
mod paths;
#[cfg(test)]
mod tests;

pub use definitions::tool_definitions;
pub use execute::execute;

use edit::*;
use files::*;
use paths::*;

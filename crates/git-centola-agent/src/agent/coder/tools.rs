use tokio_util::sync::CancellationToken;

use git_centola_types::{AgentOption, AgentTodo};

/// Everything a tool call needs from the running job.
pub type AgentToolContext<'a> = crate::agent::harness::HarnessToolContext<'a>;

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
    Finish {
        summary: String,
    },
    AskUser(AskUserRequest),
    UpdateTodos(Vec<AgentTodo>),
    RebaseFinished {
        base: String,
        commits: Vec<String>,
        diff: String,
    },
    /// A cherry-pick, merge, revert or rebase in the session's working tree
    /// was continued to completion.
    OperationFinished {
        operation: git_centola_types::OperationKind,
        base: String,
        commits: Vec<String>,
        diff: String,
    },
}

mod definitions;
mod execute;
#[cfg(test)]
mod tests;

pub use definitions::tool_definitions_with_git;
pub use execute::execute;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::agent::sandbox::Sandbox;
use crate::agent::tools::{glob_matches, missing_path_result, safe_repo_path, truncate_head_tail};
use crate::agent::workspace::AgentWorkspace;
use crate::error::BackendError;
use crate::exec::{run_git, run_git_checked};

/// Everything a shared worktree tool call needs from the running harness.
pub struct HarnessToolContext<'a> {
    pub workspace: &'a AgentWorkspace,
    pub sandbox: Option<&'a Sandbox>,
    pub exec_timeout_ms: u64,
    pub tool_result_chars: usize,
}

mod definitions;
mod edit;
mod files;
mod paths;

pub use definitions::common_tool_definitions;
pub(crate) use paths::{bool_field, non_empty_string, string_field, usize_field};
use paths::{
    ensure_existing_ancestor_under, prepare_write_path, read_no_follow, resolve_existing,
    write_no_follow,
};

/// Execute one shared worktree tool call. Returns `Ok(None)` when `name` is
/// harness-specific so the caller can dispatch its own tools.
pub async fn execute_common(
    context: &HarnessToolContext<'_>,
    name: &str,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<Option<String>, BackendError> {
    let text = match name {
        "list_files" => files::list_files(context, args, cancel).await?,
        "read_file" => files::read_file(context, args, cancel).await?,
        "search_code" => files::search_code(context, args, cancel).await?,
        "git_log" => files::git_log(context, args, cancel).await?,
        "show_commit" => files::show_commit(context, args, cancel).await?,
        "write_file" => edit::write_file(context, args)?,
        "edit_file" => edit::edit_file(context, args)?,
        "bash" => edit::bash(context, args).await?,
        _ => return Ok(None),
    };
    Ok(Some(truncate_head_tail(&text, context.tool_result_chars)))
}

/// Whether `name` is one of the shared worktree tools.
pub fn is_common_tool(name: &str) -> bool {
    matches!(
        name,
        "list_files"
            | "read_file"
            | "search_code"
            | "git_log"
            | "show_commit"
            | "write_file"
            | "edit_file"
            | "bash"
    )
}

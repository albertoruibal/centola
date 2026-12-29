use git_centola_types::AgentTaskMode;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::agent::plugins::{FunctionPlugins, PluginContext};
use crate::agent::sandbox::Sandbox;
use crate::agent::tools::{glob_matches, missing_path_result, safe_repo_path, truncate_head_tail};
use crate::agent::workspace::AgentWorkspace;
use crate::error::BackendError;
use crate::exec::{run_git, run_git_checked};

/// Everything a shared worktree tool call needs from the running harness.
pub struct HarnessToolContext<'a> {
    pub workspace: &'a AgentWorkspace,
    pub sandbox: Option<&'a Sandbox>,
    pub plugins: &'a FunctionPlugins,
    pub exec_timeout_ms: u64,
    pub tool_result_chars: usize,
    pub mode: Option<AgentTaskMode>,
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
        _ => match context
            .plugins
            .execute_with_context(
                name,
                args,
                cancel,
                PluginContext {
                    sandbox: context.sandbox,
                    exec_timeout_ms: context.exec_timeout_ms,
                    workspace_root: Some(&context.workspace.root),
                },
            )
            .await?
        {
            Some(text) => text,
            None => return Ok(None),
        },
    };
    Ok(Some(truncate_head_tail(&text, context.tool_result_chars)))
}

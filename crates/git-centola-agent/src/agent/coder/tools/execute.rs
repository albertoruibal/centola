use std::collections::HashSet;

use serde_json::Value;

use super::*;
use crate::agent::coder::policy::read_only_bash_refusal;
use crate::agent::harness::{self, non_empty_string};
use crate::agent::tools::{ToolCall, truncate_head_tail};
use crate::error::BackendError;

pub async fn execute(
    context: &AgentToolContext<'_>,
    call: &ToolCall,
    cancel: &CancellationToken,
) -> Result<AgentToolOutcome, BackendError> {
    match call.name.as_str() {
        "finish" => {
            if context
                .workspace
                .rebase_in_progress()
                .await
                .unwrap_or(false)
            {
                return Ok(AgentToolOutcome::Result(
                    "error: a rebase is still in progress; resolve the conflicts and call rebase_continue before finish"
                        .to_owned(),
                ));
            }
            if let Some(operation) = context
                .workspace
                .operation_in_progress()
                .await
                .unwrap_or(None)
            {
                return Ok(AgentToolOutcome::Result(format!(
                    "error: a {} is still in progress; resolve and stage the conflicts and call continue_operation before finish",
                    operation_label(operation)
                )));
            }
            let summary = non_empty_string(&call.args, "summary")?;
            return Ok(AgentToolOutcome::Finish {
                summary: summary.to_owned(),
            });
        }
        "ask_user" if context.plugins.provides("ask_user") => return ask_user(&call.args),
        "todo_write" => return todo_write(&call.args),
        _ => {}
    }

    if call.name == "bash"
        && let Some(mode) = context.mode
        && mode.is_read_only()
        && let Some(command) = call.args.get("command").and_then(Value::as_str)
        && let Some(refusal) = read_only_bash_refusal(mode, command)
    {
        return Ok(AgentToolOutcome::Result(refusal));
    }

    if let Some(text) = harness::execute_common(context, &call.name, &call.args, cancel).await? {
        return Ok(AgentToolOutcome::Result(text));
    }

    let text = match call.name.as_str() {
        "scratch_commit" => {
            if context.workspace.is_live() {
                return Ok(AgentToolOutcome::Result(
                    "scratch_commit is unavailable in the main worktree; use git commit for commits"
                        .to_owned(),
                ));
            }
            if context.workspace.rebase_in_progress().await? {
                return Err(BackendError::Conflict(
                    "a rebase is in progress; resolve conflicts and call rebase_continue"
                        .to_owned(),
                ));
            }
            if let Some(operation) = context.workspace.operation_in_progress().await? {
                return Err(BackendError::Conflict(format!(
                    "a {} is in progress; resolve and stage the conflicts and call continue_operation",
                    operation_label(operation)
                )));
            }
            let message = non_empty_string(&call.args, "message")?;
            match context.workspace.commit_all(message).await? {
                Some(sha) => format!("committed {sha}"),
                None => "nothing to commit".to_owned(),
            }
        }
        "continue_operation" => {
            match context.workspace.continue_operation(cancel).await? {
                crate::agent::workspace::ContinueOperationOutcome::Completed {
                    operation,
                    base,
                } => {
                    // Stage nothing more: the session already staged the
                    // resolution and git recorded the operation's own commit(s).
                    let commits = context.workspace.commits_from(&base).await?;
                    let diff = context.workspace.diff_from(&base).await?;
                    return Ok(AgentToolOutcome::OperationFinished {
                        operation,
                        base,
                        commits,
                        diff,
                    });
                }
                crate::agent::workspace::ContinueOperationOutcome::Conflict { paths } => {
                    if paths.is_empty() {
                        "conflicts remain; resolve them and call continue_operation again"
                            .to_owned()
                    } else {
                        format!("conflicts remain in: {}", paths.join(", "))
                    }
                }
                crate::agent::workspace::ContinueOperationOutcome::StillInProgress {
                    operation,
                } => format!(
                    "the {} is still in progress; resolve and stage the remaining files and call continue_operation again",
                    operation_label(operation)
                ),
                crate::agent::workspace::ContinueOperationOutcome::NothingInProgress => {
                    "no merge, rebase, cherry-pick, or revert is in progress".to_owned()
                }
            }
        }
        "rebase_continue" => match context.workspace.continue_rebase(cancel).await? {
            crate::agent::workspace::ContinueRebaseOutcome::Completed { target } => {
                let commits = context.workspace.commits_from(&target).await?;
                let diff = context.workspace.diff_from(&target).await?;
                return Ok(AgentToolOutcome::RebaseFinished {
                    base: target,
                    commits,
                    diff,
                });
            }
            crate::agent::workspace::ContinueRebaseOutcome::Conflict { paths } => {
                if paths.is_empty() {
                    "rebase is still in progress; resolve any conflicts and call rebase_continue again".to_owned()
                } else {
                    format!("rebase conflicts remain in: {}", paths.join(", "))
                }
            }
        },
        other => format!("(unknown tool: {other})"),
    };
    Ok(AgentToolOutcome::Result(truncate_head_tail(
        &text,
        context.tool_result_chars,
    )))
}

fn operation_label(operation: git_centola_types::OperationKind) -> &'static str {
    match operation {
        git_centola_types::OperationKind::Merge => "merge",
        git_centola_types::OperationKind::CherryPick => "cherry-pick",
        git_centola_types::OperationKind::Revert => "revert",
        git_centola_types::OperationKind::Rebase => "rebase",
    }
}

fn todo_write(args: &Value) -> Result<AgentToolOutcome, BackendError> {
    let items = args
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| BackendError::InvalidInput("missing items".to_owned()))?;
    if items.is_empty() || items.len() > 20 {
        return Err(BackendError::InvalidInput(
            "todo_write needs 1..=20 items".to_owned(),
        ));
    }
    let mut todos = Vec::with_capacity(items.len());
    for item in items {
        let text = non_empty_string(item, "text")?;
        let status = match item.get("status").and_then(Value::as_str) {
            Some("pending") => git_centola_types::AgentTodoStatus::Pending,
            Some("in_progress") => git_centola_types::AgentTodoStatus::InProgress,
            Some("done") => git_centola_types::AgentTodoStatus::Done,
            Some(other) => {
                return Err(BackendError::InvalidInput(format!(
                    "unknown todo status {other:?}"
                )));
            }
            None => {
                return Err(BackendError::InvalidInput(
                    "todo item is missing status".to_owned(),
                ));
            }
        };
        todos.push(git_centola_types::AgentTodo {
            text: text.to_owned(),
            status,
        });
    }
    Ok(AgentToolOutcome::UpdateTodos(todos))
}

fn ask_user(args: &Value) -> Result<AgentToolOutcome, BackendError> {
    let prompt = non_empty_string(args, "question")?;
    let options = args
        .get("options")
        .and_then(Value::as_array)
        .ok_or_else(|| BackendError::InvalidInput("missing options".to_owned()))?;
    if !(2..=5).contains(&options.len()) {
        return Err(BackendError::InvalidInput(
            "ask_user needs 2..=5 options".to_owned(),
        ));
    }
    let mut labels = HashSet::new();
    let mut parsed = Vec::with_capacity(options.len());
    for option in options {
        let label = non_empty_string(option, "label")?;
        if !labels.insert(label.to_owned()) {
            return Err(BackendError::InvalidInput(format!(
                "duplicate option label {label:?}"
            )));
        }
        let description = option
            .get("description")
            .and_then(Value::as_str)
            .filter(|description| !description.trim().is_empty())
            .map(ToOwned::to_owned);
        parsed.push(AgentOption {
            label: label.to_owned(),
            description,
        });
    }
    let allow_free_text = args
        .get("allow_free_text")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    Ok(AgentToolOutcome::AskUser(AskUserRequest {
        prompt: prompt.to_owned(),
        options: parsed,
        allow_free_text,
    }))
}

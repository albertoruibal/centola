use super::*;

pub async fn execute(
    context: &AgentToolContext<'_>,
    call: &ToolCall,
    cancel: &CancellationToken,
) -> Result<AgentToolOutcome, BackendError> {
    match call.name.as_str() {
        "finish" => {
            let summary = non_empty_string(&call.args, "summary")?;
            return Ok(AgentToolOutcome::Finish {
                summary: summary.to_owned(),
            });
        }
        "ask_user" => return ask_user(&call.args),
        "todo_write" => return todo_write(&call.args),
        _ => {}
    }

    let text = match call.name.as_str() {
        "list_files" => list_files(context, &call.args, cancel).await?,
        "read_file" => read_file(context, &call.args, cancel).await?,
        "search_code" => search_code(context, &call.args, cancel).await?,
        "git_log" => git_log(context, &call.args, cancel).await?,
        "show_commit" => show_commit(context, &call.args, cancel).await?,
        "write_file" => write_file(context, &call.args)?,
        "edit_file" => edit_file(context, &call.args)?,
        "bash" => bash(context, &call.args).await?,
        "scratch_commit" => {
            let message = non_empty_string(&call.args, "message")?;
            match context.workspace.commit_all(message).await? {
                Some(sha) => format!("committed {sha}"),
                None => "nothing to commit".to_owned(),
            }
        }
        other => format!("(unknown tool: {other})"),
    };
    Ok(AgentToolOutcome::Result(truncate_head_tail(
        &text,
        context.tool_result_chars,
    )))
}

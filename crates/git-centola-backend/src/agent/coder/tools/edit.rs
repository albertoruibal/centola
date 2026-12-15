use super::*;

pub(super) fn write_file(
    context: &AgentToolContext<'_>,
    args: &Value,
) -> Result<String, BackendError> {
    let rel = non_empty_string(args, "path")?;
    let content = string_field(args, "content")?;
    let (rel, candidate) = prepare_write_path(&context.workspace.root, rel)?;
    write_no_follow(&candidate, content)?;
    let resolved = candidate.canonicalize()?;
    let root_canon = context.workspace.root.canonicalize()?;
    if !resolved.starts_with(&root_canon) {
        return Err(BackendError::InvalidInput(format!(
            "path outside repository: {rel}"
        )));
    }
    Ok(format!("wrote {rel} ({} bytes)", content.len()))
}

pub(super) fn edit_file(
    context: &AgentToolContext<'_>,
    args: &Value,
) -> Result<String, BackendError> {
    let rel = non_empty_string(args, "path")?;
    let old_string = non_empty_string(args, "old_string")?;
    let new_string = string_field(args, "new_string")?;
    let (rel, resolved) = resolve_existing(&context.workspace.root, rel)?;

    let text = read_no_follow(&resolved)?;
    let matches = match_lines(&text, old_string);
    let count = matches.len();
    if count == 0 {
        return Ok(format!(
            "old_string not found in {rel}. Read the file again (exact bytes)."
        ));
    }
    let replace_all = bool_field(args, "replace_all");
    if count > 1 && !replace_all {
        return Ok(format!(
            "old_string matches {count} times at lines {}; include more surrounding context to make it unique, \
             or set replace_all=true to replace every occurrence.",
            line_list(&matches)
        ));
    }
    let replaced = if replace_all { count } else { 1 };
    let edited = &matches[..replaced];
    let places = if replaced == 1 {
        format!("line {}", edited[0])
    } else {
        format!("lines {}", line_list(edited))
    };
    let updated = text.replacen(old_string, new_string, replaced);
    write_no_follow(&resolved, &updated)?;
    Ok(format!(
        "{rel}: applied edit ({replaced} occurrence{} at {places}; {} -> {} bytes)",
        if replaced == 1 { "" } else { "s" },
        old_string.len(),
        new_string.len()
    ))
}

fn match_lines(text: &str, needle: &str) -> Vec<usize> {
    text.match_indices(needle)
        .map(|(offset, _)| text[..offset].bytes().filter(|byte| *byte == b'\n').count() + 1)
        .collect()
}

fn line_list(lines: &[usize]) -> String {
    let shown = lines
        .iter()
        .take(5)
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    if lines.len() > 5 {
        format!("{shown}, …")
    } else {
        shown
    }
}

pub(super) async fn bash(
    context: &AgentToolContext<'_>,
    args: &Value,
) -> Result<String, BackendError> {
    let command = non_empty_string(args, "command")?;
    match context.sandbox {
        Some(sandbox) => Ok(sandbox
            .exec(command, context.exec_timeout_ms, context.tool_result_chars)
            .await?
            .render()),
        None => Ok(
            "bash is unavailable in this run (the docker sandbox is not enabled); use the structured file tools."
                .to_owned(),
        ),
    }
}

pub(super) fn todo_write(args: &Value) -> Result<AgentToolOutcome, BackendError> {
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
            Some("pending") => AgentTodoStatus::Pending,
            Some("in_progress") => AgentTodoStatus::InProgress,
            Some("done") => AgentTodoStatus::Done,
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
        todos.push(AgentTodo {
            text: text.to_owned(),
            status,
        });
    }
    Ok(AgentToolOutcome::UpdateTodos(todos))
}

pub(super) fn ask_user(args: &Value) -> Result<AgentToolOutcome, BackendError> {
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

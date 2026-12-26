use super::*;

pub(super) fn write_file(
    context: &HarnessToolContext<'_>,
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
    context: &HarnessToolContext<'_>,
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
    context: &HarnessToolContext<'_>,
    args: &Value,
) -> Result<String, BackendError> {
    let command = non_empty_string(args, "command")?;
    match context.sandbox {
        Some(sandbox) => Ok(sandbox
            .exec(command, context.exec_timeout_ms, context.tool_result_chars)
            .await?
            .render()),
        None => Ok(
            "bash is unavailable in this run (the sandbox is not enabled); use the structured file tools."
                .to_owned(),
        ),
    }
}

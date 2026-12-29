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
    let (rel, resolved) = resolve_existing(&context.workspace.root, rel)?;

    let original = read_no_follow(&resolved)?;
    if let Some(edits) = args.get("edits") {
        if args.get("old_string").is_some() || args.get("new_string").is_some() {
            return Err(BackendError::InvalidInput(
                "use either edits or old_string/new_string, not both".to_owned(),
            ));
        }
        let edits = edits.as_array().ok_or_else(|| {
            BackendError::InvalidInput("edits must be an array of edit objects".to_owned())
        })?;
        if edits.is_empty() || edits.len() > 50 {
            return Err(BackendError::InvalidInput(
                "edits needs 1..=50 replacement objects".to_owned(),
            ));
        }
        let mut updated = original.clone();
        let mut details = Vec::with_capacity(edits.len());
        for (index, edit) in edits.iter().enumerate() {
            let old_string = non_empty_string(edit, "old_string")?;
            let new_string = string_field(edit, "new_string")?;
            let replace_all = bool_field(edit, "replace_all");
            match apply_edit(&mut updated, old_string, new_string, replace_all) {
                Ok((replaced, places)) => details.push(format!(
                    "#{}: {replaced} occurrence{} at {places}",
                    index + 1,
                    if replaced == 1 { "" } else { "s" }
                )),
                Err(message) => {
                    return Ok(format!(
                        "{rel}: edit #{} not applied ({message}); no changes written.",
                        index + 1
                    ));
                }
            }
        }
        write_no_follow(&resolved, &updated)?;
        return Ok(format!(
            "{rel}: applied {} edits ({}; {} -> {} bytes)",
            edits.len(),
            details.join("; "),
            original.len(),
            updated.len()
        ));
    }

    let old_string = non_empty_string(args, "old_string")?;
    let new_string = string_field(args, "new_string")?;
    let replace_all = bool_field(args, "replace_all");
    let mut updated = original;
    let (replaced, places) = match apply_edit(&mut updated, old_string, new_string, replace_all) {
        Ok(applied) => applied,
        Err(message) => {
            if let Some(details) = message.strip_prefix("old_string not found.") {
                return Ok(format!("old_string not found in {rel}.{details}"));
            }
            return Ok(message);
        }
    };
    write_no_follow(&resolved, &updated)?;
    Ok(format!(
        "{rel}: applied edit ({replaced} occurrence{} at {places}; {} -> {} bytes)",
        if replaced == 1 { "" } else { "s" },
        old_string.len(),
        new_string.len()
    ))
}

fn apply_edit(
    text: &mut String,
    old_string: &str,
    new_string: &str,
    replace_all: bool,
) -> Result<(usize, String), String> {
    let matches = match_lines(text, old_string);
    let count = matches.len();
    if count == 0 {
        return Err(old_string_not_found_message(text, old_string));
    }
    if count > 1 && !replace_all {
        return Err(format!(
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
    *text = text.replacen(old_string, new_string, replaced);
    Ok((replaced, places))
}

fn old_string_not_found_message(text: &str, old_string: &str) -> String {
    let mut message =
        "old_string not found. Read the exact current lines with read_file before editing; \
do not reuse snippets from memory, git show, or sed output."
            .to_owned();
    if let Some(details) = mismatch_details(text, old_string) {
        message.push('\n');
        message.push_str(&details);
    }
    message
}

/// Point at the first line where `old_string` diverges from the closest
/// matching block in the current file, so the model can fix the snippet instead
/// of retrying another stale edit from memory.
fn mismatch_details(text: &str, old_string: &str) -> Option<String> {
    let needle_lines: Vec<&str> = old_string.lines().collect();
    let first_nonempty = needle_lines
        .iter()
        .position(|line| !line.trim().is_empty())?;
    let text_lines: Vec<&str> = text.lines().collect();
    let mut anchors: Vec<usize> = std::iter::once(first_nonempty).collect();
    let mut remaining: Vec<usize> = (0..needle_lines.len())
        .filter(|index| *index != first_nonempty && !needle_lines[*index].trim().is_empty())
        .collect();
    remaining.sort_by_key(|index| std::cmp::Reverse(needle_lines[*index].len()));
    anchors.extend(remaining);

    for anchor_index in anchors {
        let anchor = needle_lines[anchor_index];
        let Some(anchor_line) = text_lines
            .iter()
            .position(|line| *line == anchor)
            .or_else(|| {
                let trimmed = anchor.trim();
                text_lines.iter().position(|line| line.trim() == trimmed)
            })
        else {
            continue;
        };
        let Some(start) = anchor_line.checked_sub(anchor_index) else {
            continue;
        };
        let mut first_difference = None;
        for (offset, expected) in needle_lines.iter().enumerate() {
            let actual = text_lines.get(start + offset).copied();
            if actual != Some(*expected) {
                first_difference = Some((start + offset, *expected, actual));
                break;
            }
        }
        if let Some((line_index, expected, actual)) = first_difference {
            let actual_preview = actual.map_or_else(
                || "<end of file>".to_owned(),
                |line| format!("{}: {}", line_index + 1, preview_line(line)),
            );
            return Some(format!(
                "Closest match starts at line {}. First difference is at line {}:\n  old_string: {}\n  file:       {}",
                start + 1,
                line_index + 1,
                preview_line(expected),
                actual_preview
            ));
        }
    }
    None
}

fn preview_line(line: &str) -> String {
    const MAX_CHARS: usize = 160;
    if line.chars().count() <= MAX_CHARS {
        return line.to_owned();
    }
    let mut preview: String = line.chars().take(MAX_CHARS).collect();
    preview.push('…');
    preview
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

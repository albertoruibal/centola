use std::path::Path;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::*;

pub(super) async fn list_files(
    context: &HarnessToolContext<'_>,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let files = list_worktree_files(&context.workspace.root, cancel).await?;
    let Some(pattern) = args
        .get("pattern")
        .and_then(Value::as_str)
        .filter(|pattern| !pattern.is_empty())
    else {
        return Ok(if files.is_empty() {
            "(no files)".to_owned()
        } else {
            files.join("\n")
        });
    };
    let matched: Vec<&str> = files
        .iter()
        .map(String::as_str)
        .filter(|file| glob_matches(pattern, file))
        .collect();
    Ok(if matched.is_empty() {
        format!("(no files match {pattern})")
    } else {
        matched.join("\n")
    })
}

pub(super) async fn read_file(
    context: &HarnessToolContext<'_>,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let root = &context.workspace.root;
    let rel = safe_repo_path(non_empty_string(args, "path")?)?;
    let root_canon = root.canonicalize()?;
    let candidate = root_canon.join(&rel);
    ensure_existing_ancestor_under(&root_canon, &candidate)?;

    let resolved = match candidate.canonicalize() {
        Ok(resolved) => resolved,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let files = list_worktree_files(root, cancel).await.unwrap_or_default();
            return Ok(missing_path_result(&files, "the worktree", &rel, ""));
        }
        Err(error) => return Err(error.into()),
    };
    if !resolved.starts_with(&root_canon) {
        return Err(BackendError::InvalidInput(format!(
            "path outside repository: {rel}"
        )));
    }

    let text = read_no_follow(&resolved)?;
    let start = usize_field(args, "startLine");
    let end = usize_field(args, "endLine");
    let lines: Vec<&str> = text.split('\n').collect();
    let total = lines.len();
    let from = start.unwrap_or(1).max(1);
    let to = end.unwrap_or(total).min(total);
    if from > to {
        return Ok(String::new());
    }
    Ok(format_line_range(
        &lines,
        from,
        to,
        context.tool_result_chars,
    ))
}

fn format_line_range(lines: &[&str], from: usize, to: usize, max_chars: usize) -> String {
    let max = if max_chars == 0 {
        usize::MAX
    } else {
        max_chars
    };
    let mut out = String::new();
    let mut last = from.saturating_sub(1);
    let mut truncated_line = false;
    for (index, body) in lines.iter().enumerate().take(to).skip(from - 1) {
        let lineno = index + 1;
        let prefix = format!("{lineno}: ");
        let separator = usize::from(!out.is_empty());
        let numbered_len = prefix.chars().count() + body.chars().count() + separator;
        let footer_reserve = if lineno < to {
            format!(
                "\n… showing lines {from}-{lineno} of {to}; call read_file with startLine={} to continue",
                lineno + 1
            )
            .chars()
            .count()
        } else {
            0
        };
        if max != usize::MAX && out.chars().count() + numbered_len + footer_reserve > max {
            if out.is_empty() {
                let footer = if lineno < to {
                    format!(
                        "\n… showing lines {lineno}-{lineno} of {to}; call read_file with startLine={} to continue",
                        lineno + 1
                    )
                } else {
                    String::new()
                };
                let room = max.saturating_sub(
                    footer.chars().count() + prefix.chars().count() + " … [line truncated]".len(),
                );
                if room > 0 {
                    let clipped: String = body.chars().take(room).collect();
                    out.push_str(&prefix);
                    out.push_str(&clipped);
                    out.push_str(" … [line truncated]");
                    last = lineno;
                    truncated_line = true;
                }
            }
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&prefix);
        out.push_str(body);
        last = lineno;
    }
    if last < from {
        return "(no readable lines in the requested range)".to_owned();
    }
    if last < to && !truncated_line {
        out.push_str(&format!(
            "\n… showing lines {from}-{last} of {to}; call read_file with startLine={} to continue",
            last + 1
        ));
    }
    out
}

pub(super) async fn search_code(
    context: &HarnessToolContext<'_>,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let pattern = non_empty_string(args, "pattern")?;
    let mut git_args = vec![
        "grep".to_owned(),
        "--untracked".to_owned(),
        "-I".to_owned(),
        "-n".to_owned(),
    ];
    if bool_field(args, "ignoreCase") {
        git_args.push("-i".to_owned());
    }
    if bool_field(args, "word") {
        git_args.push("-w".to_owned());
    }
    if bool_field(args, "fixedStrings") {
        git_args.push("-F".to_owned());
    }
    if bool_field(args, "filesOnly") {
        git_args.push("-l".to_owned());
    }
    let context_lines = usize_field(args, "context").unwrap_or(0).min(10);
    if context_lines > 0 {
        git_args.push("-C".to_owned());
        git_args.push(context_lines.to_string());
    }
    git_args.push("-e".to_owned());
    git_args.push(pattern.to_owned());
    if let Some(glob) = args
        .get("glob")
        .and_then(Value::as_str)
        .filter(|glob| !glob.is_empty())
    {
        git_args.push("--".to_owned());
        git_args.push(glob.to_owned());
    }

    let output = run_git(&context.workspace.root, &git_args, cancel).await?;
    if output.status.code() == Some(1) {
        return Ok(format!("(no matches for {pattern})"));
    }
    if !output.status.success() {
        let message = output
            .stderr
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("git grep failed")
            .trim();
        return Err(BackendError::InvalidInput(message.to_owned()));
    }
    let max = usize_field(args, "maxResults").unwrap_or(200);
    let text = output
        .stdout
        .lines()
        .take(max)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(if text.is_empty() {
        format!("(no matches for {pattern})")
    } else {
        text
    })
}

pub(super) async fn git_log(
    context: &HarnessToolContext<'_>,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let max = usize_field(args, "max").unwrap_or(20);
    let mut git_args = vec![
        "log".to_owned(),
        "--oneline".to_owned(),
        "-n".to_owned(),
        max.to_string(),
    ];
    if let Some(path) = args
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
    {
        git_args.push("--".to_owned());
        git_args.push(safe_repo_path(path)?);
    }
    let output = run_git_checked(&context.workspace.root, &git_args, cancel).await?;
    Ok(output.stdout)
}

pub(super) async fn show_commit(
    context: &HarnessToolContext<'_>,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let sha = non_empty_string(args, "sha")?;
    if sha.starts_with('-') {
        return Err(BackendError::InvalidInput(format!(
            "invalid commit: {sha:?}"
        )));
    }
    let output = run_git_checked(
        &context.workspace.root,
        &["show".to_owned(), "--stat".to_owned(), sha.to_owned()],
        cancel,
    )
    .await?;
    Ok(output.stdout)
}

pub(super) async fn list_worktree_files(
    root: &Path,
    cancel: &CancellationToken,
) -> Result<Vec<String>, BackendError> {
    let output = run_git_checked(
        root,
        &[
            "ls-files".to_owned(),
            "-z".to_owned(),
            "--cached".to_owned(),
            "--others".to_owned(),
            "--exclude-standard".to_owned(),
        ],
        cancel,
    )
    .await?;
    let mut files: Vec<String> = output
        .stdout
        .split('\0')
        .filter(|path| !path.is_empty())
        .filter(|path| root.join(path).symlink_metadata().is_ok())
        .map(ToOwned::to_owned)
        .collect();
    files.sort();
    Ok(files)
}

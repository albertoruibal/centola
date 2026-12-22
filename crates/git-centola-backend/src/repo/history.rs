use super::*;

pub async fn log(
    path: impl AsRef<Path>,
    limit: usize,
    cancel: &CancellationToken,
) -> Result<Vec<Commit>, BackendError> {
    log_page(path, 0, limit, cancel).await
}

pub async fn log_page(
    path: impl AsRef<Path>,
    skip: usize,
    limit: usize,
    cancel: &CancellationToken,
) -> Result<Vec<Commit>, BackendError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let output = run_git(
        path,
        &[
            "log".to_owned(),
            "--branches".to_owned(),
            "--remotes".to_owned(),
            "--tags".to_owned(),
            "HEAD".to_owned(),
            "--date-order".to_owned(),
            format!("--skip={skip}"),
            format!("--max-count={limit}"),
            "--date=iso-strict".to_owned(),
            "--decorate=full".to_owned(),
            format!("--pretty=format:{COMMIT_FORMAT}"),
        ],
        cancel,
    )
    .await?;

    if !output.status.success() {
        let stderr = output.stderr.to_ascii_lowercase();
        if stderr.contains("does not have any commits yet")
            || stderr.contains("bad default revision")
            || stderr.contains("unknown revision")
        {
            return Ok(Vec::new());
        }
        let code = output.status.code().unwrap_or(-1);
        let message = output
            .stderr
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("git command failed")
            .trim()
            .to_owned();
        return Err(git_centola_types::GitError::new(code, message, output.stderr).into());
    }

    Ok(parse_log(&output.stdout))
}

pub async fn recent_subjects(
    path: impl AsRef<Path>,
    limit: usize,
    cancel: &CancellationToken,
) -> Result<Vec<String>, BackendError> {
    let output = run_git(
        path,
        &[
            "log".to_owned(),
            "-n".to_owned(),
            limit.to_string(),
            "--format=%s".to_owned(),
        ],
        cancel,
    )
    .await?;
    if !output.status.success() {
        return Ok(Vec::new());
    }
    Ok(output
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect())
}

pub async fn commit_details(
    path: impl AsRef<Path>,
    id: &str,
    cancel: &CancellationToken,
) -> Result<CommitDetails, BackendError> {
    validate_commit_id(id)?;
    let path = path.as_ref();
    let commit_output = run_git_checked(
        path,
        &[
            "show".to_owned(),
            "-s".to_owned(),
            "--decorate=full".to_owned(),
            format!("--pretty=format:{COMMIT_FORMAT}"),
            id.to_owned(),
        ],
        cancel,
    )
    .await?;
    let commit = parse_log(&commit_output.stdout)
        .into_iter()
        .next()
        .ok_or_else(|| BackendError::InvalidInput(format!("commit {id} was not found")))?;

    let message = commit_message(path, id, cancel).await?;

    let numstat = run_git_checked(
        path,
        &[
            "show".to_owned(),
            "--format=".to_owned(),
            "--numstat".to_owned(),
            "-z".to_owned(),
            "--find-renames".to_owned(),
            "--first-parent".to_owned(),
            id.to_owned(),
            "--".to_owned(),
        ],
        cancel,
    )
    .await?;

    Ok(CommitDetails {
        commit,
        message,
        files: parse_numstat(&numstat.stdout),
    })
}

pub async fn commit_message(
    path: impl AsRef<Path>,
    id: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    validate_commit_id(id)?;
    let output = run_git_checked(
        path.as_ref(),
        &[
            "show".to_owned(),
            "-s".to_owned(),
            "--format=%B".to_owned(),
            id.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(output.stdout.trim_end().to_owned())
}

pub async fn diff(
    path: impl AsRef<Path>,
    id: &str,
    file_path: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    validate_commit_id(id)?;
    let output = run_git_checked(
        path,
        &[
            "show".to_owned(),
            "--format=".to_owned(),
            "--no-color".to_owned(),
            "--no-ext-diff".to_owned(),
            "--find-renames".to_owned(),
            "--first-parent".to_owned(),
            FULL_DIFF_CONTEXT.to_owned(),
            id.to_owned(),
            "--".to_owned(),
            file_path.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(output.stdout)
}

pub(super) const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

#[cfg(windows)]
pub(super) const NULL_DEVICE: &str = "NUL";
#[cfg(not(windows))]
pub(super) const NULL_DEVICE: &str = "/dev/null";

/// Render diffs with the whole file so viewers can show full context.
pub(crate) const FULL_DIFF_CONTEXT: &str = "--unified=1000000";

/// Render compact hunks for AI prompts so changed lines fit in the budget.
const COMPACT_DIFF_CONTEXT: &str = "--unified=3";

const TRUNCATED_MARKER: &str = "\n… [truncated]";

fn looks_binary(text: &str) -> bool {
    text.as_bytes().iter().take(8000).any(|byte| *byte == 0)
}

pub async fn worktree_patch(
    path: impl AsRef<Path>,
    file_path: &str,
    old_path: Option<&str>,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    worktree_patch_with_context(path, file_path, old_path, FULL_DIFF_CONTEXT, cancel).await
}

async fn worktree_patch_with_context(
    path: impl AsRef<Path>,
    file_path: &str,
    old_path: Option<&str>,
    context: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    validate_relative_path(file_path)?;
    if let Some(old_path) = old_path {
        validate_relative_path(old_path)?;
    }
    let path = path.as_ref();
    let mut paths = vec![file_path.to_owned()];
    if let Some(old_path) = old_path
        && old_path != file_path
    {
        paths.insert(0, old_path.to_owned());
    }
    let base = if has_head(path, cancel).await? {
        "HEAD"
    } else {
        EMPTY_TREE
    };
    let mut args = vec![
        "diff".to_owned(),
        "--no-color".to_owned(),
        "--find-renames".to_owned(),
        context.to_owned(),
        base.to_owned(),
        "--".to_owned(),
    ];
    args.extend(paths);
    let output = run_git(path, &args, cancel).await?;
    if output.status.success() {
        let patch = output.stdout.trim_end().to_owned();
        if !patch.is_empty() {
            return Ok(patch);
        }
    }

    let tracked = run_git(
        path,
        &[
            "ls-files".to_owned(),
            "--error-unmatch".to_owned(),
            "--".to_owned(),
            file_path.to_owned(),
        ],
        cancel,
    )
    .await?;
    if tracked.status.success() {
        return Ok(String::new());
    }

    let untracked = run_git(
        path,
        &[
            "diff".to_owned(),
            "--no-color".to_owned(),
            "--no-index".to_owned(),
            context.to_owned(),
            "--".to_owned(),
            NULL_DEVICE.to_owned(),
            file_path.to_owned(),
        ],
        cancel,
    )
    .await?;
    let patch = untracked.stdout.trim().to_owned();
    if patch.starts_with("diff --git") {
        Ok(patch)
    } else {
        Ok(String::new())
    }
}

async fn read_blob_at(path: &Path, spec: String, cancel: &CancellationToken) -> Option<String> {
    let output = run_git(path, &["show".to_owned(), spec], cancel)
        .await
        .ok()?;
    output.status.success().then_some(output.stdout)
}

pub async fn file_contents(
    path: impl AsRef<Path>,
    hash: Option<&str>,
    file_path: &str,
    old_path: Option<&str>,
    cancel: &CancellationToken,
) -> Result<FileContents, BackendError> {
    validate_relative_path(file_path)?;
    if let Some(old_path) = old_path {
        validate_relative_path(old_path)?;
    }
    let path = path.as_ref();
    let source = old_path.unwrap_or(file_path);
    let (original, modified) = if let Some(hash) = hash {
        validate_commit_id(hash)?;
        (
            read_blob_at(path, format!("{hash}^:{source}"), cancel).await,
            read_blob_at(path, format!("{hash}:{file_path}"), cancel).await,
        )
    } else {
        let original = if has_head(path, cancel).await? {
            read_blob_at(path, format!("HEAD:{source}"), cancel).await
        } else {
            None
        };
        let modified = resolve_repo_path(path, file_path, false)
            .ok()
            .and_then(|resolved| fs::read(resolved).ok())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        (original, modified)
    };
    let binary = [&original, &modified]
        .iter()
        .any(|side| side.as_ref().is_some_and(|text| looks_binary(text)));
    Ok(FileContents {
        path: file_path.to_owned(),
        original: if binary { None } else { original },
        modified: if binary { None } else { modified },
        binary,
    })
}

pub async fn blame(
    path: impl AsRef<Path>,
    hash: Option<&str>,
    file_path: &str,
    cancel: &CancellationToken,
) -> Result<Vec<git_centola_types::BlameLine>, BackendError> {
    validate_relative_path(file_path)?;
    let path = path.as_ref();
    let mut args = vec!["blame".to_owned(), "--line-porcelain".to_owned()];
    if let Some(hash) = hash {
        validate_commit_id(hash)?;
        args.push(hash.to_owned());
    }
    args.push("--".to_owned());
    args.push(file_path.to_owned());
    let output = run_git_checked(path, &args, cancel).await?;
    Ok(parse_blame(&output.stdout))
}

fn parse_blame(output: &str) -> Vec<git_centola_types::BlameLine> {
    let mut lines = Vec::new();
    let mut current: Option<git_centola_types::BlameLine> = None;
    for raw in output.lines() {
        if raw.starts_with('\t') {
            if let Some(line) = current.take() {
                lines.push(line);
            }
            continue;
        }
        let mut fields = raw.split_whitespace();
        let Some(commit) = fields.next() else {
            continue;
        };
        let orig = fields.next();
        let final_line = fields.next();
        let header = (40..=64).contains(&commit.len())
            && commit.chars().all(|ch| ch.is_ascii_hexdigit())
            && orig.is_some_and(|value| value.parse::<u32>().is_ok())
            && final_line.is_some_and(|value| value.parse::<u32>().is_ok());
        if header {
            if let Some(line) = current.take() {
                lines.push(line);
            }
            let line = final_line
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(0);
            let uncommitted = commit.chars().all(|ch| ch == '0');
            current = Some(git_centola_types::BlameLine {
                line,
                commit: commit.to_owned(),
                short_commit: commit.chars().take(8).collect(),
                author: if uncommitted {
                    "Not Committed Yet".to_owned()
                } else {
                    String::new()
                },
                author_email: String::new(),
                author_time: 0,
                summary: String::new(),
                uncommitted,
            });
            continue;
        }
        let Some(line) = current.as_mut() else {
            continue;
        };
        if let Some(value) = raw.strip_prefix("author ") {
            line.author = value.trim().to_owned();
        } else if let Some(value) = raw.strip_prefix("author-mail ") {
            line.author_email = value
                .trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_owned();
        } else if let Some(value) = raw.strip_prefix("author-time ") {
            line.author_time = value.trim().parse().unwrap_or(0);
        } else if let Some(value) = raw.strip_prefix("summary ") {
            line.summary = value.trim().to_owned();
        }
    }
    if let Some(line) = current.take() {
        lines.push(line);
    }
    lines.sort_by_key(|line| line.line);
    lines
}

pub async fn selected_worktree_diffs(
    path: impl AsRef<Path>,
    files: &[String],
    max_chars: usize,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    validate_relative_paths(files)?;
    let path = path.as_ref();
    let status = status(path, cancel).await?;
    let selected: HashSet<&str> = files.iter().map(String::as_str).collect();
    let mut parts = Vec::new();
    let mut total = 0usize;
    for entry in status.files {
        if !selected.contains(entry.path.as_str()) {
            continue;
        }
        let patch = worktree_patch_with_context(
            path,
            &entry.path,
            entry.old_path.as_deref(),
            COMPACT_DIFF_CONTEXT,
            cancel,
        )
        .await
        .unwrap_or_default();
        if patch.trim().is_empty() || patch.contains("Binary files") {
            continue;
        }
        let separator = if parts.is_empty() { 0 } else { 2 };
        let remaining = max_chars.saturating_sub(total.saturating_add(separator));
        if remaining == 0 {
            break;
        }
        let slice = truncate_patch(&patch, remaining);
        total = total.saturating_add(separator).saturating_add(slice.len());
        parts.push(slice);
    }
    Ok(parts.join("\n\n"))
}

pub(super) fn truncate_patch(patch: &str, remaining: usize) -> String {
    if patch.len() <= remaining {
        return patch.to_owned();
    }
    let Some(body_limit) = remaining.checked_sub(TRUNCATED_MARKER.len()) else {
        let boundary = patch.floor_char_boundary(remaining);
        return patch[..boundary].to_owned();
    };
    let boundary = patch.floor_char_boundary(body_limit);
    format!("{}{TRUNCATED_MARKER}", &patch[..boundary])
}

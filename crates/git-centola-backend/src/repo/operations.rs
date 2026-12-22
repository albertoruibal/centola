use super::*;

pub async fn operation_state(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<Option<OperationKind>, BackendError> {
    let output = run_git_checked(
        path.as_ref(),
        &["rev-parse".to_owned(), "--absolute-git-dir".to_owned()],
        cancel,
    )
    .await?;
    let git_dir = PathBuf::from(output.stdout.trim());
    let exists = |name: &str| git_dir.join(name).exists();

    let operation = if exists("rebase-merge") || exists("rebase-apply") {
        Some(OperationKind::Rebase)
    } else if exists("MERGE_HEAD") {
        Some(OperationKind::Merge)
    } else if exists("CHERRY_PICK_HEAD") {
        Some(OperationKind::CherryPick)
    } else if exists("REVERT_HEAD") {
        Some(OperationKind::Revert)
    } else {
        None
    };
    Ok(operation)
}

pub async fn abort_operation(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<OperationKind, BackendError> {
    let path = path.as_ref();
    let Some(operation) = operation_state(path, cancel).await? else {
        return Err(BackendError::InvalidInput(
            "no merge, rebase, cherry-pick, or revert is in progress".to_owned(),
        ));
    };
    let command = operation_command(operation);
    run_git_checked(path, &[command.to_owned(), "--abort".to_owned()], cancel).await?;
    if operation == OperationKind::Rebase {
        let _ = discover(path, cancel).await;
    }
    Ok(operation)
}

fn operation_command(operation: OperationKind) -> &'static str {
    match operation {
        OperationKind::Merge => "merge",
        OperationKind::CherryPick => "cherry-pick",
        OperationKind::Revert => "revert",
        OperationKind::Rebase => "rebase",
    }
}

pub async fn rebase(
    path: impl AsRef<Path>,
    upstream: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_revision(upstream)?;
    dirty_guard(path.as_ref(), "rebasing", cancel).await?;
    run_git_checked(
        path,
        &[
            "-c".to_owned(),
            "core.editor=true".to_owned(),
            "rebase".to_owned(),
            upstream.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(())
}

async fn resolve_commit(
    path: &Path,
    revision: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let output = run_git_checked(
        path,
        &[
            "rev-parse".to_owned(),
            "--verify".to_owned(),
            format!("{revision}^{{commit}}"),
        ],
        cancel,
    )
    .await?;
    Ok(output.stdout.trim().to_owned())
}

async fn read_rebase_items(
    path: &Path,
    range: &str,
    cancel: &CancellationToken,
) -> Result<Vec<RebasePlanItem>, BackendError> {
    let output = run_git_checked(
        path,
        &[
            "log".to_owned(),
            "--reverse".to_owned(),
            "--pretty=format:%H%x1f%s%x1f%an%x1f%at".to_owned(),
            range.to_owned(),
        ],
        cancel,
    )
    .await?;

    let mut items = Vec::new();
    for line in output.stdout.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let mut fields = line.split('\x1f');
        items.push(RebasePlanItem {
            hash: fields.next().unwrap_or_default().to_owned(),
            subject: fields.next().unwrap_or_default().to_owned(),
            author: fields.next().unwrap_or_default().to_owned(),
            timestamp: fields
                .next()
                .and_then(|value| value.trim().parse().ok())
                .unwrap_or(0),
        });
    }
    Ok(items)
}

pub async fn load_rebase_plan(
    path: impl AsRef<Path>,
    onto: &str,
    cancel: &CancellationToken,
) -> Result<RebasePlan, BackendError> {
    validate_revision(onto)?;
    let path = path.as_ref();
    dirty_guard(path, "rebasing", cancel).await?;
    let onto = resolve_commit(path, onto, cancel).await?;
    let items = read_rebase_items(path, &format!("{onto}..HEAD"), cancel).await?;
    Ok(RebasePlan { onto, items })
}

pub async fn execute_rebase(
    path: impl AsRef<Path>,
    onto: &str,
    items: &[RebaseTodoItem],
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let path = path.as_ref();
    dirty_guard(path, "rebasing", cancel).await?;
    if items.is_empty() {
        return Err(BackendError::InvalidInput(
            "empty rebase todo: nothing to rebase".to_owned(),
        ));
    }

    let plan = load_rebase_plan(path, onto, cancel).await?;
    let known: HashSet<String> = plan.items.iter().map(|item| item.hash.clone()).collect();
    let mut resolved = Vec::with_capacity(items.len());
    for item in items {
        let hash = resolve_commit(path, &item.hash, cancel)
            .await
            .map_err(|_| {
                BackendError::InvalidInput(format!(
                    "unknown commit {}: commit is not in the rebase range",
                    item.hash
                ))
            })?;
        if !known.contains(&hash) {
            return Err(BackendError::InvalidInput(format!(
                "unknown commit {}: commit is not in the rebase range",
                item.hash
            )));
        }
        resolved.push(RebaseTodoItem {
            hash,
            ..item.clone()
        });
    }

    run_rebase_todo(path, Some(&plan.onto), &resolved, None, cancel).await
}

/// Returns why editing a commit message is not allowed, plus a non-blocking
/// warning when the commit is already published on a remote branch.
pub async fn check_edit_commit_message(
    path: impl AsRef<Path>,
    id: &str,
    cancel: &CancellationToken,
) -> Result<(Option<String>, Option<String>), BackendError> {
    validate_commit_id(id)?;
    let path = path.as_ref();
    if operation_state(path, cancel).await?.is_some() {
        return Ok((
            Some(
                "finish or abort the current operation before editing a commit message".to_owned(),
            ),
            None,
        ));
    }
    let hash = resolve_commit(path, id, cancel).await?;
    let head = resolve_commit(path, "HEAD", cancel).await?;
    let blocker = match plan_commit_rewrite(path, &hash, &head, "message", cancel).await? {
        Ok(_) => None,
        Err(blocker) => Some(blocker.message().to_owned()),
    };
    let warning = if blocker.is_none() {
        published_commit_warning(path, &hash, cancel).await?
    } else {
        None
    };
    Ok((blocker, warning))
}

enum CommitRewritePlan {
    Head,
    Rewrite {
        onto: Option<String>,
        items: Vec<RebasePlanItem>,
        target_index: usize,
    },
}

enum CommitRewriteBlocker {
    Invalid(String),
    Conflict(String),
}

impl CommitRewriteBlocker {
    fn message(&self) -> &str {
        match self {
            Self::Invalid(message) | Self::Conflict(message) => message,
        }
    }

    fn into_error(self) -> BackendError {
        match self {
            Self::Invalid(message) => BackendError::InvalidInput(message),
            Self::Conflict(message) => BackendError::Conflict(message),
        }
    }
}

async fn plan_commit_rewrite(
    path: &Path,
    hash: &str,
    head: &str,
    target_kind: &str,
    cancel: &CancellationToken,
) -> Result<Result<CommitRewritePlan, CommitRewriteBlocker>, BackendError> {
    if hash == head {
        return Ok(Ok(CommitRewritePlan::Head));
    }

    let count = status(path, cancel).await?.files.len();
    if count > 0 {
        let changes = if count == 1 { "change" } else { "changes" };
        return Ok(Err(CommitRewriteBlocker::Conflict(format!(
            "{count} uncommitted {changes} — commit or stash before rebasing"
        ))));
    }

    let parents = run_git_checked(
        path,
        &[
            "rev-list".to_owned(),
            "--parents".to_owned(),
            "-n".to_owned(),
            "1".to_owned(),
            hash.to_owned(),
        ],
        cancel,
    )
    .await?;
    let parent_hashes: Vec<&str> = parents.stdout.split_whitespace().skip(1).collect();
    let onto = match parent_hashes.as_slice() {
        [] => None,
        [parent] => Some((*parent).to_owned()),
        _ => {
            return Ok(Err(CommitRewriteBlocker::Invalid(format!(
                "editing a merge commit's {target_kind} is not supported"
            ))));
        }
    };

    let range = match onto.as_deref() {
        Some(parent) => format!("{parent}..HEAD"),
        None => "HEAD".to_owned(),
    };
    let merges = run_git_checked(
        path,
        &["rev-list".to_owned(), "--merges".to_owned(), range.clone()],
        cancel,
    )
    .await?;
    if !merges.stdout.trim().is_empty() {
        return Ok(Err(CommitRewriteBlocker::Invalid(
            "editing a commit in a history that contains merges is not supported; use interactive rebase"
                .to_owned(),
        )));
    }

    let items = read_rebase_items(path, &range, cancel).await?;
    let Some(target_index) = items.iter().position(|item| item.hash.as_str() == hash) else {
        return Ok(Err(CommitRewriteBlocker::Invalid(
            "commit is not on the current branch".to_owned(),
        )));
    };
    Ok(Ok(CommitRewritePlan::Rewrite {
        onto,
        items,
        target_index,
    }))
}

async fn published_commit_warning(
    path: &Path,
    hash: &str,
    cancel: &CancellationToken,
) -> Result<Option<String>, BackendError> {
    let output = run_git(
        path,
        &[
            "for-each-ref".to_owned(),
            "--contains".to_owned(),
            hash.to_owned(),
            "--format=%(refname:short)".to_owned(),
            "refs/remotes".to_owned(),
        ],
        cancel,
    )
    .await?;
    if !output.status.success() {
        return Ok(None);
    }
    let refs: Vec<&str> = output
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let Some(first) = refs.first() else {
        return Ok(None);
    };
    let warning = if refs.len() == 1 {
        format!(
            "This commit is already on {first}; rewriting it changes published history and will require a force push."
        )
    } else {
        format!(
            "This commit is already on {} remote branches (including {first}); rewriting it changes published history and will require a force push.",
            refs.len()
        )
    };
    Ok(Some(warning))
}

/// Rewords one commit on the current branch. Editing the tip uses a
/// message-only amend; older commits are rewritten by replaying the range
/// through the same todo machinery as the interactive rebase dialog.
pub async fn edit_commit_message(
    path: impl AsRef<Path>,
    id: &str,
    message: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    validate_commit_id(id)?;
    let message = message.trim();
    if message.is_empty() {
        return Err(BackendError::InvalidInput(
            "commit message cannot be empty".to_owned(),
        ));
    }
    let path = path.as_ref();
    if operation_state(path, cancel).await?.is_some() {
        return Err(BackendError::InvalidInput(
            "finish or abort the current operation before editing a commit message".to_owned(),
        ));
    }

    let hash = resolve_commit(path, id, cancel).await?;
    let head = resolve_commit(path, "HEAD", cancel).await?;
    let plan = match plan_commit_rewrite(path, &hash, &head, "message", cancel).await? {
        Ok(plan) => plan,
        Err(blocker) => return Err(blocker.into_error()),
    };
    match plan {
        CommitRewritePlan::Head => {
            run_git_checked(
                path,
                &[
                    "-c".to_owned(),
                    "commit.gpgSign=false".to_owned(),
                    "commit".to_owned(),
                    "--amend".to_owned(),
                    "--only".to_owned(),
                    "-m".to_owned(),
                    message.to_owned(),
                ],
                cancel,
            )
            .await?;
            let head =
                run_git_checked(path, &["rev-parse".to_owned(), "HEAD".to_owned()], cancel).await?;
            Ok(head.stdout.trim().to_owned())
        }
        CommitRewritePlan::Rewrite {
            onto,
            items,
            target_index,
        } => {
            let todo: Vec<RebaseTodoItem> = items
                .iter()
                .enumerate()
                .map(|(index, item)| RebaseTodoItem {
                    hash: item.hash.clone(),
                    subject: item.subject.clone(),
                    author: item.author.clone(),
                    timestamp: item.timestamp,
                    action: if index == target_index {
                        RebaseAction::Reword
                    } else {
                        RebaseAction::Pick
                    },
                    message: (index == target_index).then(|| message.to_owned()),
                })
                .collect();

            run_rebase_todo(path, onto.as_deref(), &todo, None, cancel).await?;
            let distance = todo.len() - 1 - target_index;
            let new_id = run_git_checked(
                path,
                &["rev-parse".to_owned(), format!("HEAD~{distance}")],
                cancel,
            )
            .await?;
            Ok(new_id.stdout.trim().to_owned())
        }
    }
}

/// Reads a file blob from a commit and reports any rewrite blocker.
pub async fn read_commit_file_for_edit(
    path: impl AsRef<Path>,
    id: &str,
    file_path: &str,
    cancel: &CancellationToken,
) -> Result<(Option<String>, Option<String>, Option<String>), BackendError> {
    validate_commit_id(id)?;
    validate_relative_path(file_path)?;
    let path = path.as_ref();
    let hash = resolve_commit(path, id, cancel).await?;
    let head = resolve_commit(path, "HEAD", cancel).await?;
    let mut blocker = if operation_state(path, cancel).await?.is_some() {
        Some("finish or abort the current operation before editing a commit file".to_owned())
    } else {
        match plan_commit_rewrite(path, &hash, &head, "file", cancel).await? {
            Ok(_) => None,
            Err(blocker) => Some(blocker.message().to_owned()),
        }
    };

    let content = match read_commit_text_file(path, &hash, file_path, cancel).await? {
        Ok(content) => Some(content),
        Err(reason) => {
            blocker = combine_blockers(blocker, reason);
            None
        }
    };
    if blocker.is_none()
        && hash == head
        && commit_file_is_dirty_at_head(path, file_path, cancel).await?
    {
        blocker = Some(format!(
            "{file_path} has uncommitted changes — commit or stash before editing it in HEAD"
        ));
    }
    let warning = if blocker.is_none() {
        published_commit_warning(path, &hash, cancel).await?
    } else {
        None
    };
    Ok((content, blocker, warning))
}

/// Replaces a file's contents in a commit, rewriting descendants if needed.
pub async fn edit_commit_file(
    path: impl AsRef<Path>,
    id: &str,
    file_path: &str,
    content: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    validate_commit_id(id)?;
    validate_relative_path(file_path)?;
    let path = path.as_ref();
    if operation_state(path, cancel).await?.is_some() {
        return Err(BackendError::InvalidInput(
            "finish or abort the current operation before editing a commit file".to_owned(),
        ));
    }
    let hash = resolve_commit(path, id, cancel).await?;
    let head = resolve_commit(path, "HEAD", cancel).await?;
    let plan = match plan_commit_rewrite(path, &hash, &head, "file", cancel).await? {
        Ok(plan) => plan,
        Err(blocker) => return Err(blocker.into_error()),
    };
    if let Err(reason) = read_commit_text_file(path, &hash, file_path, cancel).await? {
        return Err(BackendError::InvalidInput(reason));
    }
    if hash == head && commit_file_is_dirty_at_head(path, file_path, cancel).await? {
        return Err(BackendError::Conflict(format!(
            "{file_path} has uncommitted changes — commit or stash before editing it in HEAD"
        )));
    }

    match plan {
        CommitRewritePlan::Head => {
            write_working_file(path, file_path, content)?;
            run_git_checked(
                path,
                &[
                    "-c".to_owned(),
                    "commit.gpgSign=false".to_owned(),
                    "add".to_owned(),
                    "--".to_owned(),
                    file_path.to_owned(),
                ],
                cancel,
            )
            .await?;
            run_git_checked(
                path,
                &[
                    "-c".to_owned(),
                    "commit.gpgSign=false".to_owned(),
                    "commit".to_owned(),
                    "--amend".to_owned(),
                    "--no-edit".to_owned(),
                    "--only".to_owned(),
                    "--".to_owned(),
                    file_path.to_owned(),
                ],
                cancel,
            )
            .await?;
            let head =
                run_git_checked(path, &["rev-parse".to_owned(), "HEAD".to_owned()], cancel).await?;
            Ok(head.stdout.trim().to_owned())
        }
        CommitRewritePlan::Rewrite {
            onto,
            items,
            target_index,
        } => {
            let todo: Vec<RebaseTodoItem> = items
                .iter()
                .map(|item| RebaseTodoItem {
                    hash: item.hash.clone(),
                    subject: item.subject.clone(),
                    author: item.author.clone(),
                    timestamp: item.timestamp,
                    action: RebaseAction::Pick,
                    message: None,
                })
                .collect();
            run_rebase_todo(
                path,
                onto.as_deref(),
                &todo,
                Some(RebaseFileEdit {
                    target_index,
                    file_path,
                    content,
                }),
                cancel,
            )
            .await?;
            let distance = todo.len() - 1 - target_index;
            let new_id = run_git_checked(
                path,
                &["rev-parse".to_owned(), format!("HEAD~{distance}")],
                cancel,
            )
            .await?;
            Ok(new_id.stdout.trim().to_owned())
        }
    }
}

async fn read_commit_text_file(
    path: &Path,
    hash: &str,
    file_path: &str,
    cancel: &CancellationToken,
) -> Result<Result<String, String>, BackendError> {
    let listing = run_git_checked(
        path,
        &[
            "ls-tree".to_owned(),
            "-z".to_owned(),
            hash.to_owned(),
            "--".to_owned(),
            file_path.to_owned(),
        ],
        cancel,
    )
    .await?;
    let entry = listing
        .stdout
        .split('\0')
        .find(|entry| !entry.is_empty())
        .map(str::to_owned);
    let Some(entry) = entry else {
        return Ok(Err(format!("{file_path} does not exist in commit {hash}")));
    };
    let meta = entry.split('\t').next().unwrap_or_default();
    let mut fields = meta.split_whitespace();
    let mode = fields.next().unwrap_or_default();
    let kind = fields.next().unwrap_or_default();
    let oid = fields.next().unwrap_or_default();
    if kind != "blob" || !matches!(mode, "100644" | "100755") {
        return Ok(Err(format!(
            "only regular text files can be edited ({file_path})"
        )));
    }
    let output = run_git_checked(
        path,
        &["cat-file".to_owned(), "blob".to_owned(), oid.to_owned()],
        cancel,
    )
    .await?;
    let content = output.stdout;
    if content.contains('\0') || content.contains('\u{FFFD}') {
        return Ok(Err(format!(
            "binary or non-UTF-8 files cannot be edited ({file_path})"
        )));
    }
    Ok(Ok(content))
}

async fn commit_file_is_dirty_at_head(
    path: &Path,
    file_path: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let status = status(path, cancel).await?;
    Ok(status
        .files
        .iter()
        .any(|file| file.path == file_path || file.old_path.as_deref() == Some(file_path)))
}

fn combine_blockers(existing: Option<String>, extra: String) -> Option<String> {
    match existing {
        Some(message) if !message.is_empty() => Some(format!("{message}\n{extra}")),
        _ => Some(extra),
    }
}

struct RebaseFileEdit<'a> {
    target_index: usize,
    file_path: &'a str,
    content: &'a str,
}

async fn run_rebase_todo(
    path: &Path,
    onto: Option<&str>,
    items: &[RebaseTodoItem],
    file_edit: Option<RebaseFileEdit<'_>>,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let discovered = discover(path, cancel).await?;
    let rebase_dir = discovered.git_dir.join(format!(
        "centola-rebase-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&rebase_dir)?;
    let file_edit_script = if let Some(edit) = file_edit.as_ref() {
        let content_path = rebase_dir.join("file-content");
        fs::write(&content_path, edit.content)?;
        let script_path = rebase_dir.join("file-edit.sh");
        let quoted_path = shell_quote(Path::new(edit.file_path));
        fs::write(
            &script_path,
            format!(
                "#!/bin/sh\nset -e\ncp -- {} {} || exit 1\ngit -c commit.gpgSign=false add -- {} || exit 1\ngit -c commit.gpgSign=false commit --amend --no-edit --only -- {} || exit 1\n",
                shell_quote(&content_path),
                quoted_path,
                quoted_path,
                quoted_path
            ),
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755))?;
        }
        Some((edit.target_index, script_path))
    } else {
        None
    };
    let mut todo = Vec::new();
    let mut have_kept = false;
    for (index, item) in items.iter().enumerate() {
        match item.action {
            RebaseAction::Drop => {
                todo.push(format!("drop {}", item.hash));
                continue;
            }
            RebaseAction::Reword | RebaseAction::Squash => {
                if item
                    .message
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
                {
                    return Err(BackendError::InvalidInput(format!(
                        "{:?} needs a message",
                        item.action
                    )));
                }
            }
            RebaseAction::Pick => {}
        }
        if item.action == RebaseAction::Squash {
            if !have_kept {
                return Err(BackendError::InvalidInput(
                    "cannot squash first commit: nothing to squash into".to_owned(),
                ));
            }
            todo.push(format!("fixup {}", item.hash));
        } else {
            todo.push(format!("pick {}", item.hash));
            have_kept = true;
        }
        if matches!(item.action, RebaseAction::Reword | RebaseAction::Squash) {
            let message_path = rebase_dir.join(format!("msg-{index}"));
            fs::write(
                &message_path,
                format!("{}\n", item.message.as_deref().unwrap_or("").trim()),
            )?;
            todo.push(format!(
                "exec git -c commit.gpgSign=false commit --amend -F {}",
                shell_quote(&message_path)
            ));
        }
        if let Some((target_index, script_path)) = &file_edit_script
            && *target_index == index
        {
            todo.push(format!("exec sh {}", shell_quote(script_path)));
        }
    }

    let sequence_editor = rebase_dir.join("seq-editor.sh");
    fs::write(
        &sequence_editor,
        format!(
            "#!/bin/sh\ncat > \"$1\" <<'CENTOLA_TODO_EOF'\n{}\nCENTOLA_TODO_EOF\n",
            todo.join("\n")
        ),
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&sequence_editor, fs::Permissions::from_mode(0o755))?;
    }
    let editor = format!("sh {}", shell_quote(&sequence_editor));

    let mut args = vec![
        "-c".to_owned(),
        "core.editor=true".to_owned(),
        "rebase".to_owned(),
        "-i".to_owned(),
    ];
    match onto {
        Some(onto) => args.push(onto.to_owned()),
        None => args.push("--root".to_owned()),
    }

    let output = run_git_with_env(
        path,
        &args,
        &[("GIT_SEQUENCE_EDITOR", editor.as_str())],
        cancel,
    )
    .await?
    .ensure_success()?;
    let _ = fs::remove_dir_all(&rebase_dir);
    Ok(output.stdout.trim().to_owned())
}

fn shell_quote(path: &Path) -> String {
    #[cfg(windows)]
    let text = {
        let mut text = path.to_string_lossy().into_owned();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            text = format!("//{rest}");
        } else if let Some(rest) = text.strip_prefix(r"\\?\") {
            text = rest.to_owned();
        }
        text.replace('\\', "/")
    };
    #[cfg(not(windows))]
    let text = path.to_string_lossy().into_owned();
    let text = text.replace('\'', "'\\''");
    format!("'{text}'")
}

pub async fn continue_operation(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<OperationKind, BackendError> {
    let path = path.as_ref();
    let Some(operation) = operation_state(path, cancel).await? else {
        return Err(BackendError::InvalidInput(
            "no merge, rebase, cherry-pick, or revert is in progress".to_owned(),
        ));
    };
    continue_or_skip(path, operation, "--continue", cancel).await?;
    Ok(operation)
}

pub async fn skip_operation(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<OperationKind, BackendError> {
    let path = path.as_ref();
    let Some(operation) = operation_state(path, cancel).await? else {
        return Err(BackendError::InvalidInput(
            "no merge, rebase, cherry-pick, or revert is in progress".to_owned(),
        ));
    };
    if operation == OperationKind::Merge {
        return Err(BackendError::InvalidInput(
            "a merge cannot be skipped; abort it instead".to_owned(),
        ));
    }
    continue_or_skip(path, operation, "--skip", cancel).await?;
    Ok(operation)
}

async fn continue_or_skip(
    path: &Path,
    operation: OperationKind,
    action: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    run_git_with_env(
        path,
        &[
            "-c".to_owned(),
            "core.editor=true".to_owned(),
            "-c".to_owned(),
            "commit.cleanup=whitespace".to_owned(),
            operation_command(operation).to_owned(),
            action.to_owned(),
        ],
        &[("GIT_EDITOR", "true")],
        cancel,
    )
    .await?
    .ensure_success()?;
    if operation == OperationKind::Rebase {
        // Re-open discovery to clear interactive-rebase message files once the
        // rebase has actually finished.
        let _ = discover(path, cancel).await;
    }
    Ok(())
}

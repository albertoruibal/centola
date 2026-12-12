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

pub async fn load_rebase_plan(
    path: impl AsRef<Path>,
    onto: &str,
    cancel: &CancellationToken,
) -> Result<RebasePlan, BackendError> {
    validate_revision(onto)?;
    let path = path.as_ref();
    dirty_guard(path, "rebasing", cancel).await?;
    let onto = resolve_commit(path, onto, cancel).await?;
    let output = run_git_checked(
        path,
        &[
            "log".to_owned(),
            "--reverse".to_owned(),
            "--pretty=format:%H%x1f%s%x1f%an%x1f%at".to_owned(),
            format!("{onto}..HEAD"),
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
    let mut todo = Vec::new();
    let mut have_kept = false;
    for (index, item) in resolved.iter().enumerate() {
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

    let output = run_git_with_env(
        path,
        &[
            "-c".to_owned(),
            "core.editor=true".to_owned(),
            "rebase".to_owned(),
            "-i".to_owned(),
            plan.onto,
        ],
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
    run_git_checked(
        path,
        &[
            "-c".to_owned(),
            "core.editor=true".to_owned(),
            operation_command(operation).to_owned(),
            action.to_owned(),
        ],
        cancel,
    )
    .await?;
    if operation == OperationKind::Rebase {
        // Re-open discovery to clear interactive-rebase message files once the
        // rebase has actually finished.
        let _ = discover(path, cancel).await;
    }
    Ok(())
}

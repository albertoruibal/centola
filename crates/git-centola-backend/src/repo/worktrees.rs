use super::*;

pub async fn worktrees(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<Vec<WorktreeInfo>, BackendError> {
    let output = run_git_checked(
        path,
        &[
            "worktree".to_owned(),
            "list".to_owned(),
            "--porcelain".to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(parse_worktrees(&output.stdout))
}

pub async fn add_worktree(
    path: impl AsRef<Path>,
    worktree_path: &Path,
    branch: &str,
    create_branch: bool,
    start_point: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(branch)?;
    let worktree_path = worktree_path.to_string_lossy().into_owned();
    if worktree_path.is_empty() {
        return Err(BackendError::InvalidInput(
            "worktree path cannot be empty".to_owned(),
        ));
    }
    if let Some(start_point) = start_point
        && create_branch
    {
        validate_revision(start_point)?;
    }

    let mut args = vec!["worktree".to_owned(), "add".to_owned()];
    if create_branch {
        args.push("-b".to_owned());
        args.push(branch.to_owned());
        args.push(worktree_path);
        if let Some(start_point) = start_point {
            args.push(start_point.to_owned());
        }
    } else {
        args.push(worktree_path);
        args.push(branch.to_owned());
    }
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn remove_worktree(
    path: impl AsRef<Path>,
    worktree_path: &Path,
    force: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let worktree_path = worktree_path.to_string_lossy().into_owned();
    if worktree_path.is_empty() {
        return Err(BackendError::InvalidInput(
            "worktree path cannot be empty".to_owned(),
        ));
    }

    let current = fs::canonicalize(path.as_ref())?;
    if let Ok(target) = fs::canonicalize(worktree_path.as_str())
        && target == current
    {
        return Err(BackendError::InvalidInput(
            "cannot remove the current worktree".to_owned(),
        ));
    }

    let mut args = vec!["worktree".to_owned(), "remove".to_owned()];
    if force {
        args.push("--force".to_owned());
    }
    args.push(worktree_path);
    match run_git_checked(path, &args, cancel).await {
        Ok(_) => Ok(()),
        Err(BackendError::Git(git))
            if !force
                && (git.stderr.contains("contains modified or untracked files")
                    || git.message.contains("contains modified or untracked files")) =>
        {
            Err(BackendError::WorktreeRemoveNeedsForce(git))
        }
        Err(error) => Err(error),
    }
}

pub async fn prune_worktrees(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    run_git_checked(path, &["worktree".to_owned(), "prune".to_owned()], cancel).await?;
    Ok(())
}

pub async fn lock_worktree(
    path: impl AsRef<Path>,
    worktree_path: &Path,
    reason: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let worktree_path = worktree_path.to_string_lossy().into_owned();
    if worktree_path.is_empty() {
        return Err(BackendError::InvalidInput(
            "worktree path cannot be empty".to_owned(),
        ));
    }
    let mut args = vec!["worktree".to_owned(), "lock".to_owned()];
    if let Some(reason) = reason.map(str::trim).filter(|value| !value.is_empty()) {
        args.push("--reason".to_owned());
        args.push(reason.to_owned());
    }
    args.push(worktree_path);
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn unlock_worktree(
    path: impl AsRef<Path>,
    worktree_path: &Path,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let worktree_path = worktree_path.to_string_lossy().into_owned();
    if worktree_path.is_empty() {
        return Err(BackendError::InvalidInput(
            "worktree path cannot be empty".to_owned(),
        ));
    }
    run_git_checked(
        path,
        &["worktree".to_owned(), "unlock".to_owned(), worktree_path],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn move_worktree(
    path: impl AsRef<Path>,
    worktree_path: &Path,
    to: &Path,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let worktree_path = worktree_path.to_string_lossy().into_owned();
    let to = to.to_string_lossy().into_owned();
    if worktree_path.is_empty() || to.is_empty() {
        return Err(BackendError::InvalidInput(
            "worktree paths cannot be empty".to_owned(),
        ));
    }
    run_git_checked(
        path,
        &["worktree".to_owned(), "move".to_owned(), worktree_path, to],
        cancel,
    )
    .await?;
    Ok(())
}

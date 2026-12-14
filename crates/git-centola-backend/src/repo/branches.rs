use super::*;

pub async fn commit(
    path: impl AsRef<Path>,
    message: &str,
    all: bool,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    if message.trim().is_empty() {
        return Err(BackendError::InvalidInput(
            "commit message cannot be empty".to_owned(),
        ));
    }

    let path = path.as_ref();
    if all {
        run_git_checked(path, &["add".to_owned(), "-A".to_owned()], cancel).await?;
    }
    run_git_checked(
        path,
        &[
            "-c".to_owned(),
            "commit.gpgSign=false".to_owned(),
            "commit".to_owned(),
            "-m".to_owned(),
            message.to_owned(),
        ],
        cancel,
    )
    .await?;
    let head = run_git_checked(path, &["rev-parse".to_owned(), "HEAD".to_owned()], cancel).await?;
    Ok(head.stdout.trim().to_owned())
}

pub async fn push(
    path: impl AsRef<Path>,
    remote: &str,
    branch: &str,
    set_upstream: bool,
    force_with_lease: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(remote)?;
    validate_ref_name(branch)?;
    let mut args = vec!["push".to_owned()];
    if set_upstream {
        args.push("--set-upstream".to_owned());
    }
    if force_with_lease {
        args.push("--force-with-lease".to_owned());
    }
    args.push(remote.to_owned());
    args.push(branch.to_owned());
    match run_git_checked(path, &args, cancel).await {
        Ok(_) => Ok(()),
        Err(BackendError::Git(git)) if push_rejected(&git.stderr) => {
            Err(BackendError::PushRejected(git))
        }
        Err(error) => Err(error),
    }
}

pub(super) fn push_rejected(stderr: &str) -> bool {
    const MARKERS: [&str; 4] = [
        "non-fast-forward",
        "fetch first",
        "stale info",
        "Updates were rejected because",
    ];
    MARKERS.iter().any(|marker| stderr.contains(marker))
}

pub async fn fetch_all(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    run_git_checked(
        path,
        &["fetch".to_owned(), "--all".to_owned(), "--prune".to_owned()],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn pull(
    path: impl AsRef<Path>,
    remote: &str,
    branch: &str,
    cancel: &CancellationToken,
) -> Result<CheckoutOutcome, BackendError> {
    validate_ref_name(remote)?;
    validate_ref_name(branch)?;
    let path = path.as_ref();
    let mut outcome = CheckoutOutcome::default();

    if !status(path, cancel).await?.clean {
        run_git_checked(
            path,
            &[
                "stash".to_owned(),
                "push".to_owned(),
                "--include-untracked".to_owned(),
                "-m".to_owned(),
                "centola: auto-stash before pull".to_owned(),
            ],
            cancel,
        )
        .await?;
        outcome.auto_stashed = true;
    }

    if let Err(error) = run_git_checked(
        path,
        &["pull".to_owned(), remote.to_owned(), branch.to_owned()],
        cancel,
    )
    .await
    {
        if outcome.auto_stashed {
            let _ = run_git_checked(path, &["stash".to_owned(), "pop".to_owned()], cancel).await;
        }
        return Err(error);
    }

    if outcome.auto_stashed
        && let Err(error) =
            run_git_checked(path, &["stash".to_owned(), "pop".to_owned()], cancel).await
    {
        outcome.reapply_warning = Some(format!(
            "changes were auto-stashed but could not be reapplied: {error}"
        ));
    }

    Ok(outcome)
}

pub async fn create_branch(
    path: impl AsRef<Path>,
    name: &str,
    start_point: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(name)?;
    let mut args = vec!["switch".to_owned(), "-c".to_owned(), name.to_owned()];
    if let Some(start_point) = start_point {
        validate_revision(start_point)?;
        args.push(start_point.to_owned());
    }
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn checkout_branch(
    path: impl AsRef<Path>,
    name: &str,
    remote: bool,
    update: bool,
    cancel: &CancellationToken,
) -> Result<CheckoutOutcome, BackendError> {
    if remote {
        remote_branch_local_name(name)?;
    } else {
        validate_ref_name(name)?;
    }
    if update && !remote {
        return Err(BackendError::InvalidInput(
            "only remote branches can be updated on checkout".to_owned(),
        ));
    }
    let path = path.as_ref();
    let dirty = !status(path, cancel).await?.clean;
    let mut outcome = CheckoutOutcome::default();

    if dirty {
        run_git_checked(
            path,
            &[
                "stash".to_owned(),
                "push".to_owned(),
                "--include-untracked".to_owned(),
                "-m".to_owned(),
                "centola: auto-stash before checkout".to_owned(),
            ],
            cancel,
        )
        .await?;
        outcome.auto_stashed = true;
    }

    if update {
        let local = remote_branch_local_name(name)?;
        if let Err(error) = fast_forward_branch(path, local, name, cancel).await {
            if outcome.auto_stashed {
                let _ =
                    run_git_checked(path, &["stash".to_owned(), "pop".to_owned()], cancel).await;
            }
            return Err(error);
        }
    }

    if let Err(error) = switch_branch(path, name, remote, cancel).await {
        if outcome.auto_stashed {
            let _ = run_git_checked(path, &["stash".to_owned(), "pop".to_owned()], cancel).await;
        }
        return Err(error);
    }

    if outcome.auto_stashed
        && let Err(error) =
            run_git_checked(path, &["stash".to_owned(), "pop".to_owned()], cancel).await
    {
        outcome.reapply_warning = Some(format!(
            "changes were auto-stashed but could not be reapplied: {error}"
        ));
    }

    Ok(outcome)
}

pub async fn fast_forward_branch(
    path: impl AsRef<Path>,
    name: &str,
    target: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    validate_ref_name(name)?;
    validate_revision(target)?;
    let path = path.as_ref();

    if !branch_exists(path, name, cancel).await? {
        run_git_checked(
            path,
            &[
                "branch".to_owned(),
                "--track".to_owned(),
                name.to_owned(),
                target.to_owned(),
            ],
            cancel,
        )
        .await?;
        return Ok(true);
    }

    if is_ancestor(path, target, name, cancel).await? {
        return Ok(false);
    }
    if !is_ancestor(path, name, target, cancel).await? {
        return Err(BackendError::InvalidInput(format!(
            "{name} has diverged from {target}"
        )));
    }

    if current_branch(path, cancel).await?.as_deref() == Some(name) {
        run_git_checked(
            path,
            &[
                "merge".to_owned(),
                "--ff-only".to_owned(),
                target.to_owned(),
            ],
            cancel,
        )
        .await?;
    } else {
        run_git_checked(
            path,
            &[
                "branch".to_owned(),
                "-f".to_owned(),
                name.to_owned(),
                target.to_owned(),
            ],
            cancel,
        )
        .await?;
    }
    Ok(true)
}

async fn is_ancestor(
    path: &Path,
    ancestor: &str,
    descendant: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let output = run_git(
        path,
        &[
            "merge-base".to_owned(),
            "--is-ancestor".to_owned(),
            ancestor.to_owned(),
            descendant.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(output.status.success())
}

fn remote_branch_local_name(name: &str) -> Result<&str, BackendError> {
    let (remote, branch) = name
        .split_once('/')
        .ok_or_else(|| BackendError::InvalidInput(format!("not a remote branch: {name}")))?;
    if remote.is_empty() || branch.is_empty() || branch == "HEAD" {
        return Err(BackendError::InvalidInput(format!(
            "not a remote branch: {name}"
        )));
    }
    validate_ref_name(branch)?;
    Ok(branch)
}

async fn switch_branch(
    path: &Path,
    name: &str,
    remote: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    if !remote {
        run_git_checked(path, &["switch".to_owned(), name.to_owned()], cancel).await?;
        return Ok(());
    }
    let local = remote_branch_local_name(name)?;
    if branch_exists(path, local, cancel).await? {
        run_git_checked(path, &["switch".to_owned(), local.to_owned()], cancel).await?;
    } else {
        run_git_checked(
            path,
            &[
                "switch".to_owned(),
                "-c".to_owned(),
                local.to_owned(),
                "--track".to_owned(),
                name.to_owned(),
            ],
            cancel,
        )
        .await?;
    }
    Ok(())
}

pub async fn rename_branch(
    path: impl AsRef<Path>,
    name: &str,
    new_name: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(name)?;
    validate_ref_name(new_name)?;
    run_git_checked(
        path,
        &[
            "branch".to_owned(),
            "-m".to_owned(),
            name.to_owned(),
            new_name.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn rename_remote_branch(
    path: impl AsRef<Path>,
    remote: &str,
    name: &str,
    new_name: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(remote)?;
    validate_ref_name(name)?;
    validate_ref_name(new_name)?;
    let path = path.as_ref();

    run_git_checked(
        path,
        &[
            "push".to_owned(),
            remote.to_owned(),
            format!("{name}:{new_name}"),
        ],
        cancel,
    )
    .await?;
    run_git_checked(
        path,
        &[
            "push".to_owned(),
            remote.to_owned(),
            "--delete".to_owned(),
            name.to_owned(),
        ],
        cancel,
    )
    .await?;
    run_git_checked(
        path,
        &["fetch".to_owned(), "--prune".to_owned(), remote.to_owned()],
        cancel,
    )
    .await?;

    if branch_exists(path, name, cancel).await? && !branch_exists(path, new_name, cancel).await? {
        run_git_checked(
            path,
            &[
                "branch".to_owned(),
                "-m".to_owned(),
                name.to_owned(),
                new_name.to_owned(),
            ],
            cancel,
        )
        .await?;
    }

    if branch_exists(path, new_name, cancel).await? {
        let upstream = format!("{remote}/{new_name}");
        let tracking = run_git(
            path,
            &[
                "rev-parse".to_owned(),
                "--verify".to_owned(),
                "--quiet".to_owned(),
                format!("refs/remotes/{upstream}"),
            ],
            cancel,
        )
        .await?;
        if tracking.status.success() {
            run_git_checked(
                path,
                &[
                    "branch".to_owned(),
                    "--set-upstream-to".to_owned(),
                    upstream,
                    new_name.to_owned(),
                ],
                cancel,
            )
            .await?;
        }
    }

    Ok(())
}

async fn branch_exists(
    path: &Path,
    name: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let output = run_git(
        path,
        &[
            "show-ref".to_owned(),
            "--verify".to_owned(),
            "--quiet".to_owned(),
            format!("refs/heads/{name}"),
        ],
        cancel,
    )
    .await?;
    Ok(output.status.success())
}

pub async fn create_tag(
    path: impl AsRef<Path>,
    name: &str,
    target: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(name)?;
    let mut args = vec!["tag".to_owned(), name.to_owned()];
    if let Some(target) = target {
        validate_revision(target)?;
        args.push(target.to_owned());
    }
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn delete_tag(
    path: impl AsRef<Path>,
    name: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(name)?;
    run_git_checked(
        path,
        &["tag".to_owned(), "-d".to_owned(), name.to_owned()],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn stash_push(
    path: impl AsRef<Path>,
    message: &str,
    include_untracked: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let mut args = vec!["stash".to_owned(), "push".to_owned()];
    if !message.trim().is_empty() {
        args.push("-m".to_owned());
        args.push(message.to_owned());
    }
    if include_untracked {
        args.push("--include-untracked".to_owned());
    }
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn stash_apply(
    path: impl AsRef<Path>,
    selector: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_stash_selector(selector)?;
    run_git_checked(
        path,
        &["stash".to_owned(), "apply".to_owned(), selector.to_owned()],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn stash_pop(
    path: impl AsRef<Path>,
    selector: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_stash_selector(selector)?;
    run_git_checked(
        path,
        &["stash".to_owned(), "pop".to_owned(), selector.to_owned()],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn stash_drop(
    path: impl AsRef<Path>,
    selector: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_stash_selector(selector)?;
    run_git_checked(
        path,
        &["stash".to_owned(), "drop".to_owned(), selector.to_owned()],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn merge_branch(
    path: impl AsRef<Path>,
    branch: &str,
    no_ff: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(branch)?;
    dirty_guard(path.as_ref(), "merging", cancel).await?;
    let mut args = vec!["merge".to_owned(), "--no-edit".to_owned()];
    if no_ff {
        args.push("--no-ff".to_owned());
    }
    args.push(branch.to_owned());
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn delete_branch(
    path: impl AsRef<Path>,
    name: &str,
    force: bool,
    remote: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let path = path.as_ref();
    if remote {
        let (remote_name, branch) = name
            .split_once('/')
            .ok_or_else(|| BackendError::InvalidInput(format!("not a remote branch: {name}")))?;
        if remote_name.is_empty() || branch.is_empty() {
            return Err(BackendError::InvalidInput(format!(
                "not a remote branch: {name}"
            )));
        }
        run_git_checked(
            path,
            &[
                "push".to_owned(),
                remote_name.to_owned(),
                "--delete".to_owned(),
                branch.to_owned(),
            ],
            cancel,
        )
        .await?;
        return Ok(());
    }
    validate_ref_name(name)?;
    run_git_checked(
        path,
        &[
            "branch".to_owned(),
            if force { "-D" } else { "-d" }.to_owned(),
            name.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn reset(
    path: impl AsRef<Path>,
    target: &str,
    mode: ResetMode,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_revision(target)?;
    let mode = match mode {
        ResetMode::Soft => "--soft",
        ResetMode::Mixed => "--mixed",
        ResetMode::Hard => "--hard",
    };
    run_git_checked(
        path,
        &["reset".to_owned(), mode.to_owned(), target.to_owned()],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn cherry_pick(
    path: impl AsRef<Path>,
    id: &str,
    mainline: Option<u32>,
    record: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_commit_id(id)?;
    let path = path.as_ref();
    dirty_guard(path, "cherry-picking", cancel).await?;
    let mut args = vec!["cherry-pick".to_owned()];
    if record {
        args.push("-x".to_owned());
    }
    if let Some(mainline) = mainline {
        if mainline == 0 {
            return Err(BackendError::InvalidInput(
                "mainline must be a positive integer".to_owned(),
            ));
        }
        args.push("-m".to_owned());
        args.push(mainline.to_string());
    }
    args.push(id.to_owned());
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn revert(
    path: impl AsRef<Path>,
    id: &str,
    mainline: Option<u32>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_commit_id(id)?;
    let path = path.as_ref();
    dirty_guard(path, "reverting", cancel).await?;
    let mut args = vec!["revert".to_owned(), "--no-edit".to_owned()];
    if let Some(mainline) = mainline {
        if mainline == 0 {
            return Err(BackendError::InvalidInput(
                "mainline must be a positive integer".to_owned(),
            ));
        }
        args.push("-m".to_owned());
        args.push(mainline.to_string());
    }
    args.push(id.to_owned());
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

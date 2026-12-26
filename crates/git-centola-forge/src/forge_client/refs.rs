use super::*;

// --- read-only git helpers ---

pub async fn has_commit(
    repo_path: impl AsRef<std::path::Path>,
    sha: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    if sha.trim().is_empty() {
        return Ok(false);
    }
    let output = run_git(
        repo_path,
        &[
            "cat-file".to_owned(),
            "-e".to_owned(),
            format!("{}^{{commit}}", sha.trim()),
        ],
        cancel,
    )
    .await?;
    Ok(output.status.success())
}

pub async fn ensure_refs(
    repo_path: impl AsRef<std::path::Path>,
    changes: &ReviewChanges,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let path = repo_path.as_ref();
    let sha = changes.diff_refs.head_sha.trim();
    if sha.is_empty() {
        return Err(BackendError::InvalidInput(
            "Request has no head SHA".to_owned(),
        ));
    }
    if has_commit(path, sha, cancel).await? {
        return Ok(false);
    }

    let remote = pick_remote(path, cancel).await?;
    let Some(remote) = remote else {
        return Err(BackendError::Upstream(
            "No git remote configured to fetch the request commit from".to_owned(),
        ));
    };

    let head_ref = crate::forge::request_head_ref(changes.forge, changes.mr.iid);
    let hidden_ref = hidden_head_ref(changes.forge, changes.mr.iid);
    let head_fetch = run_git(
        path,
        &[
            "fetch".to_owned(),
            "--no-tags".to_owned(),
            remote.clone(),
            format!("+{head_ref}:{hidden_ref}"),
        ],
        cancel,
    )
    .await;
    let head_fetch_error = match &head_fetch {
        Ok(output) if !output.status.success() => Some(output.stderr.trim().to_owned()),
        Err(error) => Some(error.to_string()),
        _ => None,
    };

    if !has_commit(path, sha, cancel).await? {
        let fallback = run_git(
            path,
            &[
                "fetch".to_owned(),
                "--no-tags".to_owned(),
                remote,
                sha.to_owned(),
            ],
            cancel,
        )
        .await?;
        if !fallback.status.success() {
            let mut message = format!("Could not fetch {sha}: {}", fallback.stderr.trim());
            if let Some(previous) = &head_fetch_error {
                message.push_str(&format!(" (fetching {head_ref} also failed: {previous})"));
            }
            return Err(BackendError::Upstream(message));
        }
    }

    if !has_commit(path, sha, cancel).await? {
        return Err(BackendError::Upstream(format!(
            "Fetched request ref but {sha} is still missing"
        )));
    }
    Ok(true)
}

pub async fn checkout_branch(
    repo_path: impl AsRef<std::path::Path>,
    branch: &str,
    hidden_ref: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let path = repo_path.as_ref();
    let branch = branch.trim();
    if branch.is_empty() {
        return Err(BackendError::InvalidInput(
            "The request has no source branch".to_owned(),
        ));
    }
    validate_ref_name(branch)?;

    // Unlike a normal branch checkout this rewrites the branch with
    // `reset --hard`, so refuse to touch a worktree with uncommitted changes.
    crate::repo::dirty_guard(path, "checking out the review branch", cancel).await?;

    let remote = pick_remote(path, cancel).await?;
    let Some(remote) = remote else {
        return Err(BackendError::Upstream(
            "No git remote configured".to_owned(),
        ));
    };

    let hidden = hidden_ref.trim();
    let has_hidden = !hidden.is_empty() && has_commit(path, hidden, cancel).await?;
    if !has_hidden {
        run_git_checked(
            path,
            &[
                "fetch".to_owned(),
                "--no-tags".to_owned(),
                remote.clone(),
                branch.to_owned(),
            ],
            cancel,
        )
        .await?;
    }

    let target = if has_hidden {
        hidden.to_owned()
    } else {
        "FETCH_HEAD".to_owned()
    };
    let target_sha = run_git_checked(
        path,
        &["rev-parse".to_owned(), format!("{target}^{{commit}}")],
        cancel,
    )
    .await?
    .stdout
    .trim()
    .to_owned();

    if local_branch_exists(path, branch, cancel).await? {
        run_git_checked(path, &["checkout".to_owned(), branch.to_owned()], cancel).await?;
        let local_sha = run_git_checked(path, &["rev-parse".to_owned(), "HEAD".to_owned()], cancel)
            .await?
            .stdout
            .trim()
            .to_owned();
        if local_sha == target_sha {
            return Ok(String::new());
        }
        run_git_checked(
            path,
            &["reset".to_owned(), "--hard".to_owned(), target],
            cancel,
        )
        .await?;
        return Ok(format!("Reset {branch} to {}.", short_sha(&target_sha)));
    }

    if has_hidden {
        run_git_checked(
            path,
            &[
                "checkout".to_owned(),
                "-b".to_owned(),
                branch.to_owned(),
                hidden.to_owned(),
            ],
            cancel,
        )
        .await?;
    } else if remote_branch_exists(path, &remote, branch, cancel).await? {
        run_git_checked(
            path,
            &[
                "checkout".to_owned(),
                "-b".to_owned(),
                branch.to_owned(),
                "--track".to_owned(),
                format!("{remote}/{branch}"),
            ],
            cancel,
        )
        .await?;
    } else {
        return Err(BackendError::Upstream(format!(
            "Branch \"{branch}\" is not available locally; load the request first"
        )));
    }

    Ok(String::new())
}

pub(super) async fn pick_remote(
    path: &std::path::Path,
    cancel: &CancellationToken,
) -> Result<Option<String>, BackendError> {
    let output = run_git(path, &["remote".to_owned()], cancel).await?;
    let remotes: Vec<String> = output
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    Ok(if remotes.iter().any(|remote| remote == "origin") {
        Some("origin".to_owned())
    } else {
        remotes.into_iter().next()
    })
}

pub(super) async fn local_branch_exists(
    path: &std::path::Path,
    branch: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let output = run_git(
        path,
        &[
            "show-ref".to_owned(),
            "--verify".to_owned(),
            "--quiet".to_owned(),
            format!("refs/heads/{branch}"),
        ],
        cancel,
    )
    .await?;
    Ok(output.status.success())
}

pub(super) async fn remote_branch_exists(
    path: &std::path::Path,
    remote: &str,
    branch: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let output = run_git(
        path,
        &[
            "show-ref".to_owned(),
            "--verify".to_owned(),
            "--quiet".to_owned(),
            format!("refs/remotes/{remote}/{branch}"),
        ],
        cancel,
    )
    .await?;
    Ok(output.status.success())
}

pub(super) fn short_sha(sha: &str) -> &str {
    sha.get(..10).unwrap_or(sha)
}

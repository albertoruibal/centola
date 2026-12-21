use super::*;

pub async fn remotes(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<Vec<RemoteInfo>, BackendError> {
    let output = run_git_checked(path, &["remote".to_owned(), "-v".to_owned()], cancel).await?;
    Ok(parse_remotes(&output.stdout))
}

pub async fn remote_status(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<RemoteStatus, BackendError> {
    let path = path.as_ref();
    let branch = current_branch(path, cancel).await?;
    let remotes = remotes(path, cancel).await?;
    let upstream = run_git(
        path,
        &[
            "rev-parse".to_owned(),
            "--abbrev-ref".to_owned(),
            "--symbolic-full-name".to_owned(),
            "@{u}".to_owned(),
        ],
        cancel,
    )
    .await
    .ok()
    .filter(|output| output.status.success())
    .map(|output| output.stdout.trim().to_owned())
    .filter(|value| !value.is_empty());
    let credential_helper = run_git(
        path,
        &[
            "config".to_owned(),
            "--get".to_owned(),
            "credential.helper".to_owned(),
        ],
        cancel,
    )
    .await
    .ok()
    .filter(|output| output.status.success())
    .map(|output| output.stdout.trim().to_owned())
    .filter(|value| !value.is_empty());

    let mut ahead = 0;
    let mut behind = 0;
    if let Some(upstream) = upstream.as_deref() {
        let output = run_git(
            path,
            &[
                "rev-list".to_owned(),
                "--left-right".to_owned(),
                "--count".to_owned(),
                format!("{upstream}...HEAD"),
            ],
            cancel,
        )
        .await?;
        if output.status.success() {
            let mut counts = output.stdout.split_whitespace();
            behind = counts
                .next()
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
            ahead = counts
                .next()
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
        }
    }

    Ok(RemoteStatus {
        current_branch: branch,
        remotes,
        upstream,
        ahead,
        behind,
        credential_helper,
    })
}

pub async fn test_remote(
    path: impl AsRef<Path>,
    remote: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let remote = remote.trim();
    if remote.is_empty() {
        return Err(BackendError::InvalidInput(
            "missing remote: pick a configured remote".to_owned(),
        ));
    }
    let path = path.as_ref();
    if !remotes(path, cancel)
        .await?
        .iter()
        .any(|entry| entry.name == remote)
    {
        return Err(BackendError::InvalidInput(format!(
            "unknown remote: {remote}"
        )));
    }
    validate_ref_name(remote)?;
    run_git_checked(
        path,
        &[
            "ls-remote".to_owned(),
            "--exit-code".to_owned(),
            "--".to_owned(),
            remote.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(())
}

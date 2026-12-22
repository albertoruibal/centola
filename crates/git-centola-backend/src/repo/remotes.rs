use super::*;

fn validate_remote_name(name: &str) -> Result<String, BackendError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(BackendError::InvalidInput("missing remote name".to_owned()));
    }
    validate_ref_name(name)?;
    Ok(name.to_owned())
}

fn validate_remote_url(url: &str, label: &str) -> Result<String, BackendError> {
    let url = url.trim();
    if url.is_empty() {
        return Err(BackendError::InvalidInput(format!(
            "missing remote {label}"
        )));
    }
    if url.starts_with('-') || url.chars().any(|ch| matches!(ch, '\0' | '\n' | '\r')) {
        return Err(BackendError::InvalidInput(format!(
            "{url:?} is not a valid remote URL"
        )));
    }
    Ok(url.to_owned())
}

fn normalize_push_url(push_url: Option<&str>) -> Result<Option<String>, BackendError> {
    match push_url.map(str::trim).filter(|value| !value.is_empty()) {
        Some(url) => Ok(Some(validate_remote_url(url, "push URL")?)),
        None => Ok(None),
    }
}

async fn set_remote_push_url(
    path: &Path,
    name: &str,
    fetch_url: &str,
    push_url: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    match push_url {
        Some(push_url) if push_url != fetch_url => {
            run_git_checked(
                path,
                &[
                    "remote".to_owned(),
                    "set-url".to_owned(),
                    "--push".to_owned(),
                    name.to_owned(),
                    push_url.to_owned(),
                ],
                cancel,
            )
            .await?;
        }
        _ => {
            run_git(
                path,
                &[
                    "config".to_owned(),
                    "--unset-all".to_owned(),
                    format!("remote.{name}.pushurl"),
                ],
                cancel,
            )
            .await?;
        }
    }
    Ok(())
}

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

pub async fn add_remote(
    path: impl AsRef<Path>,
    name: &str,
    fetch_url: &str,
    push_url: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let path = path.as_ref();
    let name = validate_remote_name(name)?;
    let fetch_url = validate_remote_url(fetch_url, "fetch URL")?;
    let push_url = normalize_push_url(push_url)?;
    if remotes(path, cancel)
        .await?
        .iter()
        .any(|remote| remote.name == name)
    {
        return Err(BackendError::InvalidInput(format!(
            "remote already exists: {name}"
        )));
    }
    run_git_checked(
        path,
        &[
            "remote".to_owned(),
            "add".to_owned(),
            name.clone(),
            fetch_url.clone(),
        ],
        cancel,
    )
    .await?;
    set_remote_push_url(path, &name, &fetch_url, push_url.as_deref(), cancel).await?;
    Ok(())
}

pub async fn update_remote(
    path: impl AsRef<Path>,
    name: &str,
    new_name: &str,
    fetch_url: &str,
    push_url: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let path = path.as_ref();
    let name = validate_remote_name(name)?;
    let new_name = validate_remote_name(new_name)?;
    let fetch_url = validate_remote_url(fetch_url, "fetch URL")?;
    let push_url = normalize_push_url(push_url)?;
    let existing = remotes(path, cancel).await?;
    if !existing.iter().any(|remote| remote.name == name) {
        return Err(BackendError::InvalidInput(format!(
            "unknown remote: {name}"
        )));
    }
    if new_name != name && existing.iter().any(|remote| remote.name == new_name) {
        return Err(BackendError::InvalidInput(format!(
            "remote already exists: {new_name}"
        )));
    }
    if new_name != name {
        run_git_checked(
            path,
            &[
                "remote".to_owned(),
                "rename".to_owned(),
                name,
                new_name.clone(),
            ],
            cancel,
        )
        .await?;
    }
    run_git_checked(
        path,
        &[
            "remote".to_owned(),
            "set-url".to_owned(),
            new_name.clone(),
            fetch_url.clone(),
        ],
        cancel,
    )
    .await?;
    set_remote_push_url(path, &new_name, &fetch_url, push_url.as_deref(), cancel).await?;
    Ok(())
}

pub async fn remove_remote(
    path: impl AsRef<Path>,
    name: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let path = path.as_ref();
    let name = validate_remote_name(name)?;
    if !remotes(path, cancel)
        .await?
        .iter()
        .any(|remote| remote.name == name)
    {
        return Err(BackendError::InvalidInput(format!(
            "unknown remote: {name}"
        )));
    }
    run_git_checked(
        path,
        &["remote".to_owned(), "remove".to_owned(), name],
        cancel,
    )
    .await?;
    Ok(())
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

use super::*;

pub async fn refs(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<Vec<RefInfo>, BackendError> {
    let output = run_git_checked(
        path,
        &[
            "for-each-ref".to_owned(),
            "--format=%(refname)%09%(objectname)%09%(refname:short)%09%(HEAD)".to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(parse_refs(&output.stdout))
}

pub async fn stashes(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<Vec<StashEntry>, BackendError> {
    let output = run_git_checked(
        path,
        &[
            "stash".to_owned(),
            "list".to_owned(),
            "--format=%gd%x09%H%x09%P%x09%gs".to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(parse_stashes(&output.stdout))
}

pub async fn stage_paths(
    path: impl AsRef<Path>,
    paths: &[String],
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_relative_paths(paths)?;
    if paths.is_empty() {
        return Ok(());
    }
    let mut args = vec!["add".to_owned(), "-A".to_owned(), "--".to_owned()];
    args.extend(paths.iter().cloned());
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn unstage_paths(
    path: impl AsRef<Path>,
    paths: &[String],
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_relative_paths(paths)?;
    if paths.is_empty() {
        return Ok(());
    }

    let path = path.as_ref();
    let mut args = if has_head(path, cancel).await? {
        vec!["restore".to_owned(), "--staged".to_owned(), "--".to_owned()]
    } else {
        vec![
            "rm".to_owned(),
            "--cached".to_owned(),
            "--ignore-unmatch".to_owned(),
            "--".to_owned(),
        ]
    };
    args.extend(paths.iter().cloned());
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub(super) async fn has_head(
    path: &Path,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let output = run_git(
        path,
        &[
            "rev-parse".to_owned(),
            "--verify".to_owned(),
            "--quiet".to_owned(),
            "HEAD".to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(output.status.success())
}

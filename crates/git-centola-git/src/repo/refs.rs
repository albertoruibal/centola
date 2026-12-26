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

pub async fn revert_paths(
    path: impl AsRef<Path>,
    paths: &[String],
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_relative_paths(paths)?;
    if paths.is_empty() {
        return Ok(());
    }

    let path = path.as_ref();
    let has_head = has_head(path, cancel).await?;
    let mut tracked = Vec::new();
    let mut untracked = Vec::new();
    for file in paths {
        let in_head = if has_head {
            let output = run_git(
                path,
                &[
                    "ls-tree".to_owned(),
                    "HEAD".to_owned(),
                    "--".to_owned(),
                    file.clone(),
                ],
                cancel,
            )
            .await?;
            output.status.success() && !output.stdout.trim().is_empty()
        } else {
            false
        };
        if in_head {
            tracked.push(file.clone());
        } else {
            untracked.push(file.clone());
        }
    }

    if !tracked.is_empty() {
        let mut args = vec![
            "restore".to_owned(),
            "--source=HEAD".to_owned(),
            "--staged".to_owned(),
            "--worktree".to_owned(),
            "--".to_owned(),
        ];
        args.extend(tracked);
        run_git_checked(path, &args, cancel).await?;
    }

    if !untracked.is_empty() {
        let mut args = vec![
            "rm".to_owned(),
            "--cached".to_owned(),
            "--force".to_owned(),
            "--ignore-unmatch".to_owned(),
            "--".to_owned(),
        ];
        args.extend(untracked.iter().cloned());
        run_git_checked(path, &args, cancel).await?;
        let root = fs::canonicalize(path)?;
        for file in untracked {
            let relative = Path::new(&file);
            let parent = relative.parent().unwrap_or(Path::new(""));
            let parent = fs::canonicalize(root.join(parent))?;
            if !parent.starts_with(&root) {
                return Err(BackendError::InvalidInput(format!(
                    "{file} is outside the repository"
                )));
            }
            let Some(name) = relative.file_name() else {
                continue;
            };
            let full = parent.join(name);
            match fs::symlink_metadata(&full) {
                Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(&full)?,
                Ok(_) => fs::remove_file(&full)?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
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

use super::*;

pub async fn conflicts(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<Vec<ConflictEntry>, BackendError> {
    let status = status(path, cancel).await?;
    Ok(status
        .files
        .into_iter()
        .filter(|file| file.status.is_unmerged())
        .map(|file| ConflictEntry {
            path: file.path,
            status: file.status,
        })
        .collect())
}

pub async fn conflict_sides(
    path: impl AsRef<Path>,
    file_path: &str,
    cancel: &CancellationToken,
) -> Result<ConflictSides, BackendError> {
    validate_relative_path(file_path)?;
    let path = path.as_ref();

    let base = read_stage(path, 1, file_path, cancel).await?;
    let ours = read_stage(path, 2, file_path, cancel).await?;
    let theirs = read_stage(path, 3, file_path, cancel).await?;
    let result = match resolve_repo_path(path, file_path, false) {
        Ok(resolved) => match fs::read(resolved) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error.into()),
        },
        Err(BackendError::InvalidInput(message)) => {
            return Err(BackendError::InvalidInput(message));
        }
        Err(error) => return Err(error),
    };
    let binary = [&base, &ours, &theirs]
        .iter()
        .any(|side| side.as_ref().is_some_and(|content| content.contains('\0')))
        || result.contains('\0');

    Ok(ConflictSides {
        path: file_path.to_owned(),
        base,
        ours,
        theirs,
        result,
        binary,
    })
}

async fn read_stage(
    path: &Path,
    stage: u8,
    file_path: &str,
    cancel: &CancellationToken,
) -> Result<Option<String>, BackendError> {
    let output = run_git(
        path,
        &["show".to_owned(), format!(":{stage}:{file_path}")],
        cancel,
    )
    .await?;
    if output.status.success() {
        Ok(Some(output.stdout))
    } else {
        Ok(None)
    }
}

pub async fn resolve_conflict(
    path: impl AsRef<Path>,
    file_path: &str,
    content: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_relative_path(file_path)?;
    let path = path.as_ref();
    write_working_file(path, file_path, content)?;
    run_git_checked(
        path,
        &["add".to_owned(), "--".to_owned(), file_path.to_owned()],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn resolve_conflict_side(
    path: impl AsRef<Path>,
    file_path: &str,
    side: ConflictResolution,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_relative_path(file_path)?;
    let path = path.as_ref();
    let side = match side {
        ConflictResolution::Ours => "--ours",
        ConflictResolution::Theirs => "--theirs",
    };
    let checkout = run_git(
        path,
        &[
            "checkout".to_owned(),
            side.to_owned(),
            "--".to_owned(),
            file_path.to_owned(),
        ],
        cancel,
    )
    .await?;
    if !checkout.status.success() {
        // The chosen side may not exist for this path; fall back to removing it
        // from the index. Surface a failure instead of letting the follow-up
        // `git add` produce a misleading error.
        run_git_checked(
            path,
            &[
                "rm".to_owned(),
                "-f".to_owned(),
                "-q".to_owned(),
                "--".to_owned(),
                file_path.to_owned(),
            ],
            cancel,
        )
        .await?;
    }
    run_git_checked(
        path,
        &[
            "add".to_owned(),
            "-A".to_owned(),
            "--".to_owned(),
            file_path.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(())
}

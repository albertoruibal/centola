use super::*;

pub async fn init(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<DiscoveredRepo, BackendError> {
    let path = path.as_ref();
    if path.exists() {
        if !path.is_dir() {
            return Err(BackendError::InvalidInput(format!(
                "{} is not a directory",
                path.display()
            )));
        }
    } else {
        fs::create_dir_all(path)?;
    }

    run_git_checked(path, &["init".to_owned()], cancel).await?;
    discover(path, cancel).await
}

pub async fn discover(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<DiscoveredRepo, BackendError> {
    let path = fs::canonicalize(path.as_ref())?;
    if !path.is_dir() {
        return Err(BackendError::NotARepository(path));
    }

    // A directory that is not inside a git worktree is a normal user pick,
    // not a broken repository: report it as `NotARepository` so the UI can
    // offer to initialize git there.
    let work_tree = run_git(
        &path,
        &["rev-parse".to_owned(), "--is-inside-work-tree".to_owned()],
        cancel,
    )
    .await;
    match work_tree {
        Ok(output) if output.status.success() && output.stdout.trim() == "true" => {}
        Ok(_) => return Err(BackendError::NotARepository(path)),
        Err(error) => return Err(error),
    }

    let root = run_git_checked(
        &path,
        &["rev-parse".to_owned(), "--show-toplevel".to_owned()],
        cancel,
    )
    .await?;
    let root = PathBuf::from(root.stdout.trim());
    let root = fs::canonicalize(root)?;

    let common_dir = run_git_checked(
        &path,
        &["rev-parse".to_owned(), "--git-common-dir".to_owned()],
        cancel,
    )
    .await?;
    let git_dir = PathBuf::from(common_dir.stdout.trim());
    let git_dir = if git_dir.is_absolute() {
        git_dir
    } else {
        path.join(git_dir)
    };
    let git_dir = fs::canonicalize(git_dir)?;
    cleanup_rebase_temp(&git_dir);

    let name = root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.display().to_string());

    Ok(DiscoveredRepo {
        root,
        git_dir,
        name,
    })
}

fn cleanup_rebase_temp(git_dir: &Path) {
    if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        return;
    }
    let Ok(entries) = fs::read_dir(git_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("centola-rebase-") {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

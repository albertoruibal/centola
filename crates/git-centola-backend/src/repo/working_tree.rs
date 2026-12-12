use super::*;

pub fn read_working_file(root: impl AsRef<Path>, file_path: &str) -> Result<String, BackendError> {
    let path = resolve_repo_path(root.as_ref(), file_path, true)?;
    Ok(fs::read_to_string(path)?)
}

pub fn write_working_file(
    root: impl AsRef<Path>,
    file_path: &str,
    content: &str,
) -> Result<(), BackendError> {
    let path = resolve_repo_path(root.as_ref(), file_path, false)?;
    fs::write(path, content)?;
    Ok(())
}

pub(crate) fn resolve_repo_path(
    root: &Path,
    file_path: &str,
    must_exist: bool,
) -> Result<PathBuf, BackendError> {
    let relative = Path::new(file_path);
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::RootDir))
    {
        return Err(BackendError::InvalidInput(format!(
            "{file_path} is outside the repository"
        )));
    }

    let root = fs::canonicalize(root)?;
    let joined = root.join(relative);
    if must_exist {
        let canonical = fs::canonicalize(&joined)?;
        if !canonical.starts_with(&root) {
            return Err(BackendError::InvalidInput(format!(
                "{file_path} is outside the repository"
            )));
        }
        return Ok(canonical);
    }

    if joined.exists() {
        let canonical = fs::canonicalize(&joined)?;
        if !canonical.starts_with(&root) {
            return Err(BackendError::InvalidInput(format!(
                "{file_path} is outside the repository"
            )));
        }
        return Ok(canonical);
    }

    let parent = joined
        .parent()
        .ok_or_else(|| BackendError::InvalidInput("file path has no parent".to_owned()))?;
    fs::create_dir_all(parent)?;
    let parent = fs::canonicalize(parent)?;
    if !parent.starts_with(&root) {
        return Err(BackendError::InvalidInput(format!(
            "{file_path} is outside the repository"
        )));
    }
    let name = joined
        .file_name()
        .ok_or_else(|| BackendError::InvalidInput("file path has no file name".to_owned()))?;
    Ok(parent.join(name))
}

pub async fn origin_url(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<Option<String>, BackendError> {
    let output = run_git(
        path,
        &[
            "remote".to_owned(),
            "get-url".to_owned(),
            "origin".to_owned(),
        ],
        cancel,
    )
    .await?;
    if output.status.success() {
        let url = output.stdout.trim();
        Ok((!url.is_empty()).then(|| url.to_owned()))
    } else {
        Ok(None)
    }
}

pub async fn current_branch(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<Option<String>, BackendError> {
    let output = run_git(
        path,
        &[
            "symbolic-ref".to_owned(),
            "--quiet".to_owned(),
            "--short".to_owned(),
            "HEAD".to_owned(),
        ],
        cancel,
    )
    .await?;
    if output.status.success() {
        Ok(Some(output.stdout.trim().to_owned()))
    } else {
        Ok(None)
    }
}

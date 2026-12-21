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
        || relative.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(BackendError::InvalidInput(format!(
            "{file_path} is outside the repository"
        )));
    }

    let root = fs::canonicalize(root)?;
    let components: Vec<&std::ffi::OsStr> = relative
        .components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(name),
            Component::CurDir => None,
            _ => None,
        })
        .collect();
    if components.is_empty() {
        return Err(BackendError::InvalidInput(
            "file path cannot be empty".to_owned(),
        ));
    }

    if must_exist {
        let canonical = fs::canonicalize(root.join(relative))?;
        if !canonical.starts_with(&root) {
            return Err(BackendError::InvalidInput(format!(
                "{file_path} is outside the repository"
            )));
        }
        return Ok(canonical);
    }

    let mut resolved = root.clone();
    for (index, name) in components.iter().enumerate() {
        let candidate = resolved.join(name);
        let last = index + 1 == components.len();
        match fs::symlink_metadata(&candidate) {
            Ok(_) => {
                let canonical = fs::canonicalize(&candidate)?;
                if !canonical.starts_with(&root) {
                    return Err(BackendError::InvalidInput(format!(
                        "{file_path} is outside the repository"
                    )));
                }
                if last {
                    return Ok(canonical);
                }
                resolved = canonical;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if last {
                    return Ok(candidate);
                }
                let mut target = candidate;
                for missing in &components[index + 1..components.len().saturating_sub(1)] {
                    target.push(missing);
                }
                fs::create_dir_all(&target)?;
                target.push(components.last().expect("non-empty components"));
                return Ok(target);
            }
            Err(error) => return Err(error.into()),
        }
    }
    Err(BackendError::InvalidInput(
        "file path has no file name".to_owned(),
    ))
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

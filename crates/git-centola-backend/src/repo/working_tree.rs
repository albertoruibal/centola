use super::*;
use git_centola_types::FileNodeInfo;

pub fn read_working_file(root: impl AsRef<Path>, file_path: &str) -> Result<String, BackendError> {
    let path = resolve_repo_path(root.as_ref(), file_path, true)?;
    Ok(fs::read_to_string(path)?)
}

fn validate_entry_name(name: &str) -> Result<(), BackendError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        return Err(BackendError::InvalidInput(format!(
            "{name:?} is not a valid file name"
        )));
    }
    Ok(())
}

fn canonical_worktree_root(root: &Path) -> Result<PathBuf, BackendError> {
    let root = fs::canonicalize(root)?;
    if !root.join(".git").exists() {
        return Err(BackendError::InvalidInput(format!(
            "{} is not a git worktree",
            root.display()
        )));
    }
    Ok(root)
}

fn reject_git_internal(relative: &str) -> Result<(), BackendError> {
    if relative
        .split(['/', '\\'])
        .any(|component| component == ".git")
    {
        return Err(BackendError::InvalidInput(
            "cannot modify paths inside .git".to_owned(),
        ));
    }
    Ok(())
}

fn split_entry_path(relative: &str) -> Result<(String, String), BackendError> {
    let path = Path::new(relative);
    if path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(BackendError::InvalidInput(format!(
            "{relative} is outside the repository"
        )));
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| BackendError::InvalidInput("path has no file name".to_owned()))?;
    validate_entry_name(&name)?;
    reject_git_internal(relative)?;
    let parent = path
        .parent()
        .map(|parent| parent.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    Ok((parent, name))
}

pub fn list_directory(
    root: impl AsRef<Path>,
    dir_path: &str,
) -> Result<Vec<FileNodeInfo>, BackendError> {
    let root = canonical_worktree_root(root.as_ref())?;
    let relative = dir_path.trim_matches('/');
    let dir = if relative.is_empty() {
        root.clone()
    } else {
        let resolved = resolve_repo_path(&root, relative, true)?;
        if !resolved.is_dir() {
            return Err(BackendError::InvalidInput(format!(
                "{relative} is not a directory"
            )));
        }
        resolved
    };
    let mut entries = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let is_dir = if file_type.is_symlink() {
            fs::metadata(entry.path())
                .map(|metadata| metadata.is_dir())
                .unwrap_or(false)
        } else {
            file_type.is_dir()
        };
        let path = if relative.is_empty() {
            name.clone()
        } else {
            format!("{relative}/{name}")
        };
        entries.push(FileNodeInfo { path, name, is_dir });
    }
    entries.sort_by(|left, right| {
        right
            .is_dir
            .cmp(&left.is_dir)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    Ok(entries)
}

pub fn create_entry(
    root: impl AsRef<Path>,
    file_path: &str,
    is_dir: bool,
) -> Result<(), BackendError> {
    let root = canonical_worktree_root(root.as_ref())?;
    let relative = file_path.trim_matches('/');
    let (parent, name) = split_entry_path(relative)?;
    let parent_dir = if parent.is_empty() {
        root
    } else {
        let resolved = resolve_repo_path(&root, &parent, true)?;
        if !resolved.is_dir() {
            return Err(BackendError::InvalidInput(format!(
                "{parent} is not a directory"
            )));
        }
        resolved
    };
    let target = parent_dir.join(&name);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(BackendError::InvalidInput(format!(
            "{relative} already exists"
        )));
    }
    if is_dir {
        fs::create_dir(&target)?;
    } else {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
    }
    Ok(())
}

fn resolve_parent_dir(root: &Path, relative: &str) -> Result<(PathBuf, String), BackendError> {
    let (parent, name) = split_entry_path(relative)?;
    let parent_dir = if parent.is_empty() {
        root.to_path_buf()
    } else {
        let resolved = resolve_repo_path(root, &parent, true)?;
        if !resolved.is_dir() {
            return Err(BackendError::InvalidInput(format!(
                "{parent} is not a directory"
            )));
        }
        resolved
    };
    Ok((parent_dir, name))
}

pub fn rename_entry(
    root: impl AsRef<Path>,
    file_path: &str,
    new_name: &str,
) -> Result<String, BackendError> {
    let root = canonical_worktree_root(root.as_ref())?;
    let relative = file_path.trim_matches('/');
    validate_entry_name(new_name)?;
    reject_git_internal(relative)?;
    reject_git_internal(new_name)?;
    if relative.is_empty() {
        return Err(BackendError::InvalidInput(
            "cannot rename the worktree root".to_owned(),
        ));
    }
    let (parent, name) = resolve_parent_dir(&root, relative)?;
    let source = parent.join(&name);
    fs::symlink_metadata(&source)?;
    let target = parent.join(new_name);
    if target == source {
        return Ok(relative.to_owned());
    }
    if fs::symlink_metadata(&target).is_ok() {
        return Err(BackendError::InvalidInput(format!(
            "{new_name} already exists"
        )));
    }
    fs::rename(&source, &target)?;
    let to = match relative.rsplit_once('/') {
        Some((prefix, _)) => format!("{prefix}/{new_name}"),
        None => new_name.to_owned(),
    };
    Ok(to)
}

pub fn delete_entry(
    root: impl AsRef<Path>,
    file_path: &str,
    recursive: bool,
) -> Result<(), BackendError> {
    let root = canonical_worktree_root(root.as_ref())?;
    let relative = file_path.trim_matches('/');
    reject_git_internal(relative)?;
    if relative.is_empty() {
        return Err(BackendError::InvalidInput(
            "cannot delete the worktree root".to_owned(),
        ));
    }
    let (parent, name) = resolve_parent_dir(&root, relative)?;
    let target = parent.join(&name);
    let metadata = fs::symlink_metadata(&target)?;
    if metadata.file_type().is_symlink() {
        fs::remove_file(&target)?;
    } else if metadata.is_dir() {
        if recursive {
            fs::remove_dir_all(&target)?;
        } else {
            fs::remove_dir(&target)?;
        }
    } else {
        fs::remove_file(&target)?;
    }
    Ok(())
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

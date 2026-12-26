use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::agent::tools::safe_repo_path;
use crate::error::BackendError;

pub(super) fn resolve_existing(root: &Path, rel: &str) -> Result<(String, PathBuf), BackendError> {
    let rel = safe_repo_path(rel)?;
    let root_canon = root.canonicalize()?;
    let candidate = root_canon.join(&rel);
    ensure_existing_ancestor_under(&root_canon, &candidate)?;
    let resolved = candidate.canonicalize().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            BackendError::InvalidInput(format!("{rel} does not exist in the worktree"))
        } else {
            BackendError::Io(error)
        }
    })?;
    if !resolved.starts_with(&root_canon) {
        return Err(BackendError::InvalidInput(format!(
            "path outside repository: {rel}"
        )));
    }
    Ok((rel, resolved))
}

pub(super) fn prepare_write_path(
    root: &Path,
    rel: &str,
) -> Result<(String, PathBuf), BackendError> {
    let rel = safe_repo_path(rel)?;
    let root_canon = root.canonicalize()?;
    let candidate = root_canon.join(&rel);
    if let Ok(metadata) = candidate.symlink_metadata()
        && metadata.file_type().is_symlink()
    {
        return Err(BackendError::InvalidInput(format!(
            "refusing to write through symlink: {rel}"
        )));
    }
    ensure_existing_ancestor_under(&root_canon, &candidate)?;

    let parent = candidate
        .parent()
        .ok_or_else(|| BackendError::InvalidInput(format!("path has no parent: {rel}")))?;
    std::fs::create_dir_all(parent)?;
    let parent_canon = parent.canonicalize()?;
    if !parent_canon.starts_with(&root_canon) {
        return Err(BackendError::InvalidInput(format!(
            "path outside repository: {rel}"
        )));
    }
    Ok((rel, candidate))
}

/// Ensure the nearest existing ancestor of `candidate` resolves under `root`,
/// so a symlinked directory cannot redirect host-side file tools outside the
/// worktree.
pub(super) fn ensure_existing_ancestor_under(
    root: &Path,
    candidate: &Path,
) -> Result<(), BackendError> {
    let mut ancestor = candidate;
    loop {
        if ancestor.exists() {
            let resolved = ancestor.canonicalize()?;
            if !resolved.starts_with(root) {
                return Err(BackendError::InvalidInput(format!(
                    "path outside repository: {}",
                    candidate.display()
                )));
            }
            return Ok(());
        }
        ancestor = ancestor.parent().ok_or_else(|| {
            BackendError::InvalidInput(format!("path outside repository: {}", candidate.display()))
        })?;
    }
}

#[cfg(unix)]
pub(super) fn read_no_follow(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(text)
}

#[cfg(not(unix))]
pub(super) fn read_no_follow(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

#[cfg(unix)]
pub(super) fn write_no_follow(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    file.write_all(content.as_bytes())
}

#[cfg(not(unix))]
pub(super) fn write_no_follow(path: &Path, content: &str) -> std::io::Result<()> {
    std::fs::write(path, content)
}

pub(crate) fn string_field<'a>(args: &'a Value, key: &str) -> Result<&'a str, BackendError> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| BackendError::InvalidInput(format!("missing string field {key:?}")))
}

pub(crate) fn non_empty_string<'a>(args: &'a Value, key: &str) -> Result<&'a str, BackendError> {
    string_field(args, key).and_then(|value| {
        if value.trim().is_empty() {
            Err(BackendError::InvalidInput(format!(
                "{key:?} must not be empty"
            )))
        } else {
            Ok(value)
        }
    })
}

pub(crate) fn usize_field(args: &Value, key: &str) -> Option<usize> {
    args.get(key)
        .and_then(Value::as_u64)
        .map(|value| value as usize)
}

pub(crate) fn bool_field(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(false)
}

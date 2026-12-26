use super::*;

pub async fn status(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<RepoStatus, BackendError> {
    let path = path.as_ref();
    let output = run_git_checked(
        path,
        &[
            "status".to_owned(),
            "--porcelain=v1".to_owned(),
            "--branch".to_owned(),
            "-z".to_owned(),
            "--untracked-files=normal".to_owned(),
        ],
        cancel,
    )
    .await?;
    let mut status = parse_status(&output.stdout);
    status.operation = operation_state(path, cancel).await?;
    Ok(status)
}

/// Status with per-file line counts relative to `HEAD`, matching the patch
/// returned by [`worktree_patch`].
pub async fn status_with_stats(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<RepoStatus, BackendError> {
    let path = path.as_ref();
    let mut status = status(path, cancel).await?;
    if status.files.is_empty() {
        return Ok(status);
    }
    let base = if has_head(path, cancel).await? {
        "HEAD"
    } else {
        EMPTY_TREE
    };
    let output = run_git(
        path,
        &[
            "diff".to_owned(),
            "--numstat".to_owned(),
            "-z".to_owned(),
            "--find-renames".to_owned(),
            "--no-ext-diff".to_owned(),
            base.to_owned(),
            "--".to_owned(),
        ],
        cancel,
    )
    .await?;
    let stats: HashMap<String, ChangedFile> = if output.status.success() {
        parse_numstat(&output.stdout)
            .into_iter()
            .map(|file| (file.path.clone(), file))
            .collect()
    } else {
        HashMap::new()
    };
    for file in &mut status.files {
        if let Some(stat) = stats.get(&file.path) {
            file.additions = stat.additions;
            file.deletions = stat.deletions;
            file.binary = stat.binary;
        } else if file.status.index == '?' && file.status.worktree == '?' {
            let (additions, deletions, binary) = count_untracked_file(path, &file.path);
            file.additions = additions;
            file.deletions = deletions;
            file.binary = binary;
        }
    }
    Ok(status)
}

fn count_untracked_file(path: &Path, relative: &str) -> (u32, u32, bool) {
    let full = path.join(relative);
    let Ok(metadata) = fs::symlink_metadata(&full) else {
        return (0, 0, false);
    };
    if metadata.file_type().is_symlink() {
        let count = fs::read_link(&full)
            .ok()
            .map(|target| target.to_string_lossy().lines().count().max(1) as u32)
            .unwrap_or(1);
        return (count, 0, false);
    }
    if !metadata.is_file() {
        return (0, 0, false);
    }
    let Ok(mut file) = fs::File::open(&full) else {
        return (0, 0, false);
    };
    let mut head = [0u8; 8000];
    let read = std::io::Read::read(&mut file, &mut head).unwrap_or(0);
    if head[..read].contains(&0) {
        return (0, 0, true);
    }
    let _ = std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(0));
    let mut reader = BufReader::new(file);
    let mut buffer = Vec::new();
    let mut additions: u32 = 0;
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) => break,
            Ok(_) => additions = additions.saturating_add(1),
            Err(_) => return (0, 0, false),
        }
    }
    (additions, 0, false)
}

pub async fn dirty_guard(
    path: impl AsRef<Path>,
    operation: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let count = status(path, cancel).await?.files.len();
    if count == 0 {
        return Ok(());
    }
    let changes = if count == 1 { "change" } else { "changes" };
    Err(BackendError::Conflict(format!(
        "{count} uncommitted {changes} — commit or stash before {operation}"
    )))
}

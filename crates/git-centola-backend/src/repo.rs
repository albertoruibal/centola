use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Component, Path, PathBuf};

use tokio_util::sync::CancellationToken;

use git_centola_types::{
    ChangedFile, Commit, CommitDetails, ConflictEntry, ConflictResolution, ConflictSides,
    FileContents, OperationKind, RebaseAction, RebasePlan, RebasePlanItem, RebaseTodoItem, RefInfo,
    RefKind, RemoteInfo, RemoteStatus, RepoStatus, ResetMode, StashEntry, StatusEntry, StatusFile,
    SubmoduleInfo, SubmoduleState, WorktreeInfo,
};

use crate::error::BackendError;
use crate::exec::{run_git, run_git_checked, run_git_with_env};

const COMMIT_FORMAT: &str = "%H%x1f%h%x1f%an%x1f%ae%x1f%aI%x1f%P%x1f%D%x1f%s%x1e";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredRepo {
    pub root: PathBuf,
    pub git_dir: PathBuf,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckoutOutcome {
    pub auto_stashed: bool,
    pub reapply_warning: Option<String>,
}

pub async fn discover(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<DiscoveredRepo, BackendError> {
    let path = fs::canonicalize(path.as_ref())?;
    if !path.is_dir() {
        return Err(BackendError::NotARepository(path));
    }

    let work_tree = run_git_checked(
        &path,
        &["rev-parse".to_owned(), "--is-inside-work-tree".to_owned()],
        cancel,
    )
    .await?;
    if work_tree.stdout.trim() != "true" {
        return Err(BackendError::NotARepository(path));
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
        root.join(git_dir)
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

pub async fn log(
    path: impl AsRef<Path>,
    limit: usize,
    cancel: &CancellationToken,
) -> Result<Vec<Commit>, BackendError> {
    log_page(path, 0, limit, cancel).await
}

pub async fn log_page(
    path: impl AsRef<Path>,
    skip: usize,
    limit: usize,
    cancel: &CancellationToken,
) -> Result<Vec<Commit>, BackendError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let output = run_git(
        path,
        &[
            "log".to_owned(),
            "--branches".to_owned(),
            "--remotes".to_owned(),
            "--tags".to_owned(),
            "HEAD".to_owned(),
            "--date-order".to_owned(),
            format!("--skip={skip}"),
            format!("--max-count={limit}"),
            "--date=iso-strict".to_owned(),
            format!("--pretty=format:{COMMIT_FORMAT}"),
        ],
        cancel,
    )
    .await?;

    if !output.status.success() {
        let stderr = output.stderr.to_ascii_lowercase();
        if stderr.contains("does not have any commits yet")
            || stderr.contains("bad default revision")
            || stderr.contains("unknown revision")
        {
            return Ok(Vec::new());
        }
        let code = output.status.code().unwrap_or(-1);
        let message = output
            .stderr
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("git command failed")
            .trim()
            .to_owned();
        return Err(git_centola_types::GitError::new(code, message, output.stderr).into());
    }

    Ok(parse_log(&output.stdout))
}

pub async fn recent_subjects(
    path: impl AsRef<Path>,
    limit: usize,
    cancel: &CancellationToken,
) -> Result<Vec<String>, BackendError> {
    let output = run_git(
        path,
        &[
            "log".to_owned(),
            "-n".to_owned(),
            limit.to_string(),
            "--format=%s".to_owned(),
        ],
        cancel,
    )
    .await?;
    if !output.status.success() {
        return Ok(Vec::new());
    }
    Ok(output
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect())
}

pub async fn commit_details(
    path: impl AsRef<Path>,
    id: &str,
    cancel: &CancellationToken,
) -> Result<CommitDetails, BackendError> {
    validate_commit_id(id)?;
    let path = path.as_ref();
    let commit_output = run_git_checked(
        path,
        &[
            "show".to_owned(),
            "-s".to_owned(),
            format!("--pretty=format:{COMMIT_FORMAT}"),
            id.to_owned(),
        ],
        cancel,
    )
    .await?;
    let commit = parse_log(&commit_output.stdout)
        .into_iter()
        .next()
        .ok_or_else(|| BackendError::InvalidInput(format!("commit {id} was not found")))?;

    let numstat = run_git_checked(
        path,
        &[
            "show".to_owned(),
            "--format=".to_owned(),
            "--numstat".to_owned(),
            "-z".to_owned(),
            "--find-renames".to_owned(),
            "--first-parent".to_owned(),
            id.to_owned(),
            "--".to_owned(),
        ],
        cancel,
    )
    .await?;

    Ok(CommitDetails {
        commit,
        files: parse_numstat(&numstat.stdout),
    })
}

pub async fn diff(
    path: impl AsRef<Path>,
    id: &str,
    file_path: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    validate_commit_id(id)?;
    let output = run_git_checked(
        path,
        &[
            "show".to_owned(),
            "--format=".to_owned(),
            "--no-color".to_owned(),
            "--no-ext-diff".to_owned(),
            "--find-renames".to_owned(),
            "--first-parent".to_owned(),
            FULL_DIFF_CONTEXT.to_owned(),
            id.to_owned(),
            "--".to_owned(),
            file_path.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(output.stdout)
}

const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

#[cfg(windows)]
const NULL_DEVICE: &str = "NUL";
#[cfg(not(windows))]
const NULL_DEVICE: &str = "/dev/null";

/// Render diffs with the whole file so viewers can show full context.
pub(crate) const FULL_DIFF_CONTEXT: &str = "--unified=1000000";

fn looks_binary(text: &str) -> bool {
    text.as_bytes().iter().take(8000).any(|byte| *byte == 0)
}

pub async fn worktree_patch(
    path: impl AsRef<Path>,
    file_path: &str,
    old_path: Option<&str>,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    validate_relative_path(file_path)?;
    if let Some(old_path) = old_path {
        validate_relative_path(old_path)?;
    }
    let path = path.as_ref();
    let mut paths = vec![file_path.to_owned()];
    if let Some(old_path) = old_path
        && old_path != file_path
    {
        paths.insert(0, old_path.to_owned());
    }
    let base = if has_head(path, cancel).await? {
        "HEAD"
    } else {
        EMPTY_TREE
    };
    let mut args = vec![
        "diff".to_owned(),
        "--no-color".to_owned(),
        "--find-renames".to_owned(),
        FULL_DIFF_CONTEXT.to_owned(),
        base.to_owned(),
        "--".to_owned(),
    ];
    args.extend(paths);
    let output = run_git(path, &args, cancel).await?;
    if output.status.success() {
        let patch = output.stdout.trim_end().to_owned();
        if !patch.is_empty() {
            return Ok(patch);
        }
    }

    let tracked = run_git(
        path,
        &[
            "ls-files".to_owned(),
            "--error-unmatch".to_owned(),
            "--".to_owned(),
            file_path.to_owned(),
        ],
        cancel,
    )
    .await?;
    if tracked.status.success() {
        return Ok(String::new());
    }

    let untracked = run_git(
        path,
        &[
            "diff".to_owned(),
            "--no-color".to_owned(),
            "--no-index".to_owned(),
            FULL_DIFF_CONTEXT.to_owned(),
            "--".to_owned(),
            NULL_DEVICE.to_owned(),
            file_path.to_owned(),
        ],
        cancel,
    )
    .await?;
    let patch = untracked.stdout.trim().to_owned();
    if patch.starts_with("diff --git") {
        Ok(patch)
    } else {
        Ok(String::new())
    }
}

async fn read_blob_at(path: &Path, spec: String, cancel: &CancellationToken) -> Option<String> {
    let output = run_git(path, &["show".to_owned(), spec], cancel)
        .await
        .ok()?;
    output.status.success().then_some(output.stdout)
}

pub async fn file_contents(
    path: impl AsRef<Path>,
    hash: Option<&str>,
    file_path: &str,
    old_path: Option<&str>,
    cancel: &CancellationToken,
) -> Result<FileContents, BackendError> {
    validate_relative_path(file_path)?;
    if let Some(old_path) = old_path {
        validate_relative_path(old_path)?;
    }
    let path = path.as_ref();
    let source = old_path.unwrap_or(file_path);
    let (original, modified) = if let Some(hash) = hash {
        validate_commit_id(hash)?;
        (
            read_blob_at(path, format!("{hash}^:{source}"), cancel).await,
            read_blob_at(path, format!("{hash}:{file_path}"), cancel).await,
        )
    } else {
        let original = if has_head(path, cancel).await? {
            read_blob_at(path, format!("HEAD:{source}"), cancel).await
        } else {
            None
        };
        let modified = fs::read(path.join(file_path))
            .ok()
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        (original, modified)
    };
    let binary = [&original, &modified]
        .iter()
        .any(|side| side.as_ref().is_some_and(|text| looks_binary(text)));
    Ok(FileContents {
        path: file_path.to_owned(),
        original: if binary { None } else { original },
        modified: if binary { None } else { modified },
        binary,
    })
}

pub async fn selected_worktree_diffs(
    path: impl AsRef<Path>,
    files: &[String],
    max_chars: usize,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    validate_relative_paths(files)?;
    let path = path.as_ref();
    let status = status(path, cancel).await?;
    let selected: HashSet<&str> = files.iter().map(String::as_str).collect();
    let mut parts = Vec::new();
    let mut total = 0usize;
    for entry in status.files {
        if !selected.contains(entry.path.as_str()) {
            continue;
        }
        let patch = worktree_patch(path, &entry.path, entry.old_path.as_deref(), cancel)
            .await
            .unwrap_or_default();
        if patch.trim().is_empty() || patch.contains("Binary files") {
            continue;
        }
        let remaining = max_chars.saturating_sub(total);
        if remaining == 0 {
            break;
        }
        let slice = truncate_patch(&patch, remaining);
        total += slice.len();
        parts.push(slice);
    }
    Ok(parts.join("\n\n"))
}

fn truncate_patch(patch: &str, remaining: usize) -> String {
    if patch.len() > remaining {
        let boundary = patch.floor_char_boundary(remaining);
        format!("{}\n… [truncated]", &patch[..boundary])
    } else {
        patch.to_owned()
    }
}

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
    let Ok(file) = fs::File::open(path.join(relative)) else {
        return (0, 0, false);
    };
    let mut reader = BufReader::new(file);
    let mut buffer = Vec::new();
    let mut additions: u32 = 0;
    let mut first_chunk = true;
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) => break,
            Ok(_) => {
                if first_chunk {
                    first_chunk = false;
                    if buffer.iter().take(8000).any(|byte| *byte == 0) {
                        return (0, 0, true);
                    }
                }
                additions = additions.saturating_add(1);
            }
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

pub async fn operation_state(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<Option<OperationKind>, BackendError> {
    let output = run_git_checked(
        path.as_ref(),
        &["rev-parse".to_owned(), "--absolute-git-dir".to_owned()],
        cancel,
    )
    .await?;
    let git_dir = PathBuf::from(output.stdout.trim());
    let exists = |name: &str| git_dir.join(name).exists();

    let operation = if exists("rebase-merge") || exists("rebase-apply") {
        Some(OperationKind::Rebase)
    } else if exists("MERGE_HEAD") {
        Some(OperationKind::Merge)
    } else if exists("CHERRY_PICK_HEAD") {
        Some(OperationKind::CherryPick)
    } else if exists("REVERT_HEAD") {
        Some(OperationKind::Revert)
    } else {
        None
    };
    Ok(operation)
}

pub async fn abort_operation(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<OperationKind, BackendError> {
    let path = path.as_ref();
    let Some(operation) = operation_state(path, cancel).await? else {
        return Err(BackendError::InvalidInput(
            "no merge, rebase, cherry-pick, or revert is in progress".to_owned(),
        ));
    };
    let command = operation_command(operation);
    run_git_checked(path, &[command.to_owned(), "--abort".to_owned()], cancel).await?;
    if operation == OperationKind::Rebase {
        let _ = discover(path, cancel).await;
    }
    Ok(operation)
}

fn operation_command(operation: OperationKind) -> &'static str {
    match operation {
        OperationKind::Merge => "merge",
        OperationKind::CherryPick => "cherry-pick",
        OperationKind::Revert => "revert",
        OperationKind::Rebase => "rebase",
    }
}

pub async fn rebase(
    path: impl AsRef<Path>,
    upstream: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_revision(upstream)?;
    dirty_guard(path.as_ref(), "rebasing", cancel).await?;
    run_git_checked(
        path,
        &[
            "-c".to_owned(),
            "core.editor=true".to_owned(),
            "rebase".to_owned(),
            upstream.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(())
}

async fn resolve_commit(
    path: &Path,
    revision: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let output = run_git_checked(
        path,
        &[
            "rev-parse".to_owned(),
            "--verify".to_owned(),
            format!("{revision}^{{commit}}"),
        ],
        cancel,
    )
    .await?;
    Ok(output.stdout.trim().to_owned())
}

pub async fn load_rebase_plan(
    path: impl AsRef<Path>,
    onto: &str,
    cancel: &CancellationToken,
) -> Result<RebasePlan, BackendError> {
    validate_revision(onto)?;
    let path = path.as_ref();
    dirty_guard(path, "rebasing", cancel).await?;
    let onto = resolve_commit(path, onto, cancel).await?;
    let output = run_git_checked(
        path,
        &[
            "log".to_owned(),
            "--reverse".to_owned(),
            "--pretty=format:%H%x1f%s%x1f%an%x1f%at".to_owned(),
            format!("{onto}..HEAD"),
        ],
        cancel,
    )
    .await?;

    let mut items = Vec::new();
    for line in output.stdout.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let mut fields = line.split('\x1f');
        items.push(RebasePlanItem {
            hash: fields.next().unwrap_or_default().to_owned(),
            subject: fields.next().unwrap_or_default().to_owned(),
            author: fields.next().unwrap_or_default().to_owned(),
            timestamp: fields
                .next()
                .and_then(|value| value.trim().parse().ok())
                .unwrap_or(0),
        });
    }
    Ok(RebasePlan { onto, items })
}

pub async fn execute_rebase(
    path: impl AsRef<Path>,
    onto: &str,
    items: &[RebaseTodoItem],
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let path = path.as_ref();
    dirty_guard(path, "rebasing", cancel).await?;
    if items.is_empty() {
        return Err(BackendError::InvalidInput(
            "empty rebase todo: nothing to rebase".to_owned(),
        ));
    }

    let plan = load_rebase_plan(path, onto, cancel).await?;
    let known: HashSet<String> = plan.items.iter().map(|item| item.hash.clone()).collect();
    let mut resolved = Vec::with_capacity(items.len());
    for item in items {
        let hash = resolve_commit(path, &item.hash, cancel)
            .await
            .map_err(|_| {
                BackendError::InvalidInput(format!(
                    "unknown commit {}: commit is not in the rebase range",
                    item.hash
                ))
            })?;
        if !known.contains(&hash) {
            return Err(BackendError::InvalidInput(format!(
                "unknown commit {}: commit is not in the rebase range",
                item.hash
            )));
        }
        resolved.push(RebaseTodoItem {
            hash,
            ..item.clone()
        });
    }

    let discovered = discover(path, cancel).await?;
    let rebase_dir = discovered.git_dir.join(format!(
        "centola-rebase-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&rebase_dir)?;
    let mut todo = Vec::new();
    let mut have_kept = false;
    for (index, item) in resolved.iter().enumerate() {
        match item.action {
            RebaseAction::Drop => {
                todo.push(format!("drop {}", item.hash));
                continue;
            }
            RebaseAction::Reword | RebaseAction::Squash => {
                if item
                    .message
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
                {
                    return Err(BackendError::InvalidInput(format!(
                        "{:?} needs a message",
                        item.action
                    )));
                }
            }
            RebaseAction::Pick => {}
        }
        if item.action == RebaseAction::Squash {
            if !have_kept {
                return Err(BackendError::InvalidInput(
                    "cannot squash first commit: nothing to squash into".to_owned(),
                ));
            }
            todo.push(format!("fixup {}", item.hash));
        } else {
            todo.push(format!("pick {}", item.hash));
            have_kept = true;
        }
        if matches!(item.action, RebaseAction::Reword | RebaseAction::Squash) {
            let message_path = rebase_dir.join(format!("msg-{index}"));
            fs::write(
                &message_path,
                format!("{}\n", item.message.as_deref().unwrap_or("").trim()),
            )?;
            todo.push(format!(
                "exec git -c commit.gpgSign=false commit --amend -F {}",
                shell_quote(&message_path)
            ));
        }
    }

    let sequence_editor = rebase_dir.join("seq-editor.sh");
    fs::write(
        &sequence_editor,
        format!(
            "#!/bin/sh\ncat > \"$1\" <<'CENTOLA_TODO_EOF'\n{}\nCENTOLA_TODO_EOF\n",
            todo.join("\n")
        ),
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&sequence_editor, fs::Permissions::from_mode(0o755))?;
    }
    let editor = format!("sh {}", shell_quote(&sequence_editor));

    let output = run_git_with_env(
        path,
        &[
            "-c".to_owned(),
            "core.editor=true".to_owned(),
            "rebase".to_owned(),
            "-i".to_owned(),
            plan.onto,
        ],
        &[("GIT_SEQUENCE_EDITOR", editor.as_str())],
        cancel,
    )
    .await?
    .ensure_success()?;
    let _ = fs::remove_dir_all(&rebase_dir);
    Ok(output.stdout.trim().to_owned())
}

fn shell_quote(path: &Path) -> String {
    #[cfg(windows)]
    let text = {
        let mut text = path.to_string_lossy().into_owned();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            text = format!("//{rest}");
        } else if let Some(rest) = text.strip_prefix(r"\\?\") {
            text = rest.to_owned();
        }
        text.replace('\\', "/")
    };
    #[cfg(not(windows))]
    let text = path.to_string_lossy().into_owned();
    let text = text.replace('\'', "'\\''");
    format!("'{text}'")
}

pub async fn continue_operation(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<OperationKind, BackendError> {
    let path = path.as_ref();
    let Some(operation) = operation_state(path, cancel).await? else {
        return Err(BackendError::InvalidInput(
            "no merge, rebase, cherry-pick, or revert is in progress".to_owned(),
        ));
    };
    continue_or_skip(path, operation, "--continue", cancel).await?;
    Ok(operation)
}

pub async fn skip_operation(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<OperationKind, BackendError> {
    let path = path.as_ref();
    let Some(operation) = operation_state(path, cancel).await? else {
        return Err(BackendError::InvalidInput(
            "no merge, rebase, cherry-pick, or revert is in progress".to_owned(),
        ));
    };
    if operation == OperationKind::Merge {
        return Err(BackendError::InvalidInput(
            "a merge cannot be skipped; abort it instead".to_owned(),
        ));
    }
    continue_or_skip(path, operation, "--skip", cancel).await?;
    Ok(operation)
}

async fn continue_or_skip(
    path: &Path,
    operation: OperationKind,
    action: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    run_git_checked(
        path,
        &[
            "-c".to_owned(),
            "core.editor=true".to_owned(),
            operation_command(operation).to_owned(),
            action.to_owned(),
        ],
        cancel,
    )
    .await?;
    if operation == OperationKind::Rebase {
        // Re-open discovery to clear interactive-rebase message files once the
        // rebase has actually finished.
        let _ = discover(path, cancel).await;
    }
    Ok(())
}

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

async fn has_head(path: &Path, cancel: &CancellationToken) -> Result<bool, BackendError> {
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
    let result = match fs::read(path.join(file_path)) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.into()),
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
    run_git_checked(
        path,
        &[
            "ls-remote".to_owned(),
            "--exit-code".to_owned(),
            remote.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn submodules(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<Vec<SubmoduleInfo>, BackendError> {
    let output =
        run_git_checked(path, &["submodule".to_owned(), "status".to_owned()], cancel).await?;
    Ok(parse_submodules(&output.stdout))
}

pub async fn worktrees(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<Vec<WorktreeInfo>, BackendError> {
    let output = run_git_checked(
        path,
        &[
            "worktree".to_owned(),
            "list".to_owned(),
            "--porcelain".to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(parse_worktrees(&output.stdout))
}

pub async fn update_submodule(
    path: impl AsRef<Path>,
    submodule_path: Option<&str>,
    remote: bool,
    init: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let mut args = vec!["submodule".to_owned(), "update".to_owned()];
    if init {
        args.push("--init".to_owned());
    }
    if remote {
        args.push("--remote".to_owned());
    }
    if let Some(submodule_path) = submodule_path {
        validate_relative_path(submodule_path)?;
        args.push("--".to_owned());
        args.push(submodule_path.to_owned());
    }
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn sync_submodules(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    run_git_checked(
        path,
        &[
            "submodule".to_owned(),
            "sync".to_owned(),
            "--recursive".to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn add_submodule(
    path: impl AsRef<Path>,
    url: &str,
    submodule_path: Option<&str>,
    branch: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let url = url.trim();
    if url.is_empty() {
        return Err(BackendError::InvalidInput("missing URL".to_owned()));
    }
    let local_source = url.starts_with("file://")
        || Path::new(url).is_absolute()
        || url.starts_with("./")
        || url.starts_with("../");
    let mut args = vec!["submodule".to_owned(), "add".to_owned(), "-q".to_owned()];
    if local_source {
        args.insert(0, "protocol.file.allow=always".to_owned());
        args.insert(0, "-c".to_owned());
    }
    if let Some(branch) = branch.map(str::trim).filter(|value| !value.is_empty()) {
        validate_ref_name(branch)?;
        args.push("-b".to_owned());
        args.push(branch.to_owned());
    }
    args.push(url.to_owned());
    if let Some(submodule_path) = submodule_path
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        validate_relative_path(submodule_path)?;
        args.push(submodule_path.to_owned());
    }
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn deinit_submodule(
    path: impl AsRef<Path>,
    submodule_path: &str,
    force: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_relative_path(submodule_path)?;
    let mut args = vec!["submodule".to_owned(), "deinit".to_owned()];
    if force {
        args.push("-f".to_owned());
    }
    args.push("--".to_owned());
    args.push(submodule_path.to_owned());
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn submodule_log(
    path: impl AsRef<Path>,
    submodule_path: &str,
    limit: usize,
    cancel: &CancellationToken,
) -> Result<Vec<Commit>, BackendError> {
    validate_relative_path(submodule_path)?;
    let root = fs::canonicalize(path.as_ref())?;
    let submodule_root = fs::canonicalize(root.join(submodule_path))?;
    if !submodule_root.starts_with(&root) {
        return Err(BackendError::InvalidInput(format!(
            "{submodule_path} is outside the repository"
        )));
    }

    let inside = run_git(
        &submodule_root,
        &["rev-parse".to_owned(), "--is-inside-work-tree".to_owned()],
        cancel,
    )
    .await?;
    if !inside.status.success() || inside.stdout.trim() != "true" {
        return Err(BackendError::InvalidInput(format!(
            "{submodule_path} is not an initialized submodule"
        )));
    }

    log(&submodule_root, limit, cancel).await
}

pub async fn add_worktree(
    path: impl AsRef<Path>,
    worktree_path: &Path,
    branch: &str,
    create_branch: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(branch)?;
    let worktree_path = worktree_path.to_string_lossy().into_owned();
    if worktree_path.is_empty() {
        return Err(BackendError::InvalidInput(
            "worktree path cannot be empty".to_owned(),
        ));
    }

    let mut args = vec!["worktree".to_owned(), "add".to_owned()];
    if create_branch {
        args.push("-b".to_owned());
        args.push(branch.to_owned());
        args.push(worktree_path);
    } else {
        args.push(worktree_path);
        args.push(branch.to_owned());
    }
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn remove_worktree(
    path: impl AsRef<Path>,
    worktree_path: &Path,
    force: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let worktree_path = worktree_path.to_string_lossy().into_owned();
    if worktree_path.is_empty() {
        return Err(BackendError::InvalidInput(
            "worktree path cannot be empty".to_owned(),
        ));
    }

    let current = fs::canonicalize(path.as_ref())?;
    if let Ok(target) = fs::canonicalize(worktree_path.as_str())
        && target == current
    {
        return Err(BackendError::InvalidInput(
            "cannot remove the current worktree".to_owned(),
        ));
    }

    let mut args = vec!["worktree".to_owned(), "remove".to_owned()];
    if force {
        args.push("--force".to_owned());
    }
    args.push(worktree_path);
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn prune_worktrees(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    run_git_checked(path, &["worktree".to_owned(), "prune".to_owned()], cancel).await?;
    Ok(())
}

pub async fn lock_worktree(
    path: impl AsRef<Path>,
    worktree_path: &Path,
    reason: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let worktree_path = worktree_path.to_string_lossy().into_owned();
    if worktree_path.is_empty() {
        return Err(BackendError::InvalidInput(
            "worktree path cannot be empty".to_owned(),
        ));
    }
    let mut args = vec!["worktree".to_owned(), "lock".to_owned()];
    if let Some(reason) = reason.map(str::trim).filter(|value| !value.is_empty()) {
        args.push("--reason".to_owned());
        args.push(reason.to_owned());
    }
    args.push(worktree_path);
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn unlock_worktree(
    path: impl AsRef<Path>,
    worktree_path: &Path,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let worktree_path = worktree_path.to_string_lossy().into_owned();
    if worktree_path.is_empty() {
        return Err(BackendError::InvalidInput(
            "worktree path cannot be empty".to_owned(),
        ));
    }
    run_git_checked(
        path,
        &["worktree".to_owned(), "unlock".to_owned(), worktree_path],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn move_worktree(
    path: impl AsRef<Path>,
    worktree_path: &Path,
    to: &Path,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let worktree_path = worktree_path.to_string_lossy().into_owned();
    let to = to.to_string_lossy().into_owned();
    if worktree_path.is_empty() || to.is_empty() {
        return Err(BackendError::InvalidInput(
            "worktree paths cannot be empty".to_owned(),
        ));
    }
    run_git_checked(
        path,
        &["worktree".to_owned(), "move".to_owned(), worktree_path, to],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn commit(
    path: impl AsRef<Path>,
    message: &str,
    all: bool,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    if message.trim().is_empty() {
        return Err(BackendError::InvalidInput(
            "commit message cannot be empty".to_owned(),
        ));
    }

    let path = path.as_ref();
    if all {
        run_git_checked(path, &["add".to_owned(), "-A".to_owned()], cancel).await?;
    }
    run_git_checked(
        path,
        &[
            "-c".to_owned(),
            "commit.gpgSign=false".to_owned(),
            "commit".to_owned(),
            "-m".to_owned(),
            message.to_owned(),
        ],
        cancel,
    )
    .await?;
    let head = run_git_checked(path, &["rev-parse".to_owned(), "HEAD".to_owned()], cancel).await?;
    Ok(head.stdout.trim().to_owned())
}

pub async fn push(
    path: impl AsRef<Path>,
    remote: &str,
    branch: &str,
    set_upstream: bool,
    force_with_lease: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(remote)?;
    validate_ref_name(branch)?;
    let mut args = vec!["push".to_owned()];
    if set_upstream {
        args.push("--set-upstream".to_owned());
    }
    if force_with_lease {
        args.push("--force-with-lease".to_owned());
    }
    args.push(remote.to_owned());
    args.push(branch.to_owned());
    match run_git_checked(path, &args, cancel).await {
        Ok(_) => Ok(()),
        Err(BackendError::Git(git)) if push_rejected(&git.stderr) => {
            Err(BackendError::PushRejected(git))
        }
        Err(error) => Err(error),
    }
}

fn push_rejected(stderr: &str) -> bool {
    const MARKERS: [&str; 4] = [
        "non-fast-forward",
        "fetch first",
        "stale info",
        "Updates were rejected because",
    ];
    MARKERS.iter().any(|marker| stderr.contains(marker))
}

pub async fn fetch_all(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    run_git_checked(
        path,
        &["fetch".to_owned(), "--all".to_owned(), "--prune".to_owned()],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn pull(
    path: impl AsRef<Path>,
    remote: &str,
    branch: &str,
    cancel: &CancellationToken,
) -> Result<CheckoutOutcome, BackendError> {
    validate_ref_name(remote)?;
    validate_ref_name(branch)?;
    let path = path.as_ref();
    let mut outcome = CheckoutOutcome::default();

    if !status(path, cancel).await?.clean {
        run_git_checked(
            path,
            &[
                "stash".to_owned(),
                "push".to_owned(),
                "--include-untracked".to_owned(),
                "-m".to_owned(),
                "centola: auto-stash before pull".to_owned(),
            ],
            cancel,
        )
        .await?;
        outcome.auto_stashed = true;
    }

    if let Err(error) = run_git_checked(
        path,
        &["pull".to_owned(), remote.to_owned(), branch.to_owned()],
        cancel,
    )
    .await
    {
        if outcome.auto_stashed {
            let _ = run_git_checked(path, &["stash".to_owned(), "pop".to_owned()], cancel).await;
        }
        return Err(error);
    }

    if outcome.auto_stashed
        && let Err(error) =
            run_git_checked(path, &["stash".to_owned(), "pop".to_owned()], cancel).await
    {
        outcome.reapply_warning = Some(format!(
            "changes were auto-stashed but could not be reapplied: {error}"
        ));
    }

    Ok(outcome)
}

pub async fn create_branch(
    path: impl AsRef<Path>,
    name: &str,
    start_point: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(name)?;
    let mut args = vec!["branch".to_owned(), name.to_owned()];
    if let Some(start_point) = start_point {
        validate_revision(start_point)?;
        args.push(start_point.to_owned());
    }
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn checkout_branch(
    path: impl AsRef<Path>,
    name: &str,
    remote: bool,
    update: bool,
    cancel: &CancellationToken,
) -> Result<CheckoutOutcome, BackendError> {
    if remote {
        remote_branch_local_name(name)?;
    } else {
        validate_ref_name(name)?;
    }
    if update && !remote {
        return Err(BackendError::InvalidInput(
            "only remote branches can be updated on checkout".to_owned(),
        ));
    }
    let path = path.as_ref();
    let dirty = !status(path, cancel).await?.clean;
    let mut outcome = CheckoutOutcome::default();

    if dirty {
        run_git_checked(
            path,
            &[
                "stash".to_owned(),
                "push".to_owned(),
                "--include-untracked".to_owned(),
                "-m".to_owned(),
                "centola: auto-stash before checkout".to_owned(),
            ],
            cancel,
        )
        .await?;
        outcome.auto_stashed = true;
    }

    if update {
        let local = remote_branch_local_name(name)?;
        if let Err(error) = fast_forward_branch(path, local, name, cancel).await {
            if outcome.auto_stashed {
                let _ =
                    run_git_checked(path, &["stash".to_owned(), "pop".to_owned()], cancel).await;
            }
            return Err(error);
        }
    }

    if let Err(error) = switch_branch(path, name, remote, cancel).await {
        if outcome.auto_stashed {
            let _ = run_git_checked(path, &["stash".to_owned(), "pop".to_owned()], cancel).await;
        }
        return Err(error);
    }

    if outcome.auto_stashed
        && let Err(error) =
            run_git_checked(path, &["stash".to_owned(), "pop".to_owned()], cancel).await
    {
        outcome.reapply_warning = Some(format!(
            "changes were auto-stashed but could not be reapplied: {error}"
        ));
    }

    Ok(outcome)
}

pub async fn fast_forward_branch(
    path: impl AsRef<Path>,
    name: &str,
    target: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    validate_ref_name(name)?;
    validate_revision(target)?;
    let path = path.as_ref();

    if !branch_exists(path, name, cancel).await? {
        run_git_checked(
            path,
            &[
                "branch".to_owned(),
                "--track".to_owned(),
                name.to_owned(),
                target.to_owned(),
            ],
            cancel,
        )
        .await?;
        return Ok(true);
    }

    if is_ancestor(path, target, name, cancel).await? {
        return Ok(false);
    }
    if !is_ancestor(path, name, target, cancel).await? {
        return Err(BackendError::InvalidInput(format!(
            "{name} has diverged from {target}"
        )));
    }

    if current_branch(path, cancel).await?.as_deref() == Some(name) {
        run_git_checked(
            path,
            &[
                "merge".to_owned(),
                "--ff-only".to_owned(),
                target.to_owned(),
            ],
            cancel,
        )
        .await?;
    } else {
        run_git_checked(
            path,
            &[
                "branch".to_owned(),
                "-f".to_owned(),
                name.to_owned(),
                target.to_owned(),
            ],
            cancel,
        )
        .await?;
    }
    Ok(true)
}

async fn is_ancestor(
    path: &Path,
    ancestor: &str,
    descendant: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let output = run_git(
        path,
        &[
            "merge-base".to_owned(),
            "--is-ancestor".to_owned(),
            ancestor.to_owned(),
            descendant.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(output.status.success())
}

fn remote_branch_local_name(name: &str) -> Result<&str, BackendError> {
    let (remote, branch) = name
        .split_once('/')
        .ok_or_else(|| BackendError::InvalidInput(format!("not a remote branch: {name}")))?;
    if remote.is_empty() || branch.is_empty() || branch == "HEAD" {
        return Err(BackendError::InvalidInput(format!(
            "not a remote branch: {name}"
        )));
    }
    validate_ref_name(branch)?;
    Ok(branch)
}

async fn switch_branch(
    path: &Path,
    name: &str,
    remote: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    if !remote {
        run_git_checked(path, &["switch".to_owned(), name.to_owned()], cancel).await?;
        return Ok(());
    }
    let local = remote_branch_local_name(name)?;
    if branch_exists(path, local, cancel).await? {
        run_git_checked(path, &["switch".to_owned(), local.to_owned()], cancel).await?;
    } else {
        run_git_checked(
            path,
            &[
                "switch".to_owned(),
                "-c".to_owned(),
                local.to_owned(),
                "--track".to_owned(),
                name.to_owned(),
            ],
            cancel,
        )
        .await?;
    }
    Ok(())
}

pub async fn rename_branch(
    path: impl AsRef<Path>,
    name: &str,
    new_name: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(name)?;
    validate_ref_name(new_name)?;
    run_git_checked(
        path,
        &[
            "branch".to_owned(),
            "-m".to_owned(),
            name.to_owned(),
            new_name.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn rename_remote_branch(
    path: impl AsRef<Path>,
    remote: &str,
    name: &str,
    new_name: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(remote)?;
    validate_ref_name(name)?;
    validate_ref_name(new_name)?;
    let path = path.as_ref();

    run_git_checked(
        path,
        &[
            "push".to_owned(),
            remote.to_owned(),
            format!("{name}:{new_name}"),
        ],
        cancel,
    )
    .await?;
    run_git_checked(
        path,
        &[
            "push".to_owned(),
            remote.to_owned(),
            "--delete".to_owned(),
            name.to_owned(),
        ],
        cancel,
    )
    .await?;
    run_git_checked(
        path,
        &["fetch".to_owned(), "--prune".to_owned(), remote.to_owned()],
        cancel,
    )
    .await?;

    if branch_exists(path, name, cancel).await? && !branch_exists(path, new_name, cancel).await? {
        run_git_checked(
            path,
            &[
                "branch".to_owned(),
                "-m".to_owned(),
                name.to_owned(),
                new_name.to_owned(),
            ],
            cancel,
        )
        .await?;
    }

    if branch_exists(path, new_name, cancel).await? {
        let upstream = format!("{remote}/{new_name}");
        let tracking = run_git(
            path,
            &[
                "rev-parse".to_owned(),
                "--verify".to_owned(),
                "--quiet".to_owned(),
                format!("refs/remotes/{upstream}"),
            ],
            cancel,
        )
        .await?;
        if tracking.status.success() {
            run_git_checked(
                path,
                &[
                    "branch".to_owned(),
                    "--set-upstream-to".to_owned(),
                    upstream,
                    new_name.to_owned(),
                ],
                cancel,
            )
            .await?;
        }
    }

    Ok(())
}

async fn branch_exists(
    path: &Path,
    name: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let output = run_git(
        path,
        &[
            "show-ref".to_owned(),
            "--verify".to_owned(),
            "--quiet".to_owned(),
            format!("refs/heads/{name}"),
        ],
        cancel,
    )
    .await?;
    Ok(output.status.success())
}

pub async fn create_tag(
    path: impl AsRef<Path>,
    name: &str,
    target: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(name)?;
    let mut args = vec!["tag".to_owned(), name.to_owned()];
    if let Some(target) = target {
        validate_revision(target)?;
        args.push(target.to_owned());
    }
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn delete_tag(
    path: impl AsRef<Path>,
    name: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(name)?;
    run_git_checked(
        path,
        &["tag".to_owned(), "-d".to_owned(), name.to_owned()],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn stash_push(
    path: impl AsRef<Path>,
    message: &str,
    include_untracked: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let mut args = vec!["stash".to_owned(), "push".to_owned()];
    if !message.trim().is_empty() {
        args.push("-m".to_owned());
        args.push(message.to_owned());
    }
    if include_untracked {
        args.push("--include-untracked".to_owned());
    }
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn stash_apply(
    path: impl AsRef<Path>,
    selector: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_stash_selector(selector)?;
    run_git_checked(
        path,
        &["stash".to_owned(), "apply".to_owned(), selector.to_owned()],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn stash_pop(
    path: impl AsRef<Path>,
    selector: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_stash_selector(selector)?;
    run_git_checked(
        path,
        &["stash".to_owned(), "pop".to_owned(), selector.to_owned()],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn stash_drop(
    path: impl AsRef<Path>,
    selector: &str,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_stash_selector(selector)?;
    run_git_checked(
        path,
        &["stash".to_owned(), "drop".to_owned(), selector.to_owned()],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn merge_branch(
    path: impl AsRef<Path>,
    branch: &str,
    no_ff: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_ref_name(branch)?;
    dirty_guard(path.as_ref(), "merging", cancel).await?;
    let mut args = vec!["merge".to_owned(), "--no-edit".to_owned()];
    if no_ff {
        args.push("--no-ff".to_owned());
    }
    args.push(branch.to_owned());
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn delete_branch(
    path: impl AsRef<Path>,
    name: &str,
    force: bool,
    remote: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let path = path.as_ref();
    if remote {
        let (remote_name, branch) = name
            .split_once('/')
            .ok_or_else(|| BackendError::InvalidInput(format!("not a remote branch: {name}")))?;
        if remote_name.is_empty() || branch.is_empty() {
            return Err(BackendError::InvalidInput(format!(
                "not a remote branch: {name}"
            )));
        }
        run_git_checked(
            path,
            &[
                "push".to_owned(),
                remote_name.to_owned(),
                "--delete".to_owned(),
                branch.to_owned(),
            ],
            cancel,
        )
        .await?;
        return Ok(());
    }
    validate_ref_name(name)?;
    run_git_checked(
        path,
        &[
            "branch".to_owned(),
            if force { "-D" } else { "-d" }.to_owned(),
            name.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn reset(
    path: impl AsRef<Path>,
    target: &str,
    mode: ResetMode,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_revision(target)?;
    let mode = match mode {
        ResetMode::Soft => "--soft",
        ResetMode::Mixed => "--mixed",
        ResetMode::Hard => "--hard",
    };
    run_git_checked(
        path,
        &["reset".to_owned(), mode.to_owned(), target.to_owned()],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn cherry_pick(
    path: impl AsRef<Path>,
    id: &str,
    mainline: Option<u32>,
    record: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_commit_id(id)?;
    let path = path.as_ref();
    dirty_guard(path, "cherry-picking", cancel).await?;
    let mut args = vec!["cherry-pick".to_owned()];
    if record {
        args.push("-x".to_owned());
    }
    if let Some(mainline) = mainline {
        if mainline == 0 {
            return Err(BackendError::InvalidInput(
                "mainline must be a positive integer".to_owned(),
            ));
        }
        args.push("-m".to_owned());
        args.push(mainline.to_string());
    }
    args.push(id.to_owned());
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn revert(
    path: impl AsRef<Path>,
    id: &str,
    mainline: Option<u32>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_commit_id(id)?;
    let path = path.as_ref();
    dirty_guard(path, "reverting", cancel).await?;
    let mut args = vec!["revert".to_owned(), "--no-edit".to_owned()];
    if let Some(mainline) = mainline {
        if mainline == 0 {
            return Err(BackendError::InvalidInput(
                "mainline must be a positive integer".to_owned(),
            ));
        }
        args.push("-m".to_owned());
        args.push(mainline.to_string());
    }
    args.push(id.to_owned());
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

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

pub fn parse_log(output: &str) -> Vec<Commit> {
    output
        .split('\x1e')
        .filter_map(|record| {
            let record = record.trim_matches(['\n', '\r']);
            if record.is_empty() {
                return None;
            }
            let fields: Vec<&str> = record.split('\x1f').collect();
            if fields.len() < 8 {
                return None;
            }
            let parents = fields[5]
                .split_whitespace()
                .map(ToOwned::to_owned)
                .collect();
            let refs = fields[6]
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(ToOwned::to_owned)
                .collect();
            Some(Commit {
                id: fields[0].to_owned(),
                short_id: fields[1].to_owned(),
                author_name: fields[2].to_owned(),
                author_email: fields[3].to_owned(),
                authored_at: fields[4].to_owned(),
                parents,
                refs,
                summary: fields[7].to_owned(),
            })
        })
        .collect()
}

fn validate_relative_path(file_path: &str) -> Result<(), BackendError> {
    let relative = Path::new(file_path);
    if file_path.is_empty()
        || relative.is_absolute()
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
    Ok(())
}

fn validate_relative_paths(paths: &[String]) -> Result<(), BackendError> {
    for path in paths {
        validate_relative_path(path)?;
    }
    Ok(())
}

pub(crate) fn validate_ref_name(name: &str) -> Result<(), BackendError> {
    let invalid = name.is_empty()
        || name.starts_with('-')
        || name.starts_with('/')
        || name.ends_with('/')
        || name.ends_with('.')
        || name.contains("..")
        || name.contains("//")
        || name
            .chars()
            .any(|ch| ch.is_whitespace() || matches!(ch, '~' | '^' | ':' | '?' | '*' | '[' | '\\'));
    if invalid {
        Err(BackendError::InvalidInput(format!(
            "{name} is not a valid branch or tag name"
        )))
    } else {
        Ok(())
    }
}

fn validate_revision(revision: &str) -> Result<(), BackendError> {
    if revision.is_empty() || revision.starts_with('-') || revision.contains('\0') {
        Err(BackendError::InvalidInput(format!(
            "{revision} is not a valid revision"
        )))
    } else {
        Ok(())
    }
}

fn validate_stash_selector(selector: &str) -> Result<(), BackendError> {
    let Some(index) = selector
        .strip_prefix("stash@{")
        .and_then(|rest| rest.strip_suffix('}'))
    else {
        return Err(BackendError::InvalidInput(format!(
            "{selector} is not a valid stash selector"
        )));
    };
    if index.is_empty() || !index.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(BackendError::InvalidInput(format!(
            "{selector} is not a valid stash selector"
        )));
    }
    Ok(())
}

fn validate_commit_id(id: &str) -> Result<(), BackendError> {
    if (4..=64).contains(&id.len()) && id.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(BackendError::InvalidInput(format!(
            "{id} is not a valid commit id"
        )))
    }
}

pub fn parse_numstat(output: &str) -> Vec<ChangedFile> {
    let mut files = Vec::new();
    let mut tokens = output.split('\0').filter(|token| !token.is_empty());
    while let Some(token) = tokens.next() {
        let mut fields = token.splitn(3, '\t');
        let Some(additions) = fields.next() else {
            continue;
        };
        let Some(deletions) = fields.next() else {
            continue;
        };
        let mut path = fields.next().unwrap_or_default();
        if path.is_empty() {
            // `-z` renames are `add\tdel\t\0old\0new\0`; show the new path.
            let _old_path = tokens.next();
            path = tokens.next().unwrap_or_default();
        }
        if path.is_empty() {
            continue;
        }
        files.push(ChangedFile {
            path: path.to_owned(),
            additions: additions.parse().unwrap_or(0),
            deletions: deletions.parse().unwrap_or(0),
            binary: additions == "-" || deletions == "-",
        });
    }
    files
}

pub fn parse_status(output: &str) -> RepoStatus {
    let mut status = RepoStatus {
        clean: true,
        ..RepoStatus::default()
    };

    let mut fields = output.split('\0').filter(|field| !field.is_empty());
    while let Some(field) = fields.next() {
        if let Some(header) = field.strip_prefix("## ") {
            parse_branch_header(header, &mut status);
            continue;
        }
        if field.len() < 3 {
            continue;
        }

        let mut chars = field.chars();
        let index = chars.next().unwrap_or(' ');
        let worktree = chars.next().unwrap_or(' ');
        let path: String = chars.skip(1).collect();
        let old_path = if matches!(index, 'R' | 'C') || matches!(worktree, 'R' | 'C') {
            fields.next().map(str::to_owned)
        } else {
            None
        };
        status.files.push(StatusFile {
            path,
            old_path,
            status: StatusEntry { index, worktree },
            additions: 0,
            deletions: 0,
            binary: false,
        });
    }

    status.clean = status.files.is_empty();
    status
}

fn parse_branch_header(header: &str, status: &mut RepoStatus) {
    let head = header.split(" [").next().unwrap_or(header);

    if head == "HEAD (no branch)" {
        status.detached = true;
    } else if let Some(branch) = head.strip_prefix("No commits yet on ") {
        status.branch = Some(branch.to_owned());
    } else if let Some((local, upstream)) = head.split_once("...") {
        status.branch = Some(local.to_owned());
        if upstream != "gone" && !upstream.is_empty() {
            status.upstream = Some(upstream.to_owned());
        }
    } else if !head.is_empty() {
        status.branch = Some(head.to_owned());
    }

    if let Some(start) = header.find('[')
        && let Some(end) = header[start..].find(']')
    {
        let counters = &header[start + 1..start + end];
        for counter in counters.split(',') {
            let counter = counter.trim();
            if let Some(value) = counter.strip_prefix("ahead ") {
                status.ahead = value.parse().unwrap_or(0);
            } else if let Some(value) = counter.strip_prefix("behind ") {
                status.behind = value.parse().unwrap_or(0);
            }
        }
    }
}

pub fn parse_refs(output: &str) -> Vec<RefInfo> {
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() < 3 {
                return None;
            }
            let full_name = fields[0];
            let kind = if full_name.starts_with("refs/heads/") {
                RefKind::Branch
            } else if full_name.starts_with("refs/remotes/") {
                RefKind::RemoteBranch
            } else if full_name.starts_with("refs/tags/") {
                RefKind::Tag
            } else if full_name == "HEAD" {
                RefKind::Head
            } else {
                RefKind::Other
            };
            Some(RefInfo {
                full_name: full_name.to_owned(),
                name: fields[2].to_owned(),
                target: fields[1].to_owned(),
                kind,
            })
        })
        .collect()
}

pub fn parse_stashes(output: &str) -> Vec<StashEntry> {
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() < 3 {
                return None;
            }
            let (parents, message) = match fields.get(3) {
                Some(message) => (fields[2], *message),
                None => ("", fields[2]),
            };
            Some(StashEntry {
                selector: fields[0].to_owned(),
                id: fields[1].to_owned(),
                base: parents
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                message: message.to_owned(),
            })
        })
        .collect()
}

pub fn parse_remotes(output: &str) -> Vec<RemoteInfo> {
    let mut remotes: Vec<RemoteInfo> = Vec::new();
    for line in output.lines() {
        let mut fields = line.split_whitespace();
        let Some(name) = fields.next() else {
            continue;
        };
        let Some(url) = fields.next() else {
            continue;
        };
        let direction = fields.next().unwrap_or_default();
        let remote = if let Some(remote) = remotes.iter_mut().find(|remote| remote.name == name) {
            remote
        } else {
            remotes.push(RemoteInfo {
                name: name.to_owned(),
                fetch_url: String::new(),
                push_url: String::new(),
            });
            remotes.last_mut().expect("just pushed")
        };
        match direction {
            "(fetch)" if remote.fetch_url.is_empty() => remote.fetch_url = url.to_owned(),
            "(push)" if remote.push_url.is_empty() => remote.push_url = url.to_owned(),
            _ => {}
        }
    }
    for remote in &mut remotes {
        if remote.push_url.is_empty() {
            remote.push_url = remote.fetch_url.clone();
        }
    }
    remotes
}

pub fn parse_submodules(output: &str) -> Vec<SubmoduleInfo> {
    output
        .lines()
        .filter_map(|line| {
            if line.trim().is_empty() {
                return None;
            }
            let (marker, rest) = line.split_at(1);
            let rest = rest.trim_start();
            let (id, remainder) = rest.split_once(' ').unwrap_or((rest, ""));
            let (path, describe) = match remainder.rfind(" (") {
                Some(index) => (
                    &remainder[..index],
                    Some(remainder[index + 2..].trim_end_matches(')').to_owned()),
                ),
                None => (remainder, None),
            };
            let state = match marker {
                " " => SubmoduleState::Current,
                "+" => SubmoduleState::Modified,
                "-" => SubmoduleState::Uninitialized,
                "U" => SubmoduleState::Conflict,
                _ => SubmoduleState::Unknown,
            };
            Some(SubmoduleInfo {
                path: path.to_owned(),
                id: id.to_owned(),
                state,
                describe,
            })
        })
        .collect()
}

pub fn parse_worktrees(output: &str) -> Vec<WorktreeInfo> {
    let mut worktrees = Vec::new();
    let mut current: Option<WorktreeInfo> = None;

    for line in output.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if let Some(worktree) = current.take() {
                worktrees.push(worktree);
            }
            continue;
        }

        let Some((key, value)) = line.split_once(' ') else {
            if let Some(worktree) = current.as_mut() {
                match line {
                    "bare" => worktree.bare = true,
                    "detached" => worktree.detached = true,
                    "locked" => worktree.locked = Some(String::new()),
                    "prunable" => worktree.prunable = Some(String::new()),
                    _ => {}
                }
            }
            continue;
        };

        match key {
            "worktree" => {
                current = Some(WorktreeInfo {
                    path: PathBuf::from(value),
                    ..WorktreeInfo::default()
                });
            }
            "HEAD" => {
                if let Some(worktree) = current.as_mut() {
                    worktree.head = Some(value.to_owned());
                }
            }
            "branch" => {
                if let Some(worktree) = current.as_mut() {
                    worktree.branch = Some(
                        value
                            .strip_prefix("refs/heads/")
                            .unwrap_or(value)
                            .to_owned(),
                    );
                }
            }
            "locked" => {
                if let Some(worktree) = current.as_mut() {
                    worktree.locked = Some(value.to_owned());
                }
            }
            "prunable" => {
                if let Some(worktree) = current.as_mut() {
                    worktree.prunable = Some(value.to_owned());
                }
            }
            _ => {}
        }
    }

    worktrees
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_log_records() {
        let commits = parse_log(
            "abc\x1fabc\x1fAda\x1fada@example.com\x1f2026-01-01T00:00:00+00:00\x1fparent\x1fHEAD -> main, tag: v1\x1fFirst\x1e\
             def\x1fdef\x1fBen\x1fben@example.com\x1f2026-01-02T00:00:00+00:00\x1f\x1f\x1fSecond\n",
        );

        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].short_id, "abc");
        assert_eq!(commits[0].parents, vec!["parent"]);
        assert_eq!(commits[0].refs, vec!["HEAD -> main", "tag: v1"]);
        assert_eq!(commits[1].summary, "Second");
    }

    #[test]
    fn parses_status_and_branch_counters() {
        let status = parse_status(
            "## main...origin/main [ahead 2, behind 1]\0 M src/main.rs\0?? notes.txt\0",
        );

        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
        assert_eq!(status.ahead, 2);
        assert_eq!(status.behind, 1);
        assert!(!status.clean);
        assert_eq!(status.files.len(), 2);
        assert_eq!(status.files[0].path, "src/main.rs");
        assert_eq!(status.files[1].status.index, '?');
    }

    #[test]
    fn parses_renames_without_phantom_entries() {
        let status = parse_status("## main\0R  RENAMED.md\0README.md\0A  weird\nname.txt\0");

        assert_eq!(status.files.len(), 2);
        assert_eq!(status.files[0].path, "RENAMED.md");
        assert_eq!(status.files[0].old_path.as_deref(), Some("README.md"));
        assert_eq!(status.files[1].path, "weird\nname.txt");
        assert_eq!(status.files[1].old_path, None);
    }

    #[tokio::test]
    async fn rejects_option_like_push_and_pull_arguments() {
        let directory = tempfile::tempdir().expect("tempdir");
        let cancel = CancellationToken::new();
        let push_error = push(
            directory.path(),
            "--upload-pack=evil",
            "main",
            false,
            false,
            &cancel,
        )
        .await
        .expect_err("push must reject option-like remote");
        assert!(matches!(push_error, BackendError::InvalidInput(_)));
        let pull_error = pull(directory.path(), "origin", "--upload-pack=evil", &cancel)
            .await
            .expect_err("pull must reject option-like branch");
        assert!(matches!(pull_error, BackendError::InvalidInput(_)));
    }

    #[test]
    fn classifies_non_fast_forward_push_rejections() {
        assert!(push_rejected(
            " ! [rejected]        main -> main (non-fast-forward)"
        ));
        assert!(push_rejected(
            " ! [rejected]        main -> main (fetch first)"
        ));
        assert!(push_rejected(
            " ! [rejected]        main -> main (stale info)"
        ));
        assert!(push_rejected(
            "error: failed to push some refs\nhint: Updates were rejected because the remote contains work"
        ));
        assert!(!push_rejected(
            " ! [remote rejected] main -> main (pre-receive hook declined)"
        ));
        assert!(!push_rejected("remote: Permission to repo denied"));
    }

    #[cfg(unix)]
    #[test]
    fn resolve_repo_path_rejects_symlinked_parent() {
        let root = tempfile::tempdir().expect("root");
        let outside = tempfile::tempdir().expect("outside");
        std::os::unix::fs::symlink(outside.path(), root.path().join("link")).expect("symlink");
        let error = resolve_repo_path(root.path(), "link/evil.txt", false)
            .expect_err("symlinked parent must be rejected");
        assert!(error.to_string().contains("outside"), "{error}");
    }

    #[test]
    fn truncates_patches_on_char_boundaries() {
        let patch = "あ".repeat(10);
        let truncated = truncate_patch(&patch, 4);
        assert!(truncated.ends_with("… [truncated]"));
        assert!(truncated.starts_with('あ'));
        assert!(!truncated.contains('\u{fffd}'));
    }

    #[test]
    fn parses_unborn_and_detached_branches() {
        let unborn = parse_status("## No commits yet on main\0");
        assert_eq!(unborn.branch.as_deref(), Some("main"));

        let detached = parse_status("## HEAD (no branch)\0");
        assert!(detached.detached);
        assert!(detached.branch.is_none());
    }

    #[test]
    fn parses_numstat_entries() {
        let files = parse_numstat("3\t1\tsrc/main.rs\0-\t-\timage.png\0");
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "src/main.rs");
        assert_eq!(files[0].additions, 3);
        assert_eq!(files[0].deletions, 1);
        assert!(files[1].binary);

        let renamed =
            parse_numstat("0\t0\t\0old/src/日本.rs\0new/src/日本.rs\x001\t2\tnew/src/日本.rs\0");
        assert_eq!(renamed.len(), 2);
        assert_eq!(renamed[0].path, "new/src/日本.rs");
        assert_eq!(renamed[1].path, "new/src/日本.rs");
    }

    #[test]
    fn parses_refs_and_stashes() {
        let refs = parse_refs(
            "refs/heads/main\tabc\tmain\t*\nrefs/remotes/origin/main\tabc\torigin/main\t\nrefs/tags/v1\tdef\tv1\t\n",
        );
        assert_eq!(refs.len(), 3);
        assert_eq!(refs[0].kind, RefKind::Branch);
        assert_eq!(refs[1].kind, RefKind::RemoteBranch);
        assert_eq!(refs[2].kind, RefKind::Tag);

        let stashes = parse_stashes("stash@{0}\tabc\tbase\tWIP on main\n");
        assert_eq!(stashes.len(), 1);
        assert_eq!(stashes[0].selector, "stash@{0}");
        assert_eq!(stashes[0].base, "base");
        assert_eq!(stashes[0].message, "WIP on main");
    }

    #[test]
    fn parses_remotes_with_fetch_and_push_urls() {
        let remotes = parse_remotes(
            "origin\thttps://example.com/repo.git (fetch)\n\
             origin\thttps://example.com/repo.git (push)\n\
             upstream\thttps://example.com/upstream.git (fetch)\n",
        );
        assert_eq!(remotes.len(), 2);
        assert_eq!(remotes[0].name, "origin");
        assert_eq!(remotes[0].fetch_url, "https://example.com/repo.git");
        assert_eq!(remotes[0].push_url, "https://example.com/repo.git");
        assert_eq!(remotes[1].push_url, "https://example.com/upstream.git");
    }

    #[test]
    fn parses_submodule_status_markers() {
        let submodules = parse_submodules(
            " abc123 vendor/lib (v1.0.0)\n\
             +def456 vendor/modified\n\
             -789abc vendor/missing\n\
             U012def vendor/conflict (heads/main)\n",
        );
        assert_eq!(submodules.len(), 4);
        assert_eq!(submodules[0].path, "vendor/lib");
        assert_eq!(submodules[0].state, SubmoduleState::Current);
        assert_eq!(submodules[0].describe.as_deref(), Some("v1.0.0"));
        assert_eq!(submodules[1].state, SubmoduleState::Modified);
        assert_eq!(submodules[2].state, SubmoduleState::Uninitialized);
        assert_eq!(submodules[3].state, SubmoduleState::Conflict);
    }

    #[test]
    fn parses_worktree_porcelain() {
        let worktrees = parse_worktrees(
            "worktree /repo\n\
             HEAD abc123\n\
             branch refs/heads/main\n\
             \n\
             worktree /repo-feature\n\
             HEAD def456\n\
             detached\n\
             locked in use\n",
        );
        assert_eq!(worktrees.len(), 2);
        assert_eq!(worktrees[0].path, PathBuf::from("/repo"));
        assert_eq!(worktrees[0].branch.as_deref(), Some("main"));
        assert_eq!(worktrees[0].head.as_deref(), Some("abc123"));
        assert!(worktrees[1].detached);
        assert_eq!(worktrees[1].locked.as_deref(), Some("in use"));
    }

    #[test]
    fn detects_unmerged_status_pairs() {
        for pair in [('U', 'U'), ('A', 'A'), ('D', 'D'), ('A', 'U'), ('U', 'D')] {
            assert!(
                StatusEntry {
                    index: pair.0,
                    worktree: pair.1,
                }
                .is_unmerged()
            );
        }
        assert!(
            !StatusEntry {
                index: ' ',
                worktree: 'M',
            }
            .is_unmerged()
        );
    }
}

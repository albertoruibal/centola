use std::borrow::Cow;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use git_centola_types::OperationKind;

use crate::error::BackendError;
use crate::exec::{run_git, run_git_checked, run_git_with_env};
use crate::paths::AppPaths;
use crate::repo::FULL_DIFF_CONTEXT;

const CODER_BRANCH_PREFIX: &str = "centola/coder-";
const CODER_WORKTREE_PREFIX: &str = "centola-coder-";
const REVIEW_BRANCH_PREFIX: &str = "centola/review-";
const REVIEW_WORKTREE_PREFIX: &str = "centola-review-";
const AUDIT_BRANCH_PREFIX: &str = "centola/audit-";
const AUDIT_WORKTREE_PREFIX: &str = "centola-audit-";
const REPO_WORKTREE_PREFIX: &str = "centola-repo-";
const DEFAULT_COMMIT_MESSAGE: &str = "centola agent: snapshot";
const FALLBACK_AUTHOR_NAME: &str = "Centola Agent";
const FALLBACK_AUTHOR_EMAIL: &str = "agent@local";

/// Number of SHA-256 bytes kept in branch, worktree, and sandbox names.
pub(crate) const NAME_HASH_BYTES: usize = 4;
/// Hex length of a [`NAME_HASH_BYTES`] digest.
pub(crate) const NAME_HASH_LEN: usize = NAME_HASH_BYTES * 2;

/// Short hex digest used to keep agent-facing names compact.
pub(crate) fn short_hash(value: &[u8]) -> String {
    let digest = Sha256::digest(value);
    digest
        .iter()
        .take(NAME_HASH_BYTES)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebaseOutcome {
    Completed,
    Conflict { paths: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContinueRebaseOutcome {
    Completed { target: String },
    Conflict { paths: Vec<String> },
}

/// Result of continuing an interrupted merge, rebase, cherry-pick or revert.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContinueOperationOutcome {
    Completed {
        operation: OperationKind,
        base: String,
    },
    Conflict {
        paths: Vec<String>,
    },
    StillInProgress {
        operation: OperationKind,
    },
    NothingInProgress,
}

/// Which harness owns a scratch worktree; controls branch and directory names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceKind {
    Coder,
    Reviewer,
    Auditor,
}

impl WorkspaceKind {
    fn branch_prefix(self) -> &'static str {
        match self {
            WorkspaceKind::Coder => CODER_BRANCH_PREFIX,
            WorkspaceKind::Reviewer => REVIEW_BRANCH_PREFIX,
            WorkspaceKind::Auditor => AUDIT_BRANCH_PREFIX,
        }
    }

    fn worktree_prefix(self) -> &'static str {
        match self {
            WorkspaceKind::Coder => CODER_WORKTREE_PREFIX,
            WorkspaceKind::Reviewer => REVIEW_WORKTREE_PREFIX,
            WorkspaceKind::Auditor => AUDIT_WORKTREE_PREFIX,
        }
    }
}

/// A git worktree an agent harness edits. For a coder run this is a scratch
/// worktree on its own branch, so nothing touches the user's index or working
/// tree until the human merges or discards the result. A *live* workspace
/// (`branch` empty) is the repository's own checkout: conflict-fix runs work
/// there because the in-progress operation only exists in that checkout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentWorkspace {
    pub root: PathBuf,
    pub repo: PathBuf,
    pub base_ref: String,
    pub branch: String,
    pub run_id: String,
}

impl AgentWorkspace {
    /// A workspace rooted at the repository's own checkout. Nothing is
    /// provisioned, rebased or discarded for it; it exists so a session can
    /// resolve an in-progress operation (cherry-pick, merge, rebase, revert)
    /// where git put the conflicts.
    pub fn live(repo: &Path, base_ref: &str, run_id: &str) -> Self {
        Self {
            root: repo.to_path_buf(),
            repo: repo.to_path_buf(),
            base_ref: base_ref.to_owned(),
            branch: String::new(),
            run_id: run_id.to_owned(),
        }
    }

    /// Whether this workspace is the repository's own checkout rather than a
    /// scratch worktree. Such a workspace must never be discarded or rebased.
    pub fn is_live(&self) -> bool {
        self.branch.is_empty()
    }

    /// Create the scratch worktree. `configured_root` is the parent directory
    /// from settings (defaults to `$XDG_STATE_HOME/centola/worktrees`, or
    /// `~/.local/state/centola/worktrees`).
    ///
    /// Recovers from a crashed previous run by pruning stale worktree
    /// metadata, removing a leftover directory, and deleting an existing
    /// `centola/coder-<run>` branch before adding it again.
    pub async fn provision(
        repo: &Path,
        base_ref: &str,
        run_id: &str,
        configured_root: Option<&Path>,
    ) -> Result<Self, BackendError> {
        Self::provision_kind(
            repo,
            base_ref,
            run_id,
            configured_root,
            WorkspaceKind::Coder,
        )
        .await
    }

    /// Create the scratch worktree with the branch and directory prefix for
    /// `kind`.
    pub async fn provision_kind(
        repo: &Path,
        base_ref: &str,
        run_id: &str,
        configured_root: Option<&Path>,
        kind: WorkspaceKind,
    ) -> Result<Self, BackendError> {
        validate_run_id(run_id)?;
        validate_base_ref(base_ref)?;

        let cancel = CancellationToken::new();
        let root = worktree_root_for_kind(repo, run_id, configured_root, kind);
        let branch = branch_name_for(kind, run_id);
        let root_arg = path_arg(&root)?;

        // Resolve the base ref to a commit now and store the SHA: `HEAD`
        // (or a branch) would otherwise move with the scratch commits and
        // make `base..HEAD` empty.
        let base_commit = run_git_checked(
            repo,
            &[
                "rev-parse".to_owned(),
                "--verify".to_owned(),
                format!("{base_ref}^{{commit}}"),
            ],
            &cancel,
        )
        .await?
        .stdout
        .trim()
        .to_owned();

        let _ = run_git(repo, &["worktree".to_owned(), "prune".to_owned()], &cancel).await;

        if root.exists() {
            let _ = run_git(repo, &worktree_remove_args(&root_arg), &cancel).await;
            if root.exists() {
                std::fs::remove_dir_all(&root)?;
            }
        }

        let _ = run_git(
            repo,
            &["branch".to_owned(), "-D".to_owned(), branch.clone()],
            &cancel,
        )
        .await;

        if let Some(parent) = root.parent() {
            std::fs::create_dir_all(parent)?;
        }

        run_git_checked(
            repo,
            &[
                "worktree".to_owned(),
                "add".to_owned(),
                "-b".to_owned(),
                branch.clone(),
                root_arg,
                base_commit.clone(),
            ],
            &cancel,
        )
        .await?;

        Ok(Self {
            root,
            repo: repo.to_path_buf(),
            base_ref: base_commit,
            branch,
            run_id: run_id.to_owned(),
        })
    }

    /// The identity coder commits should use: the repository's configured
    /// `user.name`/`user.email` (what the user's own commits use), falling back
    /// to Centola Agent when either is unset.
    async fn resolved_identity(&self) -> (String, String) {
        let cancel = CancellationToken::new();
        let name = configured_value(&self.repo, "user.name", &cancel).await;
        let email = configured_value(&self.repo, "user.email", &cancel).await;
        identity_or_fallback(name.as_deref(), email.as_deref())
    }

    fn normalize_commit_message(message: &str) -> Cow<'_, str> {
        if !message.contains('\\') {
            return Cow::Borrowed(message);
        }
        let mut out = String::with_capacity(message.len());
        let mut chars = message.chars().peekable();
        let mut changed = false;
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.peek().copied() {
                    Some('n') => {
                        chars.next();
                        out.push('\n');
                        changed = true;
                        continue;
                    }
                    Some('r') => {
                        chars.next();
                        if chars.peek() == Some(&'n') {
                            chars.next();
                        }
                        out.push('\n');
                        changed = true;
                        continue;
                    }
                    Some('t') => {
                        chars.next();
                        out.push('\t');
                        changed = true;
                        continue;
                    }
                    _ => {}
                }
            }
            out.push(ch);
        }
        if changed {
            Cow::Owned(out)
        } else {
            Cow::Borrowed(message)
        }
    }

    /// Stage everything and commit. Returns `None` when the worktree is clean.
    pub async fn commit_all(&self, message: &str) -> Result<Option<String>, BackendError> {
        let cancel = CancellationToken::new();
        run_git_checked(&self.root, &["add".to_owned(), "-A".to_owned()], &cancel).await?;

        let status = run_git_checked(
            &self.root,
            &["status".to_owned(), "--porcelain".to_owned()],
            &cancel,
        )
        .await?;
        if status.stdout.trim().is_empty() {
            return Ok(None);
        }

        let normalized = Self::normalize_commit_message(message);
        let message = if normalized.trim().is_empty() {
            Cow::Borrowed(DEFAULT_COMMIT_MESSAGE)
        } else {
            normalized
        };
        let (name, email) = self.resolved_identity().await;
        run_git_checked(
            &self.root,
            &[
                "-c".to_owned(),
                format!("user.name={name}"),
                "-c".to_owned(),
                format!("user.email={email}"),
                "commit".to_owned(),
                "-m".to_owned(),
                message.into_owned(),
            ],
            &cancel,
        )
        .await?;

        let sha = run_git_checked(
            &self.root,
            &["rev-parse".to_owned(), "HEAD".to_owned()],
            &cancel,
        )
        .await?
        .stdout
        .trim()
        .to_owned();
        Ok(Some(sha))
    }

    /// Commit dirty work (so the artifact is never empty by accident) and
    /// return `(new_commit, full_diff)`.
    pub async fn snapshot(&self, message: &str) -> Result<(Option<String>, String), BackendError> {
        let commit = self.commit_all(message).await?;
        let diff = self.diff().await?;
        Ok((commit, diff))
    }

    /// Full patch from the base ref to the current HEAD, with the whole file
    /// as context so the coder diff shows full files rather than only hunks.
    pub async fn diff(&self) -> Result<String, BackendError> {
        self.diff_from(&self.base_ref).await
    }

    pub async fn diff_from(&self, base: &str) -> Result<String, BackendError> {
        let cancel = CancellationToken::new();
        let index_dir = tempfile::Builder::new()
            .prefix("centola-diff-index-")
            .tempdir()?;
        let index_path = index_dir.path().join("index");
        let index_arg = path_arg(&index_path)?;
        let envs = [("GIT_INDEX_FILE", index_arg.as_str())];

        run_git_with_env(
            &self.root,
            &["add".to_owned(), "-A".to_owned()],
            &envs,
            &cancel,
        )
        .await?
        .ensure_success()?;

        let output = run_git_with_env(
            &self.root,
            &[
                "diff".to_owned(),
                "--no-ext-diff".to_owned(),
                FULL_DIFF_CONTEXT.to_owned(),
                base.to_owned(),
            ],
            &envs,
            &cancel,
        )
        .await?
        .ensure_success()?;
        Ok(output.stdout)
    }

    /// Commit hashes made on the scratch branch since the base ref, oldest
    /// first.
    pub async fn commits(&self) -> Result<Vec<String>, BackendError> {
        self.commits_from(&self.base_ref).await
    }

    pub async fn commits_from(&self, base: &str) -> Result<Vec<String>, BackendError> {
        let cancel = CancellationToken::new();
        let output = run_git_checked(
            &self.root,
            &[
                "rev-list".to_owned(),
                "--reverse".to_owned(),
                format!("{base}..HEAD"),
            ],
            &cancel,
        )
        .await?;
        Ok(output
            .stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToOwned::to_owned)
            .collect())
    }

    pub async fn is_clean(&self) -> Result<bool, BackendError> {
        let cancel = CancellationToken::new();
        let status = run_git_checked(
            &self.root,
            &["status".to_owned(), "--porcelain".to_owned()],
            &cancel,
        )
        .await?;
        Ok(status.stdout.trim().is_empty())
    }

    async fn git_path(
        &self,
        relative: &str,
        cancel: &CancellationToken,
    ) -> Result<PathBuf, BackendError> {
        let output = run_git_checked(
            &self.root,
            &[
                "rev-parse".to_owned(),
                "--git-path".to_owned(),
                relative.to_owned(),
            ],
            cancel,
        )
        .await?;
        let path = PathBuf::from(output.stdout.trim());
        Ok(if path.is_absolute() {
            path
        } else {
            self.root.join(path)
        })
    }

    pub async fn rebase_in_progress(&self) -> Result<bool, BackendError> {
        let cancel = CancellationToken::new();
        let merge = self.git_path("rebase-merge", &cancel).await?;
        if merge.exists() {
            return Ok(true);
        }
        let apply = self.git_path("rebase-apply", &cancel).await?;
        Ok(apply.exists())
    }

    /// The operation an interrupted merge, rebase, cherry-pick or revert left
    /// in the worktree, if any.
    pub async fn operation_in_progress(&self) -> Result<Option<OperationKind>, BackendError> {
        let cancel = CancellationToken::new();
        crate::repo::operation_state(&self.root, &cancel).await
    }

    /// Continue the in-progress operation after the session resolved the
    /// conflicts. Every file that git still reports as unmerged is staged
    /// first (only those: unrelated pending changes in the checkout are left
    /// alone), and a file that still carries conflict markers blocks the
    /// continue so the session has to finish resolving it. A still-conflicting
    /// operation is reported as `Conflict` rather than an error.
    pub async fn continue_operation(
        &self,
        cancel: &CancellationToken,
    ) -> Result<ContinueOperationOutcome, BackendError> {
        let Some(operation) = self.operation_in_progress().await? else {
            return Ok(ContinueOperationOutcome::NothingInProgress);
        };
        // A rebase replay is relative to a new target rather than this
        // workspace's frozen base. Capture it before continue removes the
        // rebase state; live checkouts still report their own base.
        let base = if operation == OperationKind::Rebase && !self.is_live() {
            self.pending_rebase_target(cancel)
                .await?
                .unwrap_or_else(|| self.base_ref.clone())
        } else {
            self.base_ref.clone()
        };
        let unmerged = self.conflicted_paths().await.unwrap_or_default();
        if !unmerged.is_empty() {
            let markers: Vec<String> = unmerged
                .iter()
                .filter(|path| has_conflict_markers(&self.root.join(path)))
                .cloned()
                .collect();
            if !markers.is_empty() {
                return Ok(ContinueOperationOutcome::Conflict { paths: markers });
            }
            let mut args = vec!["add".to_owned(), "--".to_owned()];
            args.extend(unmerged.iter().cloned());
            run_git_checked(&self.root, &args, cancel).await?;
        }
        match crate::repo::continue_operation(&self.root, cancel).await {
            Ok(_) => Ok(ContinueOperationOutcome::Completed { operation, base }),
            Err(error) => {
                let remaining = self.conflicted_paths().await.unwrap_or_default();
                if !remaining.is_empty() {
                    return Ok(ContinueOperationOutcome::Conflict { paths: remaining });
                }
                if self.operation_in_progress().await?.is_some() {
                    return Ok(ContinueOperationOutcome::StillInProgress { operation });
                }
                Err(error)
            }
        }
    }

    async fn pending_rebase_target(
        &self,
        cancel: &CancellationToken,
    ) -> Result<Option<String>, BackendError> {
        for dir in ["rebase-merge", "rebase-apply"] {
            let onto = self.git_path(&format!("{dir}/onto"), cancel).await?;
            if let Ok(text) = std::fs::read_to_string(onto) {
                let target = text.trim();
                if !target.is_empty() {
                    return Ok(Some(target.to_owned()));
                }
            }
        }
        Ok(None)
    }

    pub async fn conflicted_paths(&self) -> Result<Vec<String>, BackendError> {
        let cancel = CancellationToken::new();
        let output = run_git_checked(
            &self.root,
            &[
                "diff".to_owned(),
                "--name-only".to_owned(),
                "--diff-filter=U".to_owned(),
            ],
            &cancel,
        )
        .await?;
        Ok(output
            .stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToOwned::to_owned)
            .collect())
    }

    pub async fn abort_rebase(&self) -> Result<(), BackendError> {
        if self.is_live() {
            // An interrupted operation in the live checkout belongs to the user.
            return Ok(());
        }
        if !self.rebase_in_progress().await? {
            return Ok(());
        }
        let cancel = CancellationToken::new();
        run_git_checked(
            &self.root,
            &["rebase".to_owned(), "--abort".to_owned()],
            &cancel,
        )
        .await?;
        Ok(())
    }

    /// Rebase the checked-out scratch branch onto `target`, replaying only the
    /// commits made since `old_base`. When `abort_on_conflict` is true the
    /// rebase is rolled back before returning `Conflict`; otherwise the
    /// worktree is left stopped at the conflict so a session can resolve it.
    pub async fn rebase_onto(
        &self,
        old_base: &str,
        target: &str,
        abort_on_conflict: bool,
        cancel: &CancellationToken,
    ) -> Result<RebaseOutcome, BackendError> {
        if self.is_live() {
            return Err(BackendError::InvalidInput(
                "this session runs on the repository's own checkout and cannot rebase it"
                    .to_owned(),
            ));
        }
        let args = vec![
            "rebase".to_owned(),
            "--onto".to_owned(),
            target.to_owned(),
            old_base.to_owned(),
        ];
        let output = run_git_with_env(&self.root, &args, &[("GIT_EDITOR", "true")], cancel).await?;
        if output.status.success() {
            return Ok(RebaseOutcome::Completed);
        }
        if self.rebase_in_progress().await? {
            let paths = self.conflicted_paths().await.unwrap_or_default();
            if abort_on_conflict {
                let _ = self.abort_rebase().await;
                return Ok(RebaseOutcome::Conflict { paths });
            }
            return Ok(RebaseOutcome::Conflict { paths });
        }
        output.ensure_success()?;
        Ok(RebaseOutcome::Completed)
    }

    /// Continue an in-progress rebase after the session resolved and staged
    /// the current conflict.
    pub async fn continue_rebase(
        &self,
        cancel: &CancellationToken,
    ) -> Result<ContinueRebaseOutcome, BackendError> {
        if !self.rebase_in_progress().await? {
            return Err(BackendError::InvalidInput(
                "no rebase is in progress".to_owned(),
            ));
        }
        let target = self.pending_rebase_target(cancel).await?.ok_or_else(|| {
            BackendError::InvalidInput("the in-progress rebase has no target commit".to_owned())
        })?;
        run_git_checked(&self.root, &["add".to_owned(), "-A".to_owned()], cancel).await?;
        let mut output = run_git_with_env(
            &self.root,
            &["rebase".to_owned(), "--continue".to_owned()],
            &[("GIT_EDITOR", "true")],
            cancel,
        )
        .await?;
        if !output.status.success() {
            let stderr = output.stderr.to_ascii_lowercase();
            if stderr.contains("no changes")
                || stderr.contains("nothing to commit")
                || stderr.contains("empty commit")
            {
                output = run_git_with_env(
                    &self.root,
                    &["rebase".to_owned(), "--skip".to_owned()],
                    &[("GIT_EDITOR", "true")],
                    cancel,
                )
                .await?;
            }
        }
        if output.status.success() {
            return Ok(ContinueRebaseOutcome::Completed { target });
        }
        if self.rebase_in_progress().await? {
            let paths = self.conflicted_paths().await.unwrap_or_default();
            return Ok(ContinueRebaseOutcome::Conflict { paths });
        }
        output.ensure_success()?;
        Ok(ContinueRebaseOutcome::Completed { target })
    }

    /// Synchronous best-effort variant used by session pruning, which runs on
    /// non-async persistence paths.
    pub fn discard_blocking(&self) {
        if self.is_live() {
            // The live checkout belongs to the user; there is no scratch
            // worktree or branch to remove.
            return;
        }
        if let Ok(root_arg) = path_arg(&self.root) {
            let _ = std::process::Command::new("git")
                .current_dir(&self.repo)
                .args(worktree_remove_args(&root_arg))
                .status();
        }
        if self.root.exists() {
            let _ = std::fs::remove_dir_all(&self.root);
        }
        let _ = std::process::Command::new("git")
            .current_dir(&self.repo)
            .args(["branch", "-D", &self.branch])
            .status();
    }

    /// Remove the worktree and its branch. Best-effort: git failures are
    /// ignored, but a directory that cannot be removed is reported. A live
    /// workspace has nothing of its own to remove.
    pub async fn discard(self) -> Result<(), BackendError> {
        if self.is_live() {
            return Ok(());
        }
        let cancel = CancellationToken::new();
        let _ = self.abort_rebase().await;
        if let Ok(root_arg) = path_arg(&self.root) {
            let _ = run_git(&self.repo, &worktree_remove_args(&root_arg), &cancel).await;
        }
        if self.root.exists() {
            std::fs::remove_dir_all(&self.root)?;
        }
        let _ = run_git(
            &self.repo,
            &["branch".to_owned(), "-D".to_owned(), self.branch.clone()],
            &cancel,
        )
        .await;
        Ok(())
    }
}

/// Whether a file still contains a complete git conflict block. Requiring the
/// opening, separator, and closing markers avoids treating unrelated content
/// such as Markdown setext heading underlines (`=======`) as unresolved.
fn has_conflict_markers(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut in_conflict = false;
    let mut has_separator = false;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.starts_with("<<<<<<< ") {
            in_conflict = true;
            has_separator = false;
        } else if in_conflict && line.trim_end() == "=======" {
            has_separator = true;
        } else if in_conflict && has_separator && line.starts_with(">>>>>>> ") {
            return true;
        }
    }
    false
}

async fn configured_value(repo: &Path, key: &str, cancel: &CancellationToken) -> Option<String> {
    let output = run_git(
        repo,
        &["config".to_owned(), "--get".to_owned(), key.to_owned()],
        cancel,
    )
    .await
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = output.stdout.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn identity_or_fallback(name: Option<&str>, email: Option<&str>) -> (String, String) {
    match (name, email) {
        (Some(name), Some(email)) => (name.to_owned(), email.to_owned()),
        _ => (
            FALLBACK_AUTHOR_NAME.to_owned(),
            FALLBACK_AUTHOR_EMAIL.to_owned(),
        ),
    }
}

fn worktree_remove_args(root_arg: &str) -> Vec<String> {
    vec![
        "worktree".to_owned(),
        "remove".to_owned(),
        "--force".to_owned(),
        root_arg.to_owned(),
    ]
}

/// The scratch branch name for a coder `run_id`.
pub fn branch_name(run_id: &str) -> String {
    branch_name_for(WorkspaceKind::Coder, run_id)
}

/// The scratch branch name for `run_id` under `kind`.
pub fn branch_name_for(kind: WorkspaceKind, run_id: &str) -> String {
    format!("{}{}", kind.branch_prefix(), short_hash(run_id.as_bytes()))
}

/// Stable short hash identifying one repository on the host.
pub(crate) fn repo_key(repo: &Path) -> String {
    short_hash(repo.as_os_str().as_encoded_bytes())
}

fn default_worktree_root() -> PathBuf {
    default_worktree_root_from(|key| std::env::var_os(key))
}

fn default_worktree_root_from<F>(get: F) -> PathBuf
where
    F: FnMut(&str) -> Option<std::ffi::OsString>,
{
    AppPaths::from_env(get)
        .map(|paths| paths.worktrees_dir())
        .unwrap_or_else(|_| std::env::temp_dir())
}

fn configured_worktree_root(configured_root: Option<&Path>) -> PathBuf {
    configured_root
        .map(Path::to_path_buf)
        .unwrap_or_else(default_worktree_root)
}

/// Stable parent directory holding all scratch worktrees for one repository.
pub(crate) fn repo_worktree_parent(repo: &Path, configured_root: Option<&Path>) -> PathBuf {
    configured_worktree_root(configured_root)
        .join(format!("{REPO_WORKTREE_PREFIX}{}", repo_key(repo)))
}

/// The full coder worktree path for `run_id` under the configured root (or the
/// default home state directory).
pub fn worktree_root_for(repo: &Path, run_id: &str, configured_root: Option<&Path>) -> PathBuf {
    worktree_root_for_kind(repo, run_id, configured_root, WorkspaceKind::Coder)
}

/// The full worktree path for `run_id` under `kind`.
pub fn worktree_root_for_kind(
    repo: &Path,
    run_id: &str,
    configured_root: Option<&Path>,
    kind: WorkspaceKind,
) -> PathBuf {
    repo_worktree_parent(repo, configured_root).join(format!(
        "{}{}",
        kind.worktree_prefix(),
        short_hash(run_id.as_bytes())
    ))
}

fn legacy_worktree_root_for_kind(
    run_id: &str,
    configured_root: Option<&Path>,
    kind: WorkspaceKind,
) -> PathBuf {
    configured_worktree_root(configured_root).join(format!("{}{run_id}", kind.worktree_prefix()))
}

fn migrate_legacy_worktree(repo: &Path, legacy: &Path, target: &Path) -> bool {
    if !legacy.is_dir() || target.exists() {
        return false;
    }
    if let Some(parent) = target.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    let moved = std::process::Command::new("git")
        .current_dir(repo)
        .args(["worktree", "move"])
        .arg(legacy)
        .arg(target)
        .status()
        .is_ok_and(|status| status.success());
    moved && target.is_dir()
}

/// Resolve a persisted worktree root, migrating the pre-2026-12-20 path
/// (`<root>/centola-coder-<run>`) into the per-repository parent when found.
///
/// Sessions saved before the default root moved out of `/tmp` are located
/// read-only in the system temp directory; those worktrees are never moved.
pub(crate) fn worktree_root_for_restore(
    repo: &Path,
    run_id: &str,
    configured_root: Option<&Path>,
) -> PathBuf {
    let root = worktree_root_for(repo, run_id, configured_root);
    if root.is_dir() {
        return root;
    }
    if configured_root.is_none() {
        let temp_root = std::env::temp_dir();
        let previous = worktree_root_for(repo, run_id, Some(temp_root.as_path()));
        if previous.is_dir() {
            return previous;
        }
    }
    let legacy = legacy_worktree_root_for_kind(run_id, configured_root, WorkspaceKind::Coder);
    if legacy.is_dir() {
        if configured_root.is_some() && migrate_legacy_worktree(repo, &legacy, &root) {
            return root;
        }
        return legacy;
    }
    if configured_root.is_none() {
        let temp_root = std::env::temp_dir();
        let legacy =
            legacy_worktree_root_for_kind(run_id, Some(temp_root.as_path()), WorkspaceKind::Coder);
        if legacy.is_dir() {
            return legacy;
        }
    }
    root
}

pub(crate) fn validate_run_id(run_id: &str) -> Result<(), BackendError> {
    if run_id.is_empty()
        || !run_id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        return Err(BackendError::InvalidInput(format!(
            "{run_id:?} is not a valid agent run id (use [A-Za-z0-9_-]+)"
        )));
    }
    Ok(())
}

fn validate_base_ref(base_ref: &str) -> Result<(), BackendError> {
    if base_ref.trim().is_empty() || base_ref.starts_with('-') {
        return Err(BackendError::InvalidInput(format!(
            "{base_ref:?} is not a valid base ref"
        )));
    }
    Ok(())
}

pub(crate) fn path_arg(path: &Path) -> Result<String, BackendError> {
    path.to_str().map(ToOwned::to_owned).ok_or_else(|| {
        BackendError::InvalidInput(format!("path is not valid UTF-8: {}", path.display()))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    async fn git(cwd: &Path, args: &[&str]) {
        let cancel = CancellationToken::new();
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        run_git_checked(cwd, &args, &cancel)
            .await
            .expect("git command");
    }

    async fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        git(dir.path(), &["init", "-q"]).await;
        git(dir.path(), &["config", "user.email", "test@example.com"]).await;
        git(dir.path(), &["config", "user.name", "Test"]).await;
        fs::write(dir.path().join("file.txt"), "one\n").expect("write fixture");
        git(dir.path(), &["add", "-A"]).await;
        git(dir.path(), &["commit", "-qm", "init"]).await;
        dir
    }

    #[tokio::test]
    async fn provision_creates_and_discards_worktree_and_branch() {
        let repo = fixture().await;
        let parent = tempfile::tempdir().expect("worktree parent");
        let workspace = AgentWorkspace::provision(repo.path(), "HEAD", "run1", Some(parent.path()))
            .await
            .expect("provision");

        assert!(workspace.root.is_dir());
        assert!(workspace.root.join(".git").is_file());
        assert!(workspace.root.join("file.txt").is_file());

        let cancel = CancellationToken::new();
        let branches = run_git_checked(
            repo.path(),
            &[
                "branch".to_owned(),
                "--list".to_owned(),
                workspace.branch.clone(),
            ],
            &cancel,
        )
        .await
        .expect("branch list")
        .stdout;
        assert!(branches.contains(&branch_name("run1")));
        assert_eq!(workspace.branch, branch_name("run1"));
        assert_eq!(
            workspace.branch.chars().count(),
            "centola/coder-".len() + NAME_HASH_LEN
        );

        let root = workspace.root.clone();
        let repo_parent = root.parent().expect("repo parent").to_path_buf();
        let branch = workspace.branch.clone();
        workspace.discard().await.expect("discard");
        assert!(!root.exists());
        assert!(
            repo_parent.is_dir(),
            "persistent sandbox mount root must remain"
        );

        let list = run_git_checked(
            repo.path(),
            &[
                "worktree".to_owned(),
                "list".to_owned(),
                "--porcelain".to_owned(),
            ],
            &cancel,
        )
        .await
        .expect("worktree list")
        .stdout;
        assert!(!list.contains(&format!("centola-coder-{}", short_hash(b"run1"))));

        let branches = run_git_checked(
            repo.path(),
            &["branch".to_owned(), "--list".to_owned(), branch],
            &cancel,
        )
        .await
        .expect("branch list")
        .stdout;
        assert!(branches.trim().is_empty());
    }

    #[tokio::test]
    async fn commit_all_and_diff_report_changes() {
        let repo = fixture().await;
        let parent = tempfile::tempdir().expect("worktree parent");
        let workspace = AgentWorkspace::provision(repo.path(), "HEAD", "run2", Some(parent.path()))
            .await
            .expect("provision");

        assert_eq!(workspace.commit_all("clean").await.expect("clean"), None);

        fs::write(workspace.root.join("file.txt"), "two\n").expect("edit");
        let sha = workspace
            .commit_all("edit file")
            .await
            .expect("commit")
            .expect("a commit");
        assert_eq!(sha.len(), 40);

        let diff = workspace.diff().await.expect("diff");
        assert!(diff.contains("file.txt"));
        assert!(diff.contains("+two"));

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn commit_all_decodes_escaped_newlines_in_messages() {
        let repo = fixture().await;
        let parent = tempfile::tempdir().expect("worktree parent");
        let workspace =
            AgentWorkspace::provision(repo.path(), "HEAD", "escaped", Some(parent.path()))
                .await
                .expect("provision");

        fs::write(workspace.root.join("file.txt"), "two\n").expect("edit");
        workspace
            .commit_all("subject\\n\\nbody\\n- item")
            .await
            .expect("commit")
            .expect("a commit");

        let cancel = CancellationToken::new();
        let message = run_git_checked(
            &workspace.root,
            &["log".to_owned(), "-1".to_owned(), "--format=%B".to_owned()],
            &cancel,
        )
        .await
        .expect("commit message")
        .stdout;
        assert_eq!(message.trim_end(), "subject\n\nbody\n- item");

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn diff_includes_uncommitted_and_untracked_work() {
        let repo = fixture().await;
        fs::write(repo.path().join(".gitignore"), "*.tmp\n").expect("gitignore");
        git(repo.path(), &["add", "-A"]).await;
        git(repo.path(), &["commit", "-qm", "ignore temp files"]).await;

        let parent = tempfile::tempdir().expect("worktree parent");
        let workspace =
            AgentWorkspace::provision(repo.path(), "HEAD", "dirty-diff", Some(parent.path()))
                .await
                .expect("provision");

        fs::write(workspace.root.join("file.txt"), "two\n").expect("edit");
        fs::write(workspace.root.join("new.txt"), "new\n").expect("new file");
        fs::write(workspace.root.join("scratch.tmp"), "temporary\n").expect("temp file");

        let diff = workspace.diff().await.expect("diff");
        assert!(diff.contains("file.txt"), "{diff}");
        assert!(diff.contains("+two"), "{diff}");
        assert!(diff.contains("new.txt"), "{diff}");
        assert!(diff.contains("+new"), "{diff}");
        assert!(!diff.contains("scratch.tmp"), "{diff}");

        let cancel = CancellationToken::new();
        let status = run_git_checked(
            &workspace.root,
            &["status".to_owned(), "--porcelain".to_owned()],
            &cancel,
        )
        .await
        .expect("status")
        .stdout;
        assert!(status.lines().any(|line| line == " M file.txt"), "{status}");
        assert!(status.lines().any(|line| line == "?? new.txt"), "{status}");

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn commit_all_skips_ignored_temporary_files() {
        let repo = fixture().await;
        fs::write(repo.path().join(".gitignore"), "*.tmp\n").expect("gitignore");
        git(repo.path(), &["add", "-A"]).await;
        git(repo.path(), &["commit", "-qm", "ignore temp files"]).await;

        let parent = tempfile::tempdir().expect("worktree parent");
        let workspace =
            AgentWorkspace::provision(repo.path(), "HEAD", "ignored", Some(parent.path()))
                .await
                .expect("provision");

        fs::write(workspace.root.join("file.txt"), "two\n").expect("edit");
        fs::write(workspace.root.join("scratch.tmp"), "temporary\n").expect("temp file");
        workspace.commit_all("edit file").await.expect("commit");

        let diff = workspace.diff().await.expect("diff");
        assert!(diff.contains("file.txt"), "{diff}");
        assert!(!diff.contains("scratch.tmp"), "{diff}");

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn commit_all_uses_the_repository_identity() {
        let repo = fixture().await;
        let parent = tempfile::tempdir().expect("worktree parent");
        let workspace =
            AgentWorkspace::provision(repo.path(), "HEAD", "identity", Some(parent.path()))
                .await
                .expect("provision");

        fs::write(workspace.root.join("file.txt"), "identified\n").expect("edit");
        workspace.commit_all("edit file").await.expect("commit");

        let cancel = CancellationToken::new();
        let author = run_git_checked(
            &workspace.root,
            &[
                "log".to_owned(),
                "-1".to_owned(),
                "--format=%an%n%ae".to_owned(),
            ],
            &cancel,
        )
        .await
        .expect("commit author")
        .stdout;
        let lines: Vec<&str> = author.lines().collect();
        assert_eq!(lines, ["Test", "test@example.com"]);

        workspace.discard().await.expect("discard");
    }

    #[test]
    fn identity_falls_back_when_the_repository_has_none() {
        assert_eq!(
            identity_or_fallback(Some("Ada"), Some("ada@example.com")),
            ("Ada".to_owned(), "ada@example.com".to_owned())
        );
        assert_eq!(
            identity_or_fallback(None, None),
            (
                FALLBACK_AUTHOR_NAME.to_owned(),
                FALLBACK_AUTHOR_EMAIL.to_owned()
            )
        );
        assert_eq!(
            identity_or_fallback(Some("Ada"), None),
            (
                FALLBACK_AUTHOR_NAME.to_owned(),
                FALLBACK_AUTHOR_EMAIL.to_owned()
            )
        );
        assert_eq!(
            identity_or_fallback(None, Some("ada@example.com")),
            (
                FALLBACK_AUTHOR_NAME.to_owned(),
                FALLBACK_AUTHOR_EMAIL.to_owned()
            )
        );
    }

    #[tokio::test]
    async fn diff_keeps_the_whole_file_as_context() {
        let repo = fixture().await;
        let content: String = (1..=40).map(|n| format!("line {n}\n")).collect();
        fs::write(repo.path().join("file.txt"), &content).expect("write long file");
        git(repo.path(), &["add", "-A"]).await;
        git(repo.path(), &["commit", "-qm", "long"]).await;

        let parent = tempfile::tempdir().expect("worktree parent");
        let workspace = AgentWorkspace::provision(repo.path(), "HEAD", "full", Some(parent.path()))
            .await
            .expect("provision");

        let edited = content.replace("line 20\n", "line twenty\n");
        fs::write(workspace.root.join("file.txt"), edited).expect("edit");
        workspace.commit_all("edit").await.expect("commit");

        let diff = workspace.diff().await.expect("diff");
        assert!(
            diff.contains(" line 1\n"),
            "diff is missing the file's leading context:\n{diff}"
        );
        assert!(
            diff.contains(" line 40\n"),
            "diff is missing the file's trailing context:\n{diff}"
        );
        assert!(diff.contains("-line 20"));
        assert!(diff.contains("+line twenty"));

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn commits_are_oldest_first_and_diff_contains_both() {
        let repo = fixture().await;
        let parent = tempfile::tempdir().expect("worktree parent");
        let workspace = AgentWorkspace::provision(repo.path(), "HEAD", "run3", Some(parent.path()))
            .await
            .expect("provision");

        fs::write(workspace.root.join("a.txt"), "a\n").expect("write a");
        workspace.commit_all("add a").await.expect("commit a");
        fs::write(workspace.root.join("b.txt"), "b\n").expect("write b");
        workspace.commit_all("add b").await.expect("commit b");

        let commits = workspace.commits().await.expect("commits");
        assert_eq!(commits.len(), 2);
        assert_ne!(commits[0], commits[1]);

        let diff = workspace.diff().await.expect("diff");
        assert!(diff.contains("a.txt"));
        assert!(diff.contains("b.txt"));

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn snapshot_commits_dirty_work() {
        let repo = fixture().await;
        let parent = tempfile::tempdir().expect("worktree parent");
        let workspace = AgentWorkspace::provision(repo.path(), "HEAD", "run4", Some(parent.path()))
            .await
            .expect("provision");

        fs::write(workspace.root.join("file.txt"), "dirty\n").expect("edit");
        let (commit, diff) = workspace.snapshot("snapshot").await.expect("snapshot");
        assert!(commit.is_some());
        assert!(diff.contains("+dirty"));

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn a_live_workspace_is_the_checkout_and_is_never_discarded() {
        let repo = fixture().await;
        let workspace = AgentWorkspace::live(repo.path(), "HEAD", "live-run");
        assert!(workspace.is_live());
        assert_eq!(workspace.root, repo.path());

        // Discarding a live workspace must leave the user's checkout alone.
        workspace.clone().discard().await.expect("discard");
        workspace.discard_blocking();
        let cancel = CancellationToken::new();
        let still_there = run_git(
            repo.path(),
            &["rev-parse".to_owned(), "--is-inside-work-tree".to_owned()],
            &cancel,
        )
        .await
        .expect("rev-parse");
        assert!(still_there.status.success());
        assert!(repo.path().join("file.txt").is_file());
        // And a live session cannot have its checkout rebased.
        let error = workspace
            .rebase_onto("HEAD", "HEAD", true, &cancel)
            .await
            .expect_err("live rebase");
        assert!(matches!(error, BackendError::InvalidInput(_)), "{error:?}");
    }

    #[tokio::test]
    async fn a_live_workspace_continues_an_interrupted_cherry_pick() {
        let repo = fixture().await;
        git(repo.path(), &["branch", "feature"]).await;
        git(repo.path(), &["checkout", "-q", "feature"]).await;
        fs::write(repo.path().join("file.txt"), "feature\n").expect("feature side");
        git(repo.path(), &["add", "-A"]).await;
        git(repo.path(), &["commit", "-qm", "feature"]).await;
        git(repo.path(), &["checkout", "-q", "-"]).await;
        fs::write(repo.path().join("file.txt"), "main\n").expect("main side");
        git(repo.path(), &["add", "-A"]).await;
        git(repo.path(), &["commit", "-qm", "main"]).await;
        let cancel = CancellationToken::new();
        let picked = run_git_checked(
            repo.path(),
            &["rev-parse".to_owned(), "feature".to_owned()],
            &cancel,
        )
        .await
        .expect("rev-parse")
        .stdout
        .trim()
        .to_owned();

        let workspace = AgentWorkspace::live(repo.path(), "HEAD", "live-pick");
        assert!(
            workspace
                .operation_in_progress()
                .await
                .expect("op")
                .is_none()
        );
        assert_eq!(
            workspace
                .continue_operation(&cancel)
                .await
                .expect("continue"),
            ContinueOperationOutcome::NothingInProgress
        );

        let conflict = run_git(
            repo.path(),
            &["cherry-pick".to_owned(), picked.clone()],
            &cancel,
        )
        .await
        .expect("cherry-pick");
        assert!(!conflict.status.success());
        assert_eq!(
            workspace.operation_in_progress().await.expect("op"),
            Some(OperationKind::CherryPick)
        );

        // Markers still on disk block the continue and name the file.
        assert_eq!(
            workspace
                .continue_operation(&cancel)
                .await
                .expect("continue"),
            ContinueOperationOutcome::Conflict {
                paths: vec!["file.txt".to_owned()]
            }
        );

        // Resolving the file (without staging it) lets the tool stage and
        // finish the cherry-pick.
        fs::write(repo.path().join("file.txt"), "merged\n").expect("resolve");
        assert_eq!(
            workspace
                .continue_operation(&cancel)
                .await
                .expect("continue"),
            ContinueOperationOutcome::Completed {
                operation: OperationKind::CherryPick,
                base: "HEAD".to_owned(),
            }
        );
        assert!(
            workspace
                .operation_in_progress()
                .await
                .expect("op")
                .is_none()
        );
        assert_eq!(
            fs::read_to_string(repo.path().join("file.txt")).expect("read"),
            "merged\n"
        );
        let head = run_git_checked(
            repo.path(),
            &["log".to_owned(), "-1".to_owned(), "--format=%s".to_owned()],
            &cancel,
        )
        .await
        .expect("log")
        .stdout;
        assert_eq!(head.trim(), "feature");
    }

    #[tokio::test]
    async fn provision_recovers_a_stale_branch() {
        let repo = fixture().await;
        let parent = tempfile::tempdir().expect("worktree parent");
        let first = AgentWorkspace::provision(repo.path(), "HEAD", "stale", Some(parent.path()))
            .await
            .expect("first provision");
        let root = first.root.clone();
        let branch = first.branch.clone();
        drop(first);

        let second = AgentWorkspace::provision(repo.path(), "HEAD", "stale", Some(parent.path()))
            .await
            .expect("second provision");
        assert_eq!(second.root, root);
        assert_eq!(second.branch, branch);
        assert!(second.root.is_dir());

        second.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn rejects_bad_run_ids_without_side_effects() {
        let repo = fixture().await;
        let parent = tempfile::tempdir().expect("worktree parent");

        for run_id in ["../x", "with space", "dot.dot", ""] {
            let error =
                AgentWorkspace::provision(repo.path(), "HEAD", run_id, Some(parent.path())).await;
            assert!(error.is_err(), "{run_id:?} must be rejected");
        }

        let cancel = CancellationToken::new();
        let list = run_git_checked(
            repo.path(),
            &[
                "worktree".to_owned(),
                "list".to_owned(),
                "--porcelain".to_owned(),
            ],
            &cancel,
        )
        .await
        .expect("worktree list")
        .stdout;
        assert_eq!(
            list.lines()
                .filter(|line| line.contains("centola-coder"))
                .count(),
            0
        );
    }
    #[tokio::test]
    async fn rebase_onto_replays_coder_commits_on_current_head() {
        let repo = fixture().await;
        let parent = tempfile::tempdir().expect("worktree parent");
        let workspace =
            AgentWorkspace::provision(repo.path(), "HEAD", "rebase-clean", Some(parent.path()))
                .await
                .expect("provision");
        let old_base = workspace.base_ref.clone();
        fs::write(workspace.root.join("coder.txt"), "coder\n").expect("coder file");
        workspace.commit_all("coder change").await.expect("commit");

        fs::write(repo.path().join("host.txt"), "host\n").expect("host file");
        git(repo.path(), &["add", "-A"]).await;
        git(repo.path(), &["commit", "-qm", "host change"]).await;
        let cancel = CancellationToken::new();
        let target = run_git_checked(
            repo.path(),
            &["rev-parse".to_owned(), "HEAD".to_owned()],
            &cancel,
        )
        .await
        .expect("target")
        .stdout
        .trim()
        .to_owned();

        let outcome = workspace
            .rebase_onto(&old_base, &target, true, &cancel)
            .await
            .expect("rebase");
        assert_eq!(outcome, RebaseOutcome::Completed);
        assert!(workspace.root.join("host.txt").is_file());
        let commits = workspace.commits_from(&target).await.expect("commits");
        assert_eq!(commits.len(), 1);
        let diff = workspace.diff_from(&target).await.expect("diff");
        assert!(diff.contains("coder.txt"), "{diff}");
        assert!(!diff.contains("host.txt"), "{diff}");
        assert!(!workspace.rebase_in_progress().await.expect("status"));

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn rebase_conflict_aborts_or_leaves_conflicts_for_continue() {
        let repo = fixture().await;
        let parent = tempfile::tempdir().expect("worktree parent");
        let workspace =
            AgentWorkspace::provision(repo.path(), "HEAD", "rebase-conflict", Some(parent.path()))
                .await
                .expect("provision");
        let old_base = workspace.base_ref.clone();
        fs::write(workspace.root.join("file.txt"), "coder\n").expect("coder edit");
        workspace.commit_all("coder edit").await.expect("commit");
        let cancel = CancellationToken::new();
        let coder_head = run_git_checked(
            &workspace.root,
            &["rev-parse".to_owned(), "HEAD".to_owned()],
            &cancel,
        )
        .await
        .expect("coder head")
        .stdout
        .trim()
        .to_owned();

        fs::write(repo.path().join("file.txt"), "host\n").expect("host edit");
        git(repo.path(), &["add", "-A"]).await;
        git(repo.path(), &["commit", "-qm", "host edit"]).await;
        let target = run_git_checked(
            repo.path(),
            &["rev-parse".to_owned(), "HEAD".to_owned()],
            &cancel,
        )
        .await
        .expect("target")
        .stdout
        .trim()
        .to_owned();

        let outcome = workspace
            .rebase_onto(&old_base, &target, true, &cancel)
            .await
            .expect("rebase");
        assert_eq!(
            outcome,
            RebaseOutcome::Conflict {
                paths: vec!["file.txt".to_owned()]
            }
        );
        assert!(!workspace.rebase_in_progress().await.expect("status"));
        let restored = run_git_checked(
            &workspace.root,
            &["rev-parse".to_owned(), "HEAD".to_owned()],
            &cancel,
        )
        .await
        .expect("restored head")
        .stdout
        .trim()
        .to_owned();
        assert_eq!(restored, coder_head);
        assert_eq!(
            fs::read_to_string(workspace.root.join("file.txt")).expect("content"),
            "coder\n"
        );

        let outcome = workspace
            .rebase_onto(&old_base, &target, false, &cancel)
            .await
            .expect("begin rebase");
        assert!(matches!(outcome, RebaseOutcome::Conflict { .. }));
        assert!(workspace.rebase_in_progress().await.expect("status"));
        fs::write(workspace.root.join("file.txt"), "merged\n").expect("resolve");
        let outcome = workspace
            .continue_rebase(&cancel)
            .await
            .expect("continue rebase");
        assert_eq!(
            outcome,
            ContinueRebaseOutcome::Completed {
                target: target.clone()
            }
        );
        assert!(!workspace.rebase_in_progress().await.expect("status"));
        let diff = workspace.diff_from(&target).await.expect("diff");
        assert!(diff.contains("-host"), "{diff}");
        assert!(diff.contains("+merged"), "{diff}");

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn rebase_continue_handles_a_second_conflict() {
        let repo = fixture().await;
        fs::write(repo.path().join("other.txt"), "base\n").expect("other file");
        git(repo.path(), &["add", "-A"]).await;
        git(repo.path(), &["commit", "-qm", "other base"]).await;
        let parent = tempfile::tempdir().expect("worktree parent");
        let workspace =
            AgentWorkspace::provision(repo.path(), "HEAD", "rebase-multi", Some(parent.path()))
                .await
                .expect("provision");
        let old_base = workspace.base_ref.clone();
        fs::write(workspace.root.join("file.txt"), "coder one\n").expect("first edit");
        workspace.commit_all("first").await.expect("first commit");
        fs::write(workspace.root.join("other.txt"), "coder two\n").expect("second edit");
        workspace.commit_all("second").await.expect("second commit");

        fs::write(repo.path().join("file.txt"), "host one\n").expect("host first");
        fs::write(repo.path().join("other.txt"), "host two\n").expect("host second");
        git(repo.path(), &["add", "-A"]).await;
        git(repo.path(), &["commit", "-qm", "host changes"]).await;
        let cancel = CancellationToken::new();
        let target = run_git_checked(
            repo.path(),
            &["rev-parse".to_owned(), "HEAD".to_owned()],
            &cancel,
        )
        .await
        .expect("target")
        .stdout
        .trim()
        .to_owned();

        let outcome = workspace
            .rebase_onto(&old_base, &target, false, &cancel)
            .await
            .expect("begin");
        assert_eq!(
            outcome,
            RebaseOutcome::Conflict {
                paths: vec!["file.txt".to_owned()]
            }
        );
        fs::write(workspace.root.join("file.txt"), "merged one\n").expect("resolve first");
        let outcome = workspace.continue_rebase(&cancel).await.expect("continue");
        assert_eq!(
            outcome,
            ContinueRebaseOutcome::Conflict {
                paths: vec!["other.txt".to_owned()]
            }
        );
        fs::write(workspace.root.join("other.txt"), "merged two\n").expect("resolve second");
        let outcome = workspace.continue_rebase(&cancel).await.expect("continue");
        assert_eq!(
            outcome,
            ContinueRebaseOutcome::Completed {
                target: target.clone()
            }
        );
        assert_eq!(
            workspace
                .commits_from(&target)
                .await
                .expect("commits")
                .len(),
            2
        );

        workspace.discard().await.expect("discard");
    }

    #[test]
    fn default_worktree_root_uses_home_state_directory() {
        #[cfg(unix)]
        let (home, state) = ("/home/test", "/home/test/state");
        #[cfg(windows)]
        let (home, state) = (r"C:\Users\test", r"C:\Users\test\state");
        let root = default_worktree_root_from(|key| match key {
            "HOME" => Some(home.into()),
            "XDG_STATE_HOME" => Some(state.into()),
            _ => None,
        });
        assert_eq!(root, PathBuf::from(state).join("centola").join("worktrees"));
    }

    #[test]
    fn default_worktree_root_falls_back_to_temp_without_home() {
        let root = default_worktree_root_from(|_| None);
        assert_eq!(root, std::env::temp_dir());
    }

    #[tokio::test]
    async fn restores_worktree_from_previous_temp_root_without_moving_it() {
        let repo = fixture().await;
        let cancel = CancellationToken::new();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let run_id = format!("temp-fallback-{nanos}");
        let temp_root = std::env::temp_dir();
        let old = worktree_root_for(repo.path(), &run_id, Some(temp_root.as_path()));
        if let Some(parent) = old.parent() {
            fs::create_dir_all(parent).expect("old root parent");
        }
        let branch = branch_name(&run_id);
        git(
            repo.path(),
            &[
                "worktree",
                "add",
                "-b",
                &branch,
                old.to_str().expect("old path"),
                "HEAD",
            ],
        )
        .await;
        let restored = worktree_root_for_restore(repo.path(), &run_id, None);
        assert_eq!(restored, old);
        assert!(old.is_dir());
        let new_default = worktree_root_for(repo.path(), &run_id, None);
        if new_default != old {
            assert!(!new_default.exists());
        }
        let _ = run_git(
            repo.path(),
            &[
                "worktree".to_owned(),
                "remove".to_owned(),
                "--force".to_owned(),
                old.to_str().expect("old path").to_owned(),
            ],
            &cancel,
        )
        .await;
        let _ = run_git(
            repo.path(),
            &["branch".to_owned(), "-D".to_owned(), branch],
            &cancel,
        )
        .await;
    }

    #[tokio::test]
    async fn restores_and_migrates_legacy_worktree_path() {
        let repo = fixture().await;
        let parent = tempfile::tempdir().expect("worktree parent");
        let cancel = CancellationToken::new();
        let legacy =
            legacy_worktree_root_for_kind("legacy-run", Some(parent.path()), WorkspaceKind::Coder);
        if let Some(parent) = legacy.parent() {
            fs::create_dir_all(parent).expect("legacy parent");
        }
        git(
            repo.path(),
            &[
                "worktree",
                "add",
                "-b",
                "centola/coder-legacy-run",
                legacy.to_str().expect("legacy path"),
                "HEAD",
            ],
        )
        .await;
        let restored = worktree_root_for_restore(repo.path(), "legacy-run", Some(parent.path()));
        assert_ne!(restored, legacy);
        assert!(restored.is_dir());
        assert!(!legacy.exists());
        let _ = run_git(
            repo.path(),
            &[
                "branch".to_owned(),
                "-D".to_owned(),
                "centola/coder-legacy-run".to_owned(),
            ],
            &cancel,
        )
        .await;
        let _ = run_git(
            repo.path(),
            &[
                "worktree".to_owned(),
                "remove".to_owned(),
                "--force".to_owned(),
                restored.to_str().expect("restored path").to_owned(),
            ],
            &cancel,
        )
        .await;
    }

    #[test]
    fn conflict_marker_detection_ignores_markdown_underlines() {
        let dir = tempfile::tempdir().expect("tempdir");
        let heading = dir.path().join("heading.md");
        fs::write(&heading, "Title\n=======\n").expect("write");
        assert!(!has_conflict_markers(&heading));

        let conflict = dir.path().join("conflict.txt");
        fs::write(
            &conflict,
            "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feature\n",
        )
        .expect("write");
        assert!(has_conflict_markers(&conflict));
    }
}

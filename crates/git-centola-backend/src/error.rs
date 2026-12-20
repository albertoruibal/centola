use std::io;
use std::path::PathBuf;

use git_centola_types::{ErrorPayload, GitError, RepoId};

use crate::config::ConfigError;

#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error(transparent)]
    Git(#[from] GitError),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("filesystem operation failed: {0}")]
    Io(#[from] io::Error),
    #[error("repository {0:?} is not registered")]
    UnknownRepo(RepoId),
    #[error("{0} is not a git worktree")]
    NotARepository(PathBuf),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("{0}")]
    Conflict(String),
    #[error("rebase stopped with conflicts in: {}", .0.join(", "))]
    RebaseConflict(Vec<String>),
    #[error(
        "refusing to start: repository git config contains credentials ({}); remove them from .git/config and retry",
        .0.join("; ")
    )]
    SecretsInGitConfig(Vec<String>),
    #[error("push rejected: {}", .0.message)]
    PushRejected(GitError),
    #[error("cannot remove worktree: {}", .0.message)]
    WorktreeRemoveNeedsForce(GitError),
    #[error("operation cancelled")]
    Cancelled,
    #[error("HTTP request failed: {}", describe_http_error(.0))]
    Http(#[from] reqwest::Error),
    #[error("{0}")]
    Upstream(String),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Flatten a `reqwest` error and its causes so an interrupted stream reports
/// why the body could not be decoded instead of only the generic Decode text.
fn describe_http_error(error: &reqwest::Error) -> String {
    use std::error::Error as _;

    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if !text.is_empty() && !message.contains(&text) {
            message.push_str(": ");
            message.push_str(&text);
        }
        source = cause.source();
    }
    message
}

impl From<BackendError> for ErrorPayload {
    fn from(error: BackendError) -> Self {
        match error {
            BackendError::Git(git) => {
                let detail = if git.stderr.is_empty() {
                    format!("exit code: {}", git.code)
                } else {
                    format!("{}\nexit code: {}", git.stderr, git.code)
                };
                if git.message.contains("not fully merged")
                    || git.stderr.contains("not fully merged")
                {
                    Self::new("branch_not_fully_merged", git.message, detail)
                } else {
                    Self::new("git_error", git.message, detail)
                }
            }
            BackendError::Config(error) => {
                Self::new("config_error", error.to_string(), error.to_string())
            }
            BackendError::Io(error) => Self::new("io_error", error.to_string(), error.to_string()),
            BackendError::UnknownRepo(id) => Self::new(
                "unknown_repo",
                format!("repository {id:?} is not registered"),
                String::new(),
            ),
            BackendError::NotARepository(path) => Self::new(
                "not_a_repository",
                format!("{} is not a git worktree", path.display()),
                String::new(),
            ),
            BackendError::InvalidInput(message) => {
                Self::new("invalid_input", message.clone(), message)
            }
            BackendError::Conflict(message) => Self::new("conflict", message.clone(), message),
            BackendError::RebaseConflict(paths) => {
                let message = format!("rebase stopped with conflicts in: {}", paths.join(", "));
                Self::new("agent_rebase_conflict", message.clone(), paths.join("\n"))
            }
            BackendError::SecretsInGitConfig(findings) => {
                let message = format!(
                    "refusing to start: repository git config contains credentials ({}); remove them from .git/config and retry",
                    findings.join("; ")
                );
                Self::new("secrets_in_git_config", message.clone(), message)
            }
            BackendError::PushRejected(git) => Self::new(
                "push_rejected",
                "the remote rejected the push because it has commits you do not have",
                if git.stderr.is_empty() {
                    format!("{}\nexit code: {}", git.message, git.code)
                } else {
                    format!("{}\nexit code: {}", git.stderr, git.code)
                },
            ),
            BackendError::WorktreeRemoveNeedsForce(git) => Self::new(
                "worktree_remove_needs_force",
                git.message,
                if git.stderr.is_empty() {
                    format!("exit code: {}", git.code)
                } else {
                    format!("{}\nexit code: {}", git.stderr, git.code)
                },
            ),
            BackendError::Cancelled => Self::new("cancelled", "operation cancelled", String::new()),
            BackendError::Http(error) => {
                let message = describe_http_error(&error);
                Self::new("http_error", message.clone(), message)
            }
            BackendError::Upstream(message) => {
                Self::new("upstream_error", message.clone(), message)
            }
            BackendError::Json(error) => {
                Self::new("json_error", error.to_string(), error.to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_unmerged_branch_deletion_errors() {
        let error = BackendError::Git(GitError::new(
            1,
            "error: the branch 'feature' is not fully merged",
            "error: the branch 'feature' is not fully merged.\n",
        ));
        let payload: ErrorPayload = error.into();
        assert_eq!(payload.code, "branch_not_fully_merged");
    }

    #[test]
    fn maps_worktree_removal_force_errors() {
        let error = BackendError::WorktreeRemoveNeedsForce(GitError::new(
            1,
            "fatal: '/tmp/wt' contains modified or untracked files, use --force to delete it",
            "fatal: '/tmp/wt' contains modified or untracked files, use --force to delete it\n",
        ));
        let payload: ErrorPayload = error.into();
        assert_eq!(payload.code, "worktree_remove_needs_force");
    }
}

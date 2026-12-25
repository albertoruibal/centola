use super::*;

/// Result of one rebase -> fast-forward merge attempt.
#[derive(Debug)]
pub(super) enum MergeAttempt {
    Merged {
        commits: Vec<String>,
    },
    Conflict {
        paths: Vec<String>,
    },
    Retry {
        detail: Option<String>,
    },
}

async fn current_head_commit(
    repo: &std::path::Path,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let output = crate::exec::run_git_checked(
        repo,
        &[
            "rev-parse".to_owned(),
            "--verify".to_owned(),
            "HEAD^{commit}".to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(output.stdout.trim().to_owned())
}

fn first_error_line(stderr: &str, stdout: &str) -> String {
    stderr
        .lines()
        .chain(stdout.lines())
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("fast-forward merge failed")
        .to_owned()
}

/// Rebase the scratch branch onto the repository's current HEAD and then
/// fast-forward merge it. A rebase conflict is left in progress so the coder
/// session can resolve it with `rebase_continue`; any other problem reports
/// `Retry` so the caller can try again (up to its attempt limit).
pub(super) async fn try_rebase_and_merge(
    handle: &AgentHandle,
    cancel: &CancellationToken,
) -> Result<MergeAttempt, BackendError> {
    let workspace = handle.workspace();
    if workspace.rebase_in_progress().await? {
        // A stale rebase cannot be safely reused; roll it back and retry.
        workspace.abort_rebase().await?;
        return Ok(MergeAttempt::Retry {
            detail: Some("aborted a stale rebase".to_owned()),
        });
    }
    if !workspace.is_clean().await? {
        return Ok(MergeAttempt::Retry {
            detail: Some(
                "commit or finish the agent work before merging its worktree".to_owned(),
            ),
        });
    }
    let repo = workspace.repo.clone();
    let target = current_head_commit(&repo, cancel).await?;
    let old_base = handle.config().base_ref;
    match workspace
        .rebase_onto(&old_base, &target, false, cancel)
        .await?
    {
        crate::agent::workspace::RebaseOutcome::Conflict { paths } => {
            Ok(MergeAttempt::Conflict { paths })
        }
        crate::agent::workspace::RebaseOutcome::Completed => {
            let commits = workspace.commits_from(&target).await?;
            let diff = workspace.diff_from(&target).await?;
            handle.apply_rebased(&target, &commits, &diff);
            let output = crate::exec::run_git(
                &repo,
                &[
                    "merge".to_owned(),
                    "--ff-only".to_owned(),
                    workspace.branch.clone(),
                ],
                cancel,
            )
            .await?;
            if output.status.success() {
                Ok(MergeAttempt::Merged { commits })
            } else {
                Ok(MergeAttempt::Retry {
                    detail: Some(first_error_line(&output.stderr, &output.stdout)),
                })
            }
        }
    }
}

/// Remove the scratch worktree, branch, and saved session after a successful
/// merge. The job keeps its merged marker only in memory so the UI can close
/// the tab when it observes the final status.
pub(super) async fn cleanup_merged(handle: &AgentHandle) {
    let _ = handle.workspace().clone().discard().await;
    sessions::delete(&handle.sessions_dir, &handle.job_id);
}

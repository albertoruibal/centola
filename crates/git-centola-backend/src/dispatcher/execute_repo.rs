use super::*;

impl Backend {
    pub(super) async fn execute_repo(
        &mut self,
        command: Command,
        cancel: &CancellationToken,
    ) -> Result<CommandResult, BackendError> {
        match command {
            Command::OpenRepo { path } => {
                let discovered = repo::discover(path, cancel).await?;
                let info = self.registry.register(discovered);
                Ok(CommandResult::RepoOpened { repo: info })
            }
            Command::InitRepo { path } => {
                let discovered = repo::init(path, cancel).await?;
                let info = self.registry.register(discovered);
                Ok(CommandResult::RepoOpened { repo: info })
            }
            Command::CloseRepo { repo } => {
                let info = self.registry.get(repo)?.clone();
                // Active agent sessions own worktrees and loops against this
                // repository, so refuse to close it until they are finished or
                // cancelled.
                let active = self.agents.active_ids_for_repo(&info.path);
                if !active.is_empty() {
                    return Err(BackendError::Conflict(format!(
                        "cannot close the repository while {} agent session(s) are still active: {}",
                        active.len(),
                        active.join(", ")
                    )));
                }
                if self.reviews.has_active_for_repo(&info.path) {
                    return Err(BackendError::Conflict(
                        "cannot close the repository while a review is still running".to_owned(),
                    ));
                }
                if self.audits.has_active_for_repo(&info.path) {
                    return Err(BackendError::Conflict(
                        "cannot close the repository while an audit is still running".to_owned(),
                    ));
                }
                self.agents.close_for_repo(&info.path);
                self.reviews.close_for_repo(&info.path);
                self.audits.close_for_repo(&info.path);
                self.registry.forget(repo);
                Ok(CommandResult::RepoClosed { repo })
            }
            Command::ListRepos => Ok(CommandResult::RepoList {
                repos: self.registry.list(),
            }),
            Command::RepoInfo { repo } => Ok(CommandResult::RepoInfo {
                repo: self.registry.get(repo)?.clone(),
            }),
            Command::Log { repo, limit } => {
                let info = self.registry.get(repo)?.clone();
                let commits = repo::log(&info.path, limit as usize, cancel).await?;
                Ok(CommandResult::Log { commits })
            }
            Command::LogPage { repo, skip, limit } => {
                let info = self.registry.get(repo)?.clone();
                let commits =
                    repo::log_page(&info.path, skip as usize, limit as usize, cancel).await?;
                let done = commits.len() < (limit as usize).max(1);
                Ok(CommandResult::LogPage {
                    commits,
                    skip,
                    done,
                })
            }
            Command::CommitDetails { repo, id } => {
                let info = self.registry.get(repo)?.clone();
                let details = repo::commit_details(&info.path, &id, cancel).await?;
                Ok(CommandResult::CommitDetails { details })
            }
            Command::ReadCommitMessage { repo, id } => {
                let info = self.registry.get(repo)?.clone();
                let message = repo::commit_message(&info.path, &id, cancel).await?;
                Ok(CommandResult::CommitMessageRead { id, message })
            }
            Command::CheckCommitMessageEdit { repo, id } => {
                let info = self.registry.get(repo)?.clone();
                let (blocker, warning) =
                    repo::check_edit_commit_message(&info.path, &id, cancel).await?;
                Ok(CommandResult::CommitMessageEditChecked {
                    id,
                    blocker,
                    warning,
                })
            }
            Command::ReadCommitFileEdit { repo, id, path } => {
                let info = self.registry.get(repo)?.clone();
                let (content, blocker, warning) =
                    repo::read_commit_file_for_edit(&info.path, &id, &path, cancel).await?;
                Ok(CommandResult::CommitFileEditLoaded {
                    id,
                    path,
                    content,
                    blocker,
                    warning,
                })
            }
            Command::Diff { repo, id, path } => {
                let info = self.registry.get(repo)?.clone();
                let patch = repo::diff(&info.path, &id, &path, cancel).await?;
                Ok(CommandResult::Diff { path, patch })
            }
            Command::WorktreeDiff {
                repo,
                path,
                old_path,
            } => {
                let info = self.registry.get(repo)?.clone();
                let patch =
                    repo::worktree_patch(&info.path, &path, old_path.as_deref(), cancel).await?;
                Ok(CommandResult::WorktreeDiff { path, patch })
            }
            Command::FileContents {
                repo,
                hash,
                path,
                old_path,
            } => {
                let info = self.registry.get(repo)?.clone();
                let contents = repo::file_contents(
                    &info.path,
                    hash.as_deref(),
                    &path,
                    old_path.as_deref(),
                    cancel,
                )
                .await?;
                Ok(CommandResult::FileContents { contents })
            }
            Command::BlameFile { repo, hash, path } => {
                let info = self.registry.get(repo)?.clone();
                let lines = repo::blame(&info.path, hash.as_deref(), &path, cancel).await?;
                Ok(CommandResult::FileBlame { path, hash, lines })
            }
            Command::Status { repo } => {
                let info = self.registry.get(repo)?.clone();
                let status = repo::status_with_stats(&info.path, cancel).await?;
                Ok(CommandResult::Status { status })
            }
            Command::Refs { repo } => {
                let info = self.registry.get(repo)?.clone();
                let refs = repo::refs(&info.path, cancel).await?;
                Ok(CommandResult::Refs { refs })
            }
            Command::Stashes { repo } => {
                let info = self.registry.get(repo)?.clone();
                let stashes = repo::stashes(&info.path, cancel).await?;
                Ok(CommandResult::Stashes { stashes })
            }
            Command::StagePaths { repo, paths } => {
                let info = self.registry.get(repo)?.clone();
                repo::stage_paths(&info.path, &paths, cancel).await?;
                Ok(CommandResult::PathsStaged { paths })
            }
            Command::UnstagePaths { repo, paths } => {
                let info = self.registry.get(repo)?.clone();
                repo::unstage_paths(&info.path, &paths, cancel).await?;
                Ok(CommandResult::PathsUnstaged { paths })
            }
            Command::RevertPaths { repo, paths } => {
                let info = self.registry.get(repo)?.clone();
                repo::revert_paths(&info.path, &paths, cancel).await?;
                Ok(CommandResult::PathsReverted { paths })
            }
            Command::AddToGitignore { repo, paths } => {
                let info = self.registry.get(repo)?.clone();
                let added = repo::add_to_gitignore(&info.path, &paths, cancel).await?;
                Ok(CommandResult::GitignoreUpdated { paths: added })
            }
            Command::Conflicts { repo } => {
                let info = self.registry.get(repo)?.clone();
                let conflicts = repo::conflicts(&info.path, cancel).await?;
                Ok(CommandResult::Conflicts { conflicts })
            }
            Command::ConflictSides { repo, path } => {
                let info = self.registry.get(repo)?.clone();
                let sides = repo::conflict_sides(&info.path, &path, cancel).await?;
                Ok(CommandResult::ConflictSides { sides })
            }
            Command::ResolveConflict {
                repo,
                path,
                content,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::resolve_conflict(&info.path, &path, &content, cancel).await?;
                Ok(CommandResult::ConflictResolved { path })
            }
            Command::ResolveConflictSide { repo, path, side } => {
                let info = self.registry.get(repo)?.clone();
                repo::resolve_conflict_side(&info.path, &path, side, cancel).await?;
                Ok(CommandResult::ConflictSideResolved { path })
            }
            _ => unreachable!("command routed to execute_repo"),
        }
    }
}

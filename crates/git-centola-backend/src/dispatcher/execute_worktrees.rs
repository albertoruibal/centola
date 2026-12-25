use super::*;

impl Backend {
    pub(super) async fn execute_worktrees(
        &mut self,
        command: Command,
        cancel: &CancellationToken,
    ) -> Result<CommandResult, BackendError> {
        match command {
            Command::Remotes { repo } => {
                let info = self.registry.get(repo)?.clone();
                let remotes = repo::remotes(&info.path, cancel).await?;
                Ok(CommandResult::Remotes { remotes })
            }
            Command::RemoteStatus { repo } => {
                let info = self.registry.get(repo)?.clone();
                let status = repo::remote_status(&info.path, cancel).await?;
                Ok(CommandResult::RemoteStatus { status })
            }
            Command::TestRemote { repo, remote } => {
                let info = self.registry.get(repo)?.clone();
                repo::test_remote(&info.path, &remote, cancel).await?;
                Ok(CommandResult::RemoteTested)
            }
            Command::AddRemote {
                repo,
                name,
                fetch_url,
                push_url,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::add_remote(&info.path, &name, &fetch_url, push_url.as_deref(), cancel)
                    .await?;
                Ok(CommandResult::RemoteAdded { name })
            }
            Command::UpdateRemote {
                repo,
                name,
                new_name,
                fetch_url,
                push_url,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::update_remote(
                    &info.path,
                    &name,
                    &new_name,
                    &fetch_url,
                    push_url.as_deref(),
                    cancel,
                )
                .await?;
                Ok(CommandResult::RemoteUpdated { name, new_name })
            }
            Command::RemoveRemote { repo, name } => {
                let info = self.registry.get(repo)?.clone();
                repo::remove_remote(&info.path, &name, cancel).await?;
                Ok(CommandResult::RemoteRemoved { name })
            }
            Command::Submodules { repo } => {
                let info = self.registry.get(repo)?.clone();
                let submodules = repo::submodules(&info.path, cancel).await?;
                Ok(CommandResult::Submodules { submodules })
            }
            Command::Worktrees { repo } => {
                let info = self.registry.get(repo)?.clone();
                let worktrees = repo::worktrees(&info.path, cancel).await?;
                Ok(CommandResult::Worktrees { worktrees })
            }
            Command::UpdateSubmodule {
                repo,
                path,
                remote,
                init,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::update_submodule(&info.path, path.as_deref(), remote, init, cancel).await?;
                Ok(CommandResult::SubmoduleUpdated { path })
            }
            Command::SyncSubmodules { repo } => {
                let info = self.registry.get(repo)?.clone();
                repo::sync_submodules(&info.path, cancel).await?;
                Ok(CommandResult::SubmodulesSynced)
            }
            Command::AddSubmodule {
                repo,
                url,
                path,
                branch,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::add_submodule(&info.path, &url, path.as_deref(), branch.as_deref(), cancel)
                    .await?;
                Ok(CommandResult::SubmoduleAdded { path })
            }
            Command::DeinitSubmodule { repo, path, force } => {
                let info = self.registry.get(repo)?.clone();
                repo::deinit_submodule(&info.path, &path, force, cancel).await?;
                Ok(CommandResult::SubmoduleDeinitialized { path })
            }
            Command::SubmoduleLog { repo, path, limit } => {
                let info = self.registry.get(repo)?.clone();
                let commits =
                    repo::submodule_log(&info.path, &path, limit as usize, cancel).await?;
                Ok(CommandResult::SubmoduleLog { path, commits })
            }
            Command::AddWorktree {
                repo,
                path,
                branch,
                create_branch,
                start_point,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::add_worktree(
                    &info.path,
                    &path,
                    &branch,
                    create_branch,
                    start_point.as_deref(),
                    cancel,
                )
                .await?;
                Ok(CommandResult::WorktreeAdded { path, branch })
            }
            Command::RemoveWorktree { repo, path, force } => {
                let info = self.registry.get(repo)?.clone();
                repo::remove_worktree(&info.path, &path, force, cancel).await?;
                Ok(CommandResult::WorktreeRemoved { path })
            }
            Command::PruneWorktrees { repo } => {
                let info = self.registry.get(repo)?.clone();
                repo::prune_worktrees(&info.path, cancel).await?;
                Ok(CommandResult::WorktreesPruned)
            }
            Command::LockWorktree { repo, path, reason } => {
                let info = self.registry.get(repo)?.clone();
                repo::lock_worktree(&info.path, &path, reason.as_deref(), cancel).await?;
                Ok(CommandResult::WorktreeLocked { path })
            }
            Command::UnlockWorktree { repo, path } => {
                let info = self.registry.get(repo)?.clone();
                repo::unlock_worktree(&info.path, &path, cancel).await?;
                Ok(CommandResult::WorktreeUnlocked { path })
            }
            Command::MoveWorktree { repo, path, to } => {
                let info = self.registry.get(repo)?.clone();
                repo::move_worktree(&info.path, &path, &to, cancel).await?;
                Ok(CommandResult::WorktreeMoved { path, to })
            }
            Command::ListDirectory {
                repo,
                worktree,
                path,
            } => {
                let root = self.resolve_worktree_root(repo, &worktree, cancel).await?;
                let entries = repo::list_directory(&root, &path)?;
                Ok(CommandResult::DirectoryListing { path, entries })
            }
            Command::CreateFile {
                repo,
                worktree,
                path,
                is_dir,
            } => {
                let root = self.resolve_worktree_root(repo, &worktree, cancel).await?;
                repo::create_entry(&root, &path, is_dir)?;
                Ok(CommandResult::FileCreated { path, is_dir })
            }
            Command::RenamePath {
                repo,
                worktree,
                path,
                new_name,
            } => {
                let root = self.resolve_worktree_root(repo, &worktree, cancel).await?;
                let to = repo::rename_entry(&root, &path, &new_name)?;
                Ok(CommandResult::PathRenamed { path, to })
            }
            Command::DeletePath {
                repo,
                worktree,
                path,
                recursive,
            } => {
                let root = self.resolve_worktree_root(repo, &worktree, cancel).await?;
                repo::delete_entry(&root, &path, recursive)?;
                Ok(CommandResult::PathDeleted { path })
            }
            _ => unreachable!("command routed to execute_worktrees"),
        }
    }

    /// Validate that `worktree` is the repository root or one of its linked
    /// worktrees, returning the canonical directory to operate in.
    async fn resolve_worktree_root(
        &self,
        repo: git_centola_types::RepoId,
        worktree: &Path,
        cancel: &CancellationToken,
    ) -> Result<std::path::PathBuf, BackendError> {
        let info = self.registry.get(repo)?.clone();
        let canonical = std::fs::canonicalize(worktree)?;
        let repo_root = std::fs::canonicalize(&info.path)?;
        if canonical == repo_root {
            return Ok(canonical);
        }
        let worktrees = repo::worktrees(&info.path, cancel).await?;
        let known = worktrees.iter().any(|entry| {
            std::fs::canonicalize(&entry.path)
                .map(|path| path == canonical)
                .unwrap_or(false)
        });
        if !known {
            return Err(BackendError::InvalidInput(format!(
                "{} is not a worktree of this repository",
                worktree.display()
            )));
        }
        Ok(canonical)
    }
}

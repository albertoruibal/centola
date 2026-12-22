use super::*;

impl Backend {
    pub(super) async fn execute_history(
        &mut self,
        command: Command,
        cancel: &CancellationToken,
    ) -> Result<CommandResult, BackendError> {
        match command {
            Command::Commit { repo, message, all } => {
                let info = self.registry.get(repo)?.clone();
                let id = repo::commit(&info.path, &message, all, cancel).await?;
                Ok(CommandResult::CommitCreated { id })
            }
            Command::Push {
                repo,
                remote,
                branch,
                set_upstream,
                force_with_lease,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::push(
                    &info.path,
                    &remote,
                    &branch,
                    set_upstream,
                    force_with_lease,
                    cancel,
                )
                .await?;
                Ok(CommandResult::PushCompleted)
            }
            Command::Pull {
                repo,
                remote,
                branch,
            } => {
                let info = self.registry.get(repo)?.clone();
                let outcome = repo::pull(&info.path, &remote, &branch, cancel).await?;
                Ok(CommandResult::PullCompleted {
                    auto_stashed: outcome.auto_stashed,
                    reapply_warning: outcome.reapply_warning,
                })
            }
            Command::Fetch { repo } => {
                let info = self.registry.get(repo)?.clone();
                repo::fetch_all(&info.path, cancel).await?;
                Ok(CommandResult::FetchCompleted)
            }
            Command::CreateBranch {
                repo,
                name,
                start_point,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::create_branch(&info.path, &name, start_point.as_deref(), cancel).await?;
                Ok(CommandResult::BranchCreated { name })
            }
            Command::CheckoutBranch {
                repo,
                name,
                remote,
                update,
            } => {
                let info = self.registry.get(repo)?.clone();
                let outcome =
                    repo::checkout_branch(&info.path, &name, remote, update, cancel).await?;
                Ok(CommandResult::BranchCheckedOut {
                    branch: name,
                    auto_stashed: outcome.auto_stashed,
                    reapply_warning: outcome.reapply_warning,
                })
            }
            Command::FastForwardBranch { repo, name, target } => {
                let info = self.registry.get(repo)?.clone();
                let updated = repo::fast_forward_branch(&info.path, &name, &target, cancel).await?;
                Ok(CommandResult::BranchFastForwarded {
                    branch: name,
                    target,
                    updated,
                })
            }
            Command::RenameBranch {
                repo,
                name,
                new_name,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::rename_branch(&info.path, &name, &new_name, cancel).await?;
                Ok(CommandResult::BranchRenamed { name, new_name })
            }
            Command::RenameRemoteBranch {
                repo,
                remote,
                name,
                new_name,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::rename_remote_branch(&info.path, &remote, &name, &new_name, cancel).await?;
                Ok(CommandResult::RemoteBranchRenamed {
                    remote,
                    name,
                    new_name,
                })
            }
            Command::CreateTag { repo, name, target } => {
                let info = self.registry.get(repo)?.clone();
                repo::create_tag(&info.path, &name, target.as_deref(), cancel).await?;
                Ok(CommandResult::TagCreated { name })
            }
            Command::DeleteTag { repo, name } => {
                let info = self.registry.get(repo)?.clone();
                repo::delete_tag(&info.path, &name, cancel).await?;
                Ok(CommandResult::TagDeleted { name })
            }
            Command::StashPush {
                repo,
                message,
                include_untracked,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::stash_push(&info.path, &message, include_untracked, cancel).await?;
                Ok(CommandResult::StashCreated)
            }
            Command::StashApply { repo, selector } => {
                let info = self.registry.get(repo)?.clone();
                repo::stash_apply(&info.path, &selector, cancel).await?;
                Ok(CommandResult::StashApplied { selector })
            }
            Command::StashPop { repo, selector } => {
                let info = self.registry.get(repo)?.clone();
                repo::stash_pop(&info.path, &selector, cancel).await?;
                Ok(CommandResult::StashPopped { selector })
            }
            Command::StashDrop { repo, selector } => {
                let info = self.registry.get(repo)?.clone();
                repo::stash_drop(&info.path, &selector, cancel).await?;
                Ok(CommandResult::StashDropped { selector })
            }
            Command::MergeBranch {
                repo,
                branch,
                no_ff,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::merge_branch(&info.path, &branch, no_ff, cancel).await?;
                Ok(CommandResult::MergeCompleted { branch })
            }
            Command::Rebase { repo, upstream } => {
                let info = self.registry.get(repo)?.clone();
                repo::rebase(&info.path, &upstream, cancel).await?;
                Ok(CommandResult::RebaseStarted { upstream })
            }
            Command::RebasePlan { repo, onto } => {
                let info = self.registry.get(repo)?.clone();
                let plan = repo::load_rebase_plan(&info.path, &onto, cancel).await?;
                Ok(CommandResult::RebasePlan { plan })
            }
            Command::ExecuteRebase { repo, onto, items } => {
                let info = self.registry.get(repo)?.clone();
                let output = repo::execute_rebase(&info.path, &onto, &items, cancel).await?;
                Ok(CommandResult::RebaseExecuted { output })
            }
            Command::EditCommitMessage { repo, id, message } => {
                let info = self.registry.get(repo)?.clone();
                let id = repo::edit_commit_message(&info.path, &id, &message, cancel).await?;
                Ok(CommandResult::CommitMessageEdited { id })
            }
            Command::EditCommitFile {
                repo,
                id,
                path,
                content,
            } => {
                let info = self.registry.get(repo)?.clone();
                let id = repo::edit_commit_file(&info.path, &id, &path, &content, cancel).await?;
                Ok(CommandResult::CommitFileEdited { id })
            }
            Command::ContinueOperation { repo } => {
                let info = self.registry.get(repo)?.clone();
                let operation = repo::continue_operation(&info.path, cancel).await?;
                Ok(CommandResult::OperationContinued { operation })
            }
            Command::SkipOperation { repo } => {
                let info = self.registry.get(repo)?.clone();
                let operation = repo::skip_operation(&info.path, cancel).await?;
                Ok(CommandResult::OperationSkipped { operation })
            }
            Command::DeleteBranch {
                repo,
                name,
                force,
                remote,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::delete_branch(&info.path, &name, force, remote, cancel).await?;
                Ok(CommandResult::BranchDeleted { name })
            }
            Command::Reset { repo, target, mode } => {
                let info = self.registry.get(repo)?.clone();
                repo::reset(&info.path, &target, mode, cancel).await?;
                Ok(CommandResult::ResetCompleted { target, mode })
            }
            Command::CherryPick {
                repo,
                id,
                mainline,
                record,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::cherry_pick(&info.path, &id, mainline, record, cancel).await?;
                Ok(CommandResult::CherryPickCompleted { id })
            }
            Command::Revert { repo, id, mainline } => {
                let info = self.registry.get(repo)?.clone();
                repo::revert(&info.path, &id, mainline, cancel).await?;
                Ok(CommandResult::RevertCompleted { id })
            }
            Command::AbortOperation { repo } => {
                let info = self.registry.get(repo)?.clone();
                let operation = repo::abort_operation(&info.path, cancel).await?;
                Ok(CommandResult::OperationAborted { operation })
            }
            Command::ReadFile { repo, path } => {
                let info = self.registry.get(repo)?.clone();
                let content = repo::read_working_file(&info.path, &path)?;
                Ok(CommandResult::FileContent { path, content })
            }
            Command::WriteFile {
                repo,
                path,
                content,
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::write_working_file(&info.path, &path, &content)?;
                Ok(CommandResult::FileSaved { path })
            }
            _ => unreachable!("command routed to execute_history"),
        }
    }
}

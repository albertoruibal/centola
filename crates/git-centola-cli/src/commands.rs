use super::*;

pub(super) async fn run(
    backend: &mut Backend,
    invocation: Invocation,
    cancel: &CancellationToken,
) -> Result<CommandResult, Box<dyn Error>> {
    let Some(path) = invocation.path else {
        let command = match invocation.action {
            Action::Exec { commands } => {
                let mut last = None;
                for envelope in commands {
                    last = Some(backend.execute(envelope.command, cancel).await?);
                }
                return last.ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "exec requires at least one command",
                    )
                    .into()
                });
            }
            Action::Activity => Command::Activity,
            Action::Settings => Command::GetSettings,
            Action::UpdateSettings { patch } => Command::UpdateSettings { patch },
            Action::ListAiModels { provider_id } => Command::ListAiModels { provider_id },
            Action::TestAi { provider_id } => Command::TestAi { provider_id },
            Action::ListSandboxContainers => Command::ListSandboxContainers,
            Action::StopSandboxContainers { remove } => Command::StopSandboxContainers { remove },
            Action::ReadSession { id } => Command::ReadSession { repo: None, id },
            Action::DeleteSession { id } => Command::DeleteSession { repo: None, id },
            _ => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "this command requires a repository path",
                )
                .into());
            }
        };
        return Ok(backend.execute(command, cancel).await?);
    };

    let opened = backend.execute(Command::OpenRepo { path }, cancel).await?;
    let CommandResult::RepoOpened { repo } = &opened else {
        return Err(std::io::Error::other("backend did not return the opened repo").into());
    };
    let repo = repo.clone();

    let command = match invocation.action {
        Action::ListSandboxContainers => Command::ListSandboxContainers,
        Action::StopSandboxContainers { remove } => Command::StopSandboxContainers { remove },
        Action::Open => return Ok(opened),
        Action::Status => Command::Status { repo: repo.id },
        Action::Log { limit } => Command::Log {
            repo: repo.id,
            limit: limit.min(u32::MAX as usize) as u32,
        },
        Action::CommitDetails { id } => Command::CommitDetails { repo: repo.id, id },
        Action::Diff { id, path } => Command::Diff {
            repo: repo.id,
            id,
            path,
        },
        Action::Refs => Command::Refs { repo: repo.id },
        Action::Stashes => Command::Stashes { repo: repo.id },
        Action::Stage { paths } => Command::StagePaths {
            repo: repo.id,
            paths,
        },
        Action::Unstage { paths } => Command::UnstagePaths {
            repo: repo.id,
            paths,
        },
        Action::Ignore { paths } => Command::AddToGitignore {
            repo: repo.id,
            paths,
        },
        Action::Conflicts => Command::Conflicts { repo: repo.id },
        Action::ConflictSides { path } => Command::ConflictSides {
            repo: repo.id,
            path,
        },
        Action::ResolveConflict { path, content } => Command::ResolveConflict {
            repo: repo.id,
            path,
            content,
        },
        Action::Remotes => Command::Remotes { repo: repo.id },
        Action::Submodules => Command::Submodules { repo: repo.id },
        Action::Worktrees => Command::Worktrees { repo: repo.id },
        Action::UpdateSubmodule { path } => Command::UpdateSubmodule {
            repo: repo.id,
            path,
            remote: false,
            init: true,
        },
        Action::SubmoduleLog { path, limit } => Command::SubmoduleLog {
            repo: repo.id,
            path,
            limit: limit.min(u32::MAX as usize) as u32,
        },
        Action::AddWorktree {
            path,
            branch,
            create_branch,
        } => Command::AddWorktree {
            repo: repo.id,
            path,
            branch,
            create_branch,
            start_point: None,
        },
        Action::RemoveWorktree { path, force } => Command::RemoveWorktree {
            repo: repo.id,
            path,
            force,
        },
        Action::PruneWorktrees => Command::PruneWorktrees { repo: repo.id },
        Action::Commit { message, all } => Command::Commit {
            repo: repo.id,
            message,
            all,
        },
        Action::Push {
            remote,
            branch,
            set_upstream,
            force_with_lease,
        } => Command::Push {
            repo: repo.id,
            remote,
            branch: resolve_branch(branch, repo.id, backend, cancel).await?,
            set_upstream,
            force_with_lease,
        },
        Action::Pull { remote, branch } => Command::Pull {
            repo: repo.id,
            remote,
            branch: resolve_branch(branch, repo.id, backend, cancel).await?,
        },
        Action::CreateBranch { name, start_point } => Command::CreateBranch {
            repo: repo.id,
            name,
            start_point,
        },
        Action::CheckoutBranch { name } => Command::CheckoutBranch {
            repo: repo.id,
            name,
            remote: false,
            update: false,
        },
        Action::RenameBranch { name, new_name } => Command::RenameBranch {
            repo: repo.id,
            name,
            new_name,
        },
        Action::RenameRemoteBranch {
            remote,
            name,
            new_name,
        } => Command::RenameRemoteBranch {
            repo: repo.id,
            remote,
            name,
            new_name,
        },
        Action::CreateTag { name, target } => Command::CreateTag {
            repo: repo.id,
            name,
            target,
        },
        Action::StashPush {
            message,
            include_untracked,
        } => Command::StashPush {
            repo: repo.id,
            message,
            include_untracked,
        },
        Action::StashApply { selector } => Command::StashApply {
            repo: repo.id,
            selector,
        },
        Action::StashPop { selector } => Command::StashPop {
            repo: repo.id,
            selector,
        },
        Action::StashDrop { selector } => Command::StashDrop {
            repo: repo.id,
            selector,
        },
        Action::MergeBranch { branch, no_ff } => Command::MergeBranch {
            repo: repo.id,
            branch,
            no_ff,
        },
        Action::Rebase { upstream } => Command::Rebase {
            repo: repo.id,
            upstream,
        },
        Action::ContinueOperation => Command::ContinueOperation { repo: repo.id },
        Action::SkipOperation => Command::SkipOperation { repo: repo.id },
        Action::DeleteBranch { name, force } => Command::DeleteBranch {
            repo: repo.id,
            name,
            force,
            remote: false,
        },
        Action::Reset { target, mode } => Command::Reset {
            repo: repo.id,
            target,
            mode,
        },
        Action::CherryPick { id } => Command::CherryPick {
            repo: repo.id,
            id,
            mainline: None,
            record: false,
        },
        Action::Revert { id } => Command::Revert {
            repo: repo.id,
            id,
            mainline: None,
        },
        Action::AbortOperation => Command::AbortOperation { repo: repo.id },
        Action::ReadFile { path } => Command::ReadFile {
            repo: repo.id,
            path,
        },
        Action::WriteFile { path, content } => Command::WriteFile {
            repo: repo.id,
            path,
            content,
        },
        Action::Settings => Command::GetSettings,
        Action::UpdateSettings { patch } => Command::UpdateSettings { patch },
        Action::ResolveForge => Command::ResolveForge { repo: repo.id },
        Action::ListAiModels { provider_id } => Command::ListAiModels { provider_id },
        Action::TestAi { provider_id } => Command::TestAi { provider_id },
        Action::ListSessions => Command::ListSessions { repo: repo.id },
        Action::SaveSession { session } => Command::SaveSession {
            repo: repo.id,
            session,
        },
        Action::ReadSession { id } => Command::ReadSession {
            repo: Some(repo.id),
            id,
        },
        Action::DeleteSession { id } => Command::DeleteSession {
            repo: Some(repo.id),
            id,
        },
        Action::Activity => Command::Activity,
        Action::Exec { .. } => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "exec does not take a repository path",
            )
            .into());
        }
    };

    Ok(backend.execute(command, cancel).await?)
}

use super::*;

pub(super) enum Action {
    Open,
    Status,
    Log {
        limit: usize,
    },
    CommitDetails {
        id: String,
    },
    Diff {
        id: String,
        path: String,
    },
    Refs,
    Stashes,
    Stage {
        paths: Vec<String>,
    },
    Unstage {
        paths: Vec<String>,
    },
    Ignore {
        paths: Vec<String>,
    },
    Conflicts,
    ConflictSides {
        path: String,
    },
    ResolveConflict {
        path: String,
        content: String,
    },
    Remotes,
    Submodules,
    Worktrees,
    UpdateSubmodule {
        path: Option<String>,
    },
    SubmoduleLog {
        path: String,
        limit: usize,
    },
    AddWorktree {
        path: PathBuf,
        branch: String,
        create_branch: bool,
    },
    RemoveWorktree {
        path: PathBuf,
        force: bool,
    },
    PruneWorktrees,
    Commit {
        message: String,
        all: bool,
    },
    Push {
        remote: String,
        branch: Option<String>,
        set_upstream: bool,
        force_with_lease: bool,
    },
    Pull {
        remote: String,
        branch: Option<String>,
    },
    CreateBranch {
        name: String,
        start_point: Option<String>,
    },
    CheckoutBranch {
        name: String,
    },
    RenameBranch {
        name: String,
        new_name: String,
    },
    RenameRemoteBranch {
        remote: String,
        name: String,
        new_name: String,
    },
    CreateTag {
        name: String,
        target: Option<String>,
    },
    StashPush {
        message: String,
        include_untracked: bool,
    },
    StashApply {
        selector: String,
    },
    StashPop {
        selector: String,
    },
    StashDrop {
        selector: String,
    },
    MergeBranch {
        branch: String,
        no_ff: bool,
    },
    Rebase {
        upstream: String,
    },
    ContinueOperation,
    SkipOperation,
    DeleteBranch {
        name: String,
        force: bool,
    },
    Reset {
        target: String,
        mode: ResetMode,
    },
    CherryPick {
        id: String,
    },
    Revert {
        id: String,
    },
    AbortOperation,
    ReadFile {
        path: String,
    },
    WriteFile {
        path: String,
        content: String,
    },
    Settings,
    UpdateSettings {
        patch: Box<SettingsPatch>,
    },
    ResolveForge,
    ListAiModels {
        provider_id: Option<String>,
    },
    TestAi {
        provider_id: Option<String>,
    },
    ListSandboxContainers,
    StopSandboxContainers {
        remove: bool,
    },
    ListSessions,
    ReadSession {
        id: String,
    },
    SaveSession {
        session: StoredSession,
    },
    DeleteSession {
        id: String,
    },
    Activity,
    Exec {
        commands: Vec<CommandEnvelope>,
    },
}

pub(super) struct Invocation {
    pub(super) path: Option<PathBuf>,
    pub(super) action: Action,
}

pub(super) async fn resolve_branch(
    branch: Option<String>,
    repo: RepoId,
    backend: &mut Backend,
    cancel: &CancellationToken,
) -> Result<String, Box<dyn Error>> {
    if let Some(branch) = branch {
        return Ok(branch);
    }
    let info = backend.execute(Command::RepoInfo { repo }, cancel).await?;
    let CommandResult::RepoInfo { repo } = info else {
        return Err(std::io::Error::other("backend did not return repo info").into());
    };
    let branch = git_centola_backend::repo::current_branch(&repo.path, cancel).await?;
    branch.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "repository is in detached HEAD state; specify a branch explicitly",
        )
        .into()
    })
}

pub(super) fn parse_invocation(
    action: &str,
    args: &mut impl Iterator<Item = String>,
) -> Result<Invocation, Box<dyn Error>> {
    if action == "activity" {
        return Ok(Invocation {
            path: None,
            action: Action::Activity,
        });
    }
    if action == "settings" {
        return Ok(Invocation {
            path: None,
            action: Action::Settings,
        });
    }
    if action == "update-settings" {
        let raw = required_arg(args, "update-settings requires a JSON patch")?;
        let raw = if raw == "-" {
            let mut input = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut input)?;
            input
        } else {
            raw
        };
        return Ok(Invocation {
            path: None,
            action: Action::UpdateSettings {
                patch: Box::new(serde_json::from_str(&raw)?),
            },
        });
    }
    if action == "ai-models" {
        return Ok(Invocation {
            path: None,
            action: Action::ListAiModels {
                provider_id: args.next(),
            },
        });
    }
    if action == "test-ai" {
        return Ok(Invocation {
            path: None,
            action: Action::TestAi {
                provider_id: args.next(),
            },
        });
    }
    if action == "list-sandbox-containers" {
        return Ok(Invocation {
            path: None,
            action: Action::ListSandboxContainers,
        });
    }
    if action == "stop-sandbox-containers" {
        return Ok(Invocation {
            path: None,
            action: Action::StopSandboxContainers {
                remove: args.any(|arg| arg == "--remove" || arg == "-r"),
            },
        });
    }
    if action == "session" {
        return Ok(Invocation {
            path: None,
            action: Action::ReadSession {
                id: required_arg(args, "session requires an id")?,
            },
        });
    }
    if action == "delete-session" {
        return Ok(Invocation {
            path: None,
            action: Action::DeleteSession {
                id: required_arg(args, "delete-session requires an id")?,
            },
        });
    }
    if action == "exec" {
        let raw = required_arg(args, "exec requires a JSON command")?;
        let raw = if raw == "-" {
            let mut input = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut input)?;
            input
        } else {
            raw
        };
        let value: serde_json::Value = serde_json::from_str(&raw)?;
        let commands = if value.is_array() {
            serde_json::from_value::<Vec<CommandEnvelope>>(value)?
        } else {
            vec![CommandEnvelope::new(
                RequestId(0),
                serde_json::from_value(value)?,
            )]
        };
        return Ok(Invocation {
            path: None,
            action: Action::Exec { commands },
        });
    }

    let path = PathBuf::from(args.next().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{action} requires a repository path"),
        )
    })?);

    let action = match action {
        "open" => Action::Open,
        "status" => Action::Status,
        "log" => {
            let limit = args
                .next()
                .map(|value| value.parse::<usize>())
                .transpose()?
                .unwrap_or(50);
            Action::Log { limit }
        }
        "show" => Action::CommitDetails {
            id: args.next().ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "show requires a commit id",
                )
            })?,
        },
        "diff" => Action::Diff {
            id: args.next().ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "diff requires a commit id",
                )
            })?,
            path: args.next().ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "diff requires a file path",
                )
            })?,
        },
        "refs" => Action::Refs,
        "stashes" => Action::Stashes,
        "stage" => Action::Stage {
            paths: required_paths(args, "stage requires at least one path")?,
        },
        "unstage" => Action::Unstage {
            paths: required_paths(args, "unstage requires at least one path")?,
        },
        "ignore" => Action::Ignore {
            paths: required_paths(args, "ignore requires at least one path")?,
        },
        "conflicts" => Action::Conflicts,
        "conflict-sides" => Action::ConflictSides {
            path: required_arg(args, "conflict-sides requires a path")?,
        },
        "resolve-conflict" => {
            let path = required_arg(args, "resolve-conflict requires a path")?;
            Action::ResolveConflict {
                path,
                content: args.collect::<Vec<String>>().join(" "),
            }
        }
        "remotes" => Action::Remotes,
        "submodules" => Action::Submodules,
        "worktrees" => Action::Worktrees,
        "submodule-update" => Action::UpdateSubmodule { path: args.next() },
        "submodule-log" => Action::SubmoduleLog {
            path: required_arg(args, "submodule-log requires a path")?,
            limit: args
                .next()
                .map(|value| value.parse::<usize>())
                .transpose()?
                .unwrap_or(50),
        },
        "worktree-add" => {
            let path = PathBuf::from(required_arg(args, "worktree-add requires a worktree path")?);
            let branch = required_arg(args, "worktree-add requires a branch")?;
            Action::AddWorktree {
                path,
                branch,
                create_branch: args.any(|arg| arg == "--create-branch" || arg == "-b"),
            }
        }
        "worktree-remove" => {
            let path = PathBuf::from(required_arg(
                args,
                "worktree-remove requires a worktree path",
            )?);
            Action::RemoveWorktree {
                path,
                force: args.any(|arg| arg == "--force" || arg == "-f"),
            }
        }
        "worktree-prune" => Action::PruneWorktrees,
        "forge" => Action::ResolveForge,
        "sessions" => Action::ListSessions,
        "save-session" => Action::SaveSession {
            session: serde_json::from_str(&required_arg(
                args,
                "save-session requires a JSON session",
            )?)?,
        },
        "commit" => parse_commit(args)?,
        "push" => parse_push(args)?,
        "pull" => parse_pull(args)?,
        "branch" => Action::CreateBranch {
            name: required_arg(args, "branch requires a name")?,
            start_point: args.next(),
        },
        "checkout" => Action::CheckoutBranch {
            name: required_arg(args, "checkout requires a branch name")?,
        },
        "rename-branch" => Action::RenameBranch {
            name: required_arg(args, "rename-branch requires a name")?,
            new_name: required_arg(args, "rename-branch requires a new name")?,
        },
        "rename-remote-branch" => Action::RenameRemoteBranch {
            remote: required_arg(args, "rename-remote-branch requires a remote")?,
            name: required_arg(args, "rename-remote-branch requires a name")?,
            new_name: required_arg(args, "rename-remote-branch requires a new name")?,
        },
        "tag" => Action::CreateTag {
            name: required_arg(args, "tag requires a name")?,
            target: args.next(),
        },
        "stash" => parse_stash(args)?,
        "stash-apply" => Action::StashApply {
            selector: args.next().unwrap_or_else(|| "stash@{0}".to_owned()),
        },
        "stash-pop" => Action::StashPop {
            selector: args.next().unwrap_or_else(|| "stash@{0}".to_owned()),
        },
        "stash-drop" => Action::StashDrop {
            selector: args.next().unwrap_or_else(|| "stash@{0}".to_owned()),
        },
        "merge" => {
            let branch = required_arg(args, "merge requires a branch name")?;
            Action::MergeBranch {
                branch,
                no_ff: args.any(|arg| arg == "--no-ff"),
            }
        }
        "rebase" => Action::Rebase {
            upstream: required_arg(args, "rebase requires an upstream")?,
        },
        "continue" => Action::ContinueOperation,
        "skip" => Action::SkipOperation,
        "delete-branch" => {
            let name = required_arg(args, "delete-branch requires a name")?;
            Action::DeleteBranch {
                name,
                force: args.any(|arg| arg == "--force" || arg == "-D"),
            }
        }
        "reset" => {
            let target = required_arg(args, "reset requires a target")?;
            Action::Reset {
                target,
                mode: parse_reset_mode(args.next())?,
            }
        }
        "cherry-pick" => Action::CherryPick {
            id: required_arg(args, "cherry-pick requires a commit id")?,
        },
        "revert" => Action::Revert {
            id: required_arg(args, "revert requires a commit id")?,
        },
        "abort" => Action::AbortOperation,
        "read-file" => Action::ReadFile {
            path: required_arg(args, "read-file requires a path")?,
        },
        "write-file" => {
            let path = required_arg(args, "write-file requires a path")?;
            Action::WriteFile {
                path,
                content: args.collect::<Vec<String>>().join(" "),
            }
        }
        other => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("unknown command: {other}"),
            )
            .into());
        }
    };

    Ok(Invocation {
        path: Some(path),
        action,
    })
}

pub(super) fn required_arg(
    args: &mut impl Iterator<Item = String>,
    message: &str,
) -> Result<String, Box<dyn Error>> {
    args.next()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, message).into())
}

pub(super) fn required_paths(
    args: &mut impl Iterator<Item = String>,
    message: &str,
) -> Result<Vec<String>, Box<dyn Error>> {
    let paths: Vec<String> = args.collect();
    if paths.is_empty() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, message).into());
    }
    if let Some(flag) = paths.iter().find(|path| path.starts_with('-')) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("unknown flag: {flag}"),
        )
        .into());
    }
    Ok(paths)
}

pub(super) fn parse_reset_mode(mode: Option<String>) -> Result<ResetMode, Box<dyn Error>> {
    match mode.as_deref().unwrap_or("mixed") {
        "soft" | "--soft" => Ok(ResetMode::Soft),
        "mixed" | "--mixed" => Ok(ResetMode::Mixed),
        "hard" | "--hard" => Ok(ResetMode::Hard),
        other => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("unknown reset mode: {other}"),
        )
        .into()),
    }
}

pub(super) fn parse_stash(
    args: &mut impl Iterator<Item = String>,
) -> Result<Action, Box<dyn Error>> {
    let mut message = String::new();
    let mut include_untracked = false;
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-m" | "--message" => {
                message = args.next().ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "stash requires -m <message>",
                    )
                })?;
            }
            "--include-untracked" | "-u" => include_untracked = true,
            other => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("unknown stash argument: {other}"),
                )
                .into());
            }
        }
    }
    Ok(Action::StashPush {
        message,
        include_untracked,
    })
}

pub(super) fn parse_commit(
    args: &mut impl Iterator<Item = String>,
) -> Result<Action, Box<dyn Error>> {
    let mut message = None;
    let mut all = false;
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-m" | "--message" => {
                message = Some(args.next().ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "commit requires -m <message>",
                    )
                })?);
            }
            "--all" | "-a" => all = true,
            other => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("unknown commit argument: {other}"),
                )
                .into());
            }
        }
    }

    let message = message.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "commit requires -m <message>",
        )
    })?;
    Ok(Action::Commit { message, all })
}

pub(super) fn parse_push(
    args: &mut impl Iterator<Item = String>,
) -> Result<Action, Box<dyn Error>> {
    let mut remote = None;
    let mut branch = None;
    let mut set_upstream = false;
    let mut force_with_lease = false;
    for arg in args {
        if arg == "--set-upstream" || arg == "-u" {
            set_upstream = true;
        } else if arg == "--force-with-lease" {
            force_with_lease = true;
        } else if remote.is_none() {
            remote = Some(arg);
        } else if branch.is_none() {
            branch = Some(arg);
        } else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "push accepts only a remote and a branch",
            )
            .into());
        }
    }
    Ok(Action::Push {
        remote: remote.unwrap_or_else(|| "origin".to_owned()),
        branch,
        set_upstream,
        force_with_lease,
    })
}

pub(super) fn parse_pull(
    args: &mut impl Iterator<Item = String>,
) -> Result<Action, Box<dyn Error>> {
    let mut remote = None;
    let mut branch = None;
    for arg in args {
        if remote.is_none() {
            remote = Some(arg);
        } else if branch.is_none() {
            branch = Some(arg);
        } else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "pull accepts only a remote and a branch",
            )
            .into());
        }
    }
    Ok(Action::Pull {
        remote: remote.unwrap_or_else(|| "origin".to_owned()),
        branch,
    })
}

use std::error::Error;
use std::io::Write;
use std::path::PathBuf;

use git_centola_backend::{AppPaths, Backend, run_dispatcher};
use git_centola_types::{
    Command, CommandEnvelope, CommandKind, CommandResult, ErrorPayload, Event, RepoId, RequestId,
    ResetMode, SettingsPatch, StoredSession,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

enum Action {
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

struct Invocation {
    path: Option<PathBuf>,
    action: Action,
}

#[tokio::main]
async fn main() {
    if let Err(error) = run_cli().await {
        if let Some(io) = error.downcast_ref::<std::io::Error>()
            && io.kind() == std::io::ErrorKind::BrokenPipe
        {
            return;
        }
        eprintln!("{error}");
        let usage = error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::InvalidInput)
            || error.to_string().starts_with("invalid input:");
        std::process::exit(if usage { 2 } else { 1 });
    }
}

async fn run_cli() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let Some(action) = args.next() else {
        print_help();
        return Ok(());
    };

    if matches!(action.as_str(), "help" | "-h" | "--help") {
        print_help();
        return Ok(());
    }

    if action == "serve" {
        return serve().await;
    }

    let invocation = parse_invocation(&action, &mut args)?;
    let mut backend = Backend::new(AppPaths::discover()?)?;
    let cancel = CancellationToken::new();
    let result = run(&mut backend, invocation, &cancel).await?;
    let line = serde_json::to_string_pretty(&result)?;
    let mut stdout = std::io::stdout().lock();
    match writeln!(stdout, "{line}") {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(error.into()),
    }
}

async fn run(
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

const MAX_PROTOCOL_LINE: usize = 10 * 1024 * 1024;

async fn serve() -> Result<(), Box<dyn Error>> {
    let backend = Backend::new(AppPaths::discover()?)?;
    let cancel = CancellationToken::new();
    let (commands, command_rx) = mpsc::channel(64);
    let (event_tx, mut event_rx) = mpsc::channel(128);
    let protocol_events = event_tx.clone();

    let dispatcher = tokio::spawn(run_dispatcher(backend, command_rx, event_tx, cancel));

    let writer = tokio::spawn(async move {
        let mut output = BufWriter::new(tokio::io::stdout());
        while let Some(event) = event_rx.recv().await {
            let shutdown = matches!(&event, Event::ShutdownRequested);
            let line = serde_json::to_string(&event).map_err(std::io::Error::other)?;
            output.write_all(line.as_bytes()).await?;
            output.write_all(b"\n").await?;
            output.flush().await?;
            if shutdown {
                break;
            }
        }
        Ok::<(), std::io::Error>(())
    });

    let mut lines = BufReader::new(tokio::io::stdin());
    loop {
        let Some(line) = read_capped_line(&mut lines, MAX_PROTOCOL_LINE).await? else {
            break;
        };
        let line = match line {
            Ok(line) => line,
            Err(()) => {
                let message = format!(
                    "protocol error: command line exceeds {MAX_PROTOCOL_LINE} bytes or is not valid UTF-8"
                );
                let _ = protocol_events.send(protocol_error(message)).await;
                continue;
            }
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let envelope = match serde_json::from_str::<CommandEnvelope>(line) {
            Ok(envelope) => envelope,
            Err(error) => {
                if is_bare_shutdown(line) {
                    CommandEnvelope::new(RequestId(0), Command::Shutdown)
                } else {
                    let message = format!("protocol error: malformed command line: {error}");
                    let _ = protocol_events.send(protocol_error(message)).await;
                    continue;
                }
            }
        };
        let shutdown = matches!(&envelope.command, Command::Shutdown);
        commands
            .send(envelope)
            .await
            .map_err(|_| std::io::Error::other("dispatcher stopped accepting commands"))?;
        if shutdown {
            break;
        }
    }
    drop(commands);

    dispatcher.await?;
    writer.await??;
    Ok(())
}

fn protocol_error(message: String) -> Event {
    Event::CommandFailed {
        request_id: RequestId(0),
        command: CommandKind::Activity,
        error: ErrorPayload::new("protocol_error", message.clone(), message),
    }
}

fn is_bare_shutdown(line: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(line)
        .ok()
        .and_then(|value| {
            value
                .get("type")
                .and_then(|kind| kind.as_str())
                .map(str::to_owned)
        })
        .is_some_and(|kind| kind == "shutdown")
}

async fn read_capped_line<R>(
    reader: &mut R,
    max: usize,
) -> std::io::Result<Option<Result<String, ()>>>
where
    R: tokio::io::AsyncBufRead + Unpin,
{
    let mut buffer = Vec::new();
    let mut too_long = false;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            if buffer.is_empty() && !too_long {
                return Ok(None);
            }
            break;
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let content_end = newline.unwrap_or(available.len());
        let consumed = newline
            .map(|position| position + 1)
            .unwrap_or(available.len());
        if !too_long {
            if buffer.len() + content_end > max {
                too_long = true;
                buffer.clear();
            } else {
                buffer.extend_from_slice(&available[..content_end]);
            }
        }
        reader.consume(consumed);
        if newline.is_some() {
            break;
        }
    }
    if too_long {
        return Ok(Some(Err(())));
    }
    Ok(Some(String::from_utf8(buffer).map_err(|_| ())))
}

async fn resolve_branch(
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

fn parse_invocation(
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

fn required_arg(
    args: &mut impl Iterator<Item = String>,
    message: &str,
) -> Result<String, Box<dyn Error>> {
    args.next()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, message).into())
}

fn required_paths(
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

fn parse_reset_mode(mode: Option<String>) -> Result<ResetMode, Box<dyn Error>> {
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

fn parse_stash(args: &mut impl Iterator<Item = String>) -> Result<Action, Box<dyn Error>> {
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

fn parse_commit(args: &mut impl Iterator<Item = String>) -> Result<Action, Box<dyn Error>> {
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

fn parse_push(args: &mut impl Iterator<Item = String>) -> Result<Action, Box<dyn Error>> {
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

fn parse_pull(args: &mut impl Iterator<Item = String>) -> Result<Action, Box<dyn Error>> {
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

fn print_help() {
    println!(
        "centola-cli <command>\n\n\
         Commands:\n\
           open <path>\n\
           status <path>\n\
           log <path> [limit]\n\
           show <path> <commit>\n\
           diff <path> <commit> <file>\n\
           refs <path>\n\
           stashes <path>\n\
           stage <path> <file>...\n\
           unstage <path> <file>...\n\
           conflicts <path>\n\
           conflict-sides <path> <file>\n\
           resolve-conflict <path> <file> <content>\n\
           remotes <path>\n\
           submodules <path>\n\
           worktrees <path>\n\
           submodule-update <path> [submodule]\n\
           submodule-log <path> <submodule> [limit]\n\
           worktree-add <path> <worktree> <branch> [--create-branch]\n\
           worktree-remove <path> <worktree> [--force]\n\
           worktree-prune <path>\n\
           forge <path>\n\
           commit <path> -m <message> [--all]\n\
           push <path> [remote] [branch] [--set-upstream] [--force-with-lease]\n\
           pull <path> [remote] [branch]\n\
           branch <path> <name> [start]\n\
           checkout <path> <name>\n\
           rename-branch <path> <name> <new-name>\n\
           rename-remote-branch <path> <remote> <name> <new-name>\n\
           tag <path> <name> [target]\n\
           stash <path> [-m <message>] [--include-untracked]\n\
           stash-apply <path> [selector]\n\
           stash-pop <path> [selector]\n\
           stash-drop <path> [selector]\n\
           merge <path> <branch> [--no-ff]\n\
           rebase <path> <upstream>\n\
           continue <path>\n\
           skip <path>\n\
           delete-branch <path> <name> [--force]\n\
           reset <path> <target> [soft|mixed|hard]\n\
           cherry-pick <path> <commit>\n\
           revert <path> <commit>\n\
           abort <path>\n\
           read-file <path> <file>\n\
           write-file <path> <file> <content>\n\
           settings\n\
           update-settings <json-patch>\n\
           ai-models [provider-id]\n\
           test-ai [provider-id]\n\
           sessions <path>\n\
           session <id>\n\
           save-session <path> <json-session>\n\
           delete-session <id>\n\
           exec <json-command>\n\
           serve\n\
           activity"
    );
}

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

mod args;
mod commands;
mod help;
mod serve;

use args::*;
use commands::*;
use help::*;
use serve::*;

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
    backend.sweep_orphaned_sandboxes().await;
    let result = run(&mut backend, invocation, &cancel).await?;
    let line = serde_json::to_string_pretty(&result)?;
    let mut stdout = std::io::stdout().lock();
    match writeln!(stdout, "{line}") {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(error.into()),
    }
}

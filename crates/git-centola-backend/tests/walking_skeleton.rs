use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output};
use std::time::{Duration, SystemTime};

use git_centola_backend::{AppPaths, Backend, BackendError};
use git_centola_types::{
    Command, CommandEnvelope, CommandResult, Event, OperationKind, RefKind, RequestId,
};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

#[path = "walking_skeleton/branches.rs"]
mod branches;
#[path = "walking_skeleton/branches_remote.rs"]
mod branches_remote;
#[path = "walking_skeleton/commit_messages.rs"]
mod commit_messages;
#[path = "walking_skeleton/common.rs"]
mod common;
#[path = "walking_skeleton/conflicts_ai.rs"]
mod conflicts_ai;
#[path = "walking_skeleton/files_remotes.rs"]
mod files_remotes;
#[path = "walking_skeleton/golden.rs"]
mod golden;
#[path = "walking_skeleton/rebase.rs"]
mod rebase;
#[path = "walking_skeleton/rebase_plans.rs"]
mod rebase_plans;
#[path = "walking_skeleton/repo.rs"]
mod repo;
#[path = "walking_skeleton/review.rs"]
mod review;
#[path = "walking_skeleton/settings_sessions.rs"]
mod settings_sessions;
#[path = "walking_skeleton/submodules_worktrees.rs"]
mod submodules_worktrees;
#[path = "walking_skeleton/working_tree.rs"]
mod working_tree;
#[path = "walking_skeleton/worktrees.rs"]
mod worktrees;

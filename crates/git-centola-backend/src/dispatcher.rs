use std::any::Any;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use git_centola_types::{
    Command, CommandEnvelope, CommandResult, ErrorPayload, Event, ForgeInfo, ForgeKind, RequestId,
    ReviewRule,
};

use crate::activity::ActivityTracker;
use crate::agent::coder::{AgentLimits, AgentRunConfig};
use crate::config::Settings;
use crate::error::BackendError;
use crate::event_channel::EventChannel;
use crate::paths::AppPaths;
use crate::registry::RepositoryRegistry;
use crate::repo;

mod execute_history;
mod execute_repo;
mod execute_review;
mod execute_settings;
mod execute_skills;
mod execute_worktrees;

#[derive(Debug)]
pub struct Backend {
    paths: AppPaths,
    settings: Settings,
    registry: RepositoryRegistry,
    activity: ActivityTracker,
    reviews: crate::agent::reviewer::ReviewManager,
    agents: crate::agent::coder::AgentManager,
    audits: crate::agent::auditor::AuditManager,
    next_agent_id: u64,
    review_sandbox_enabled: bool,
}

/// Per-command event sink for progress and log lines.
#[derive(Clone)]
pub(crate) struct CommandProgress {
    events: EventChannel,
    request_id: RequestId,
}

impl CommandProgress {
    pub(crate) fn new(events: EventChannel, request_id: RequestId) -> Self {
        Self { events, request_id }
    }

    pub(crate) fn channel(&self) -> EventChannel {
        self.events.clone()
    }

    pub(crate) fn request_id(&self) -> RequestId {
        self.request_id
    }
}

impl Backend {
    pub fn new(paths: AppPaths) -> Result<Self, BackendError> {
        paths.ensure()?;
        let settings = Settings::load(&paths)?;
        crate::agent::sessions::mark_interrupted(&paths.sessions_dir());
        let sessions_dir = paths.sessions_dir();
        let agents = crate::agent::coder::AgentManager::new(sessions_dir.clone());
        let _ = agents.restore();
        let audits = crate::agent::auditor::AuditManager::new(sessions_dir.clone());
        let _ = audits.restore();
        Ok(Self {
            paths,
            settings,
            registry: RepositoryRegistry::default(),
            activity: ActivityTracker::default(),
            reviews: crate::agent::reviewer::ReviewManager::new(sessions_dir.clone()),
            agents,
            audits,
            next_agent_id: 0,
            review_sandbox_enabled: true,
        })
    }

    /// Startup sweep: stop running Centola sandbox containers with no live
    /// owner in this process (orphans from a previous process or crash).
    pub async fn sweep_orphaned_sandboxes(&self) -> crate::agent::sandbox::ReapOutcome {
        let runtime = crate::agent::sandbox::resolve_runtime(self.settings.sandbox_backend).await;
        crate::agent::sandbox::stop_orphaned_sandbox_containers(runtime).await
    }

    /// Cancel every background agent loop and stop the sandbox containers they
    /// own, so process exit cannot leave containers running.
    pub(crate) async fn shutdown_jobs(&mut self) {
        self.reviews.shutdown();
        self.audits.shutdown();
        self.agents.shutdown();
        let runtime = crate::agent::sandbox::resolve_runtime(self.settings.sandbox_backend).await;
        crate::agent::sandbox::stop_active_sandbox_containers(runtime).await;
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Test seam for environments without a container runtime; production
    /// reviews require the reviewer sandbox.
    #[doc(hidden)]
    pub fn set_review_sandbox_enabled(&mut self, enabled: bool) {
        self.review_sandbox_enabled = enabled;
    }

    pub fn activity(&self) -> &ActivityTracker {
        &self.activity
    }

    async fn forge_target(
        &self,
        path: &Path,
        forced: Option<ForgeKind>,
        cancel: &CancellationToken,
    ) -> Result<(ForgeKind, Option<String>), BackendError> {
        let origin = repo::origin_url(path, cancel).await?;
        let kind = forced.unwrap_or_else(|| {
            crate::forge::resolve_forge(
                self.settings.forge,
                origin.as_deref(),
                &self.settings.github.base_url,
                &self.settings.gitlab.base_url,
                !self.settings.github_token().is_empty(),
                !self.settings.gitlab_token().is_empty(),
            )
        });
        Ok((kind, origin))
    }

    pub async fn execute(
        &mut self,
        command: Command,
        cancel: &CancellationToken,
    ) -> Result<CommandResult, BackendError> {
        self.execute_with_progress(command, cancel, None).await
    }

    pub(crate) async fn execute_with_progress(
        &mut self,
        command: Command,
        cancel: &CancellationToken,
        progress: Option<&CommandProgress>,
    ) -> Result<CommandResult, BackendError> {
        match &command {
            Command::BlameFile { .. }
            | Command::CloseRepo { .. }
            | Command::CommitDetails { .. }
            | Command::CheckCommitMessageEdit { .. }
            | Command::ConflictSides { .. }
            | Command::Conflicts { .. }
            | Command::Diff { .. }
            | Command::FileContents { .. }
            | Command::InitRepo { .. }
            | Command::ListRepos
            | Command::Log { .. }
            | Command::LogPage { .. }
            | Command::OpenRepo { .. }
            | Command::ReadCommitFileEdit { .. }
            | Command::ReadCommitMessage { .. }
            | Command::Refs { .. }
            | Command::RepoInfo { .. }
            | Command::ResolveConflict { .. }
            | Command::ResolveConflictSide { .. }
            | Command::StagePaths { .. }
            | Command::Stashes { .. }
            | Command::RevertPaths { .. }
            | Command::AddToGitignore { .. }
            | Command::Status { .. }
            | Command::UnstagePaths { .. }
            | Command::WorktreeDiff { .. } => self.execute_repo(command, cancel).await,
            Command::AddRemote { .. }
            | Command::AddSubmodule { .. }
            | Command::AddWorktree { .. }
            | Command::DeinitSubmodule { .. }
            | Command::LockWorktree { .. }
            | Command::MoveWorktree { .. }
            | Command::PruneWorktrees { .. }
            | Command::RemoteStatus { .. }
            | Command::Remotes { .. }
            | Command::RemoveRemote { .. }
            | Command::RemoveWorktree { .. }
            | Command::SubmoduleLog { .. }
            | Command::Submodules { .. }
            | Command::SyncSubmodules { .. }
            | Command::TestRemote { .. }
            | Command::UnlockWorktree { .. }
            | Command::UpdateRemote { .. }
            | Command::UpdateSubmodule { .. }
            | Command::Worktrees { .. }
            | Command::ListDirectory { .. }
            | Command::CreateFile { .. }
            | Command::RenamePath { .. }
            | Command::DeletePath { .. } => self.execute_worktrees(command, cancel).await,
            Command::AbortOperation { .. }
            | Command::CheckoutBranch { .. }
            | Command::CherryPick { .. }
            | Command::Commit { .. }
            | Command::ContinueOperation { .. }
            | Command::CreateBranch { .. }
            | Command::CreateTag { .. }
            | Command::DeleteBranch { .. }
            | Command::DeleteTag { .. }
            | Command::EditCommitMessage { .. }
            | Command::EditCommitFile { .. }
            | Command::ExecuteRebase { .. }
            | Command::FastForwardBranch { .. }
            | Command::Fetch { .. }
            | Command::MergeBranch { .. }
            | Command::Pull { .. }
            | Command::Push { .. }
            | Command::ReadFile { .. }
            | Command::Rebase { .. }
            | Command::RebasePlan { .. }
            | Command::RenameBranch { .. }
            | Command::RenameRemoteBranch { .. }
            | Command::Reset { .. }
            | Command::Revert { .. }
            | Command::SkipOperation { .. }
            | Command::StashApply { .. }
            | Command::StashDrop { .. }
            | Command::StashPop { .. }
            | Command::StashPush { .. }
            | Command::WriteFile { .. } => self.execute_history(command, cancel).await,
            Command::DeleteSession { .. }
            | Command::ForgeTest { .. }
            | Command::GenerateCommitMessage { .. }
            | Command::GetSettings
            | Command::ListAiModels { .. }
            | Command::RebuildSandboxImage { .. }
            | Command::ListSandboxContainers
            | Command::StopSandboxContainers { .. }
            | Command::ListSessions { .. }
            | Command::ReadSession { .. }
            | Command::ResolveForge { .. }
            | Command::SaveSession { .. }
            | Command::TestAi { .. }
            | Command::UpdateSettings { .. } => {
                self.execute_settings(command, cancel, progress).await
            }
            Command::DeleteSkill { .. }
            | Command::GetSkill { .. }
            | Command::InstallSkillRepository { .. }
            | Command::ListSkillRepositories
            | Command::ListSkills
            | Command::SaveSkill { .. }
            | Command::SetSkillEnabled { .. } => self.execute_skills(command, cancel).await,
            Command::StartAudit { .. }
            | Command::AuditStatus { .. }
            | Command::AuditLog { .. }
            | Command::ExportAuditLog { .. }
            | Command::ExportAuditReport { .. }
            | Command::PauseAudit { .. }
            | Command::ResumeAudit { .. }
            | Command::ResumeAuditAtStep { .. }
            | Command::CancelAudit { .. }
            | Command::ListAuditSessions { .. }
            | Command::LoadAuditSession { .. }
            | Command::DeleteAuditSession { .. }
            | Command::AgentDiff { .. }
            | Command::AgentHistory { .. }
            | Command::AgentLog { .. }
            | Command::ExportAgentLog { .. }
            | Command::AgentStatus { .. }
            | Command::AnswerAgentQuestion { .. }
            | Command::ApproveReview { .. }
            | Command::CancelAgent { .. }
            | Command::CancelReview { .. }
            | Command::CheckoutReviewBranch { .. }
            | Command::CompareChanges { .. }
            | Command::DeleteReviewSession { .. }
            | Command::DiscardAgent { .. }
            | Command::EnsureReviewRefs { .. }
            | Command::ExportReviewLog { .. }
            | Command::GetReviewChanges { .. }
            | Command::DeleteSavedSession { .. }
            | Command::ListAgentSessions { .. }
            | Command::ListReviewRequests { .. }
            | Command::ListReviewSessions { .. }
            | Command::ListSavedSessions { .. }
            | Command::LoadReviewSession { .. }
            | Command::MergeAgentResult { .. }
            | Command::RebaseAndMergeAgent { .. }
            | Command::RebaseAgentWorktree { .. }
            | Command::ContinueAgentRebase { .. }
            | Command::PauseAgent { .. }
            | Command::PauseReview { .. }
            | Command::PostReviewComments { .. }
            | Command::ResumeAgent { .. }
            | Command::ResumeReview { .. }
            | Command::ResumeReviewAtStep { .. }
            | Command::ReviewFileContents { .. }
            | Command::ReviewLog { .. }
            | Command::ReviewStatus { .. }
            | Command::SaveReviewSessionComments { .. }
            | Command::SendAgentPrompt { .. }
            | Command::SetAgentMode { .. }
            | Command::SetAgentMergeOnFinish { .. }
            | Command::StartAgentJob { .. }
            | Command::StartCommitReview { .. }
            | Command::StartCompareReview { .. }
            | Command::StartReview { .. } => self.execute_review(command, cancel).await,
            Command::Activity => Ok(CommandResult::Activity {
                activity: self.activity.snapshot(),
            }),
            Command::Cancel { .. } => Err(BackendError::InvalidInput(
                "cancel is handled by the dispatcher".to_owned(),
            )),
            Command::Shutdown => {
                self.shutdown_jobs().await;
                Ok(CommandResult::Shutdown)
            }
            _ => Err(BackendError::InvalidInput(
                "command is not supported by this build".to_owned(),
            )),
        }
    }

    pub async fn handle(&mut self, envelope: CommandEnvelope, cancel: &CancellationToken) -> Event {
        self.handle_with_progress(envelope, cancel, None).await
    }

    pub(crate) async fn handle_with_progress(
        &mut self,
        envelope: CommandEnvelope,
        cancel: &CancellationToken,
        progress: Option<CommandProgress>,
    ) -> Event {
        #[cfg(test)]
        if envelope.request_id == RequestId(u64::MAX) {
            panic!("deliberate dispatcher test panic");
        }
        let request_id = envelope.request_id;
        let kind = envelope.command.kind();
        let guard = (!matches!(&envelope.command, Command::Activity))
            .then(|| self.activity.begin(kind.as_str(), kind.is_user_initiated()));

        match self
            .execute_with_progress(envelope.command, cancel, progress.as_ref())
            .await
        {
            Ok(result) => {
                if let Some(guard) = guard {
                    guard.complete(true);
                }
                Event::CommandCompleted { request_id, result }
            }
            Err(error) => {
                if let Some(guard) = guard {
                    guard.complete(false);
                }
                Event::CommandFailed {
                    request_id,
                    command: kind,
                    error: error.into(),
                }
            }
        }
    }
}

/// Use the caller's explicit review rules when supplied, but keep the comment
/// prefix from Settings when the caller leaves it blank. This mirrors the
/// settings merge used by the UI and prevents an old/partial rule from
/// disabling the configured prefix.
fn resolve_review_rule(
    explicit: Option<ReviewRule>,
    settings: &ReviewRule,
    ignore_globs: &[String],
) -> ReviewRule {
    let mut rule = explicit.unwrap_or_else(|| settings.clone());
    if rule.comment_prefix.trim().is_empty() {
        rule.comment_prefix = settings.comment_prefix.clone();
    }
    rule.ignore_globs = ignore_globs.to_vec();
    rule
}

pub async fn run_dispatcher(
    mut backend: Backend,
    mut commands: mpsc::Receiver<CommandEnvelope>,
    events: impl Into<EventChannel>,
    cancel: CancellationToken,
) {
    let events = events.into();
    let mut queued: std::collections::VecDeque<CommandEnvelope> = std::collections::VecDeque::new();
    let mut commands_closed = false;

    loop {
        let envelope = match queued.pop_front() {
            Some(envelope) => envelope,
            None if commands_closed => break,
            None => match commands.recv().await {
                Some(envelope) => envelope,
                None => break,
            },
        };

        if matches!(&envelope.command, Command::Cancel { .. }) {
            // No command is running between iterations, so there is nothing to
            // cancel; cancels that arrive during a command are handled below.
            continue;
        }

        let request_id = envelope.request_id;
        let kind = envelope.command.kind();
        let shutdown = matches!(&envelope.command, Command::Shutdown);
        let command_cancel = cancel.child_token();
        let progress = CommandProgress::new(events.clone(), request_id);
        let mut future = CatchUnwind::new(backend.handle_with_progress(
            envelope,
            &command_cancel,
            Some(progress),
        ));

        let result = loop {
            if commands_closed {
                break (&mut future).await;
            }
            tokio::select! {
                result = &mut future => break result,
                maybe = commands.recv() => match maybe {
                    Some(next) => {
                        let is_cancel = matches!(
                            &next.command,
                            Command::Cancel { request_id: target }
                                if cancel_targets(*target, request_id)
                        );
                        if is_cancel {
                            command_cancel.cancel();
                        } else if let Command::Cancel {
                            request_id: target,
                        } = &next.command
                        {
                            if target.0 != 0 {
                                queued.retain(|item| item.request_id != *target);
                            }
                        } else {
                            queued.push_back(next);
                        }
                    }
                    None => commands_closed = true,
                }
            }
        };
        drop(future);

        let event = match result {
            Ok(event) => event,
            Err(payload) => Event::CommandFailed {
                request_id,
                command: kind,
                error: ErrorPayload::new(
                    "internal_error",
                    "internal error while handling command",
                    panic_message(payload.as_ref()),
                ),
            },
        };
        let activity = backend.activity().snapshot();

        if events.send(event).await.is_err() {
            break;
        }
        if events
            .send(Event::ActivityChanged { activity })
            .await
            .is_err()
        {
            break;
        }
        if shutdown {
            let _ = events.send(Event::ShutdownRequested).await;
            break;
        }
    }
    backend.shutdown_jobs().await;
}

struct CatchUnwind<F>(Pin<Box<F>>);

impl<F> CatchUnwind<F> {
    fn new(future: F) -> Self {
        Self(Box::pin(future))
    }
}

impl<F: Future> Future for CatchUnwind<F> {
    type Output = Result<F::Output, Box<dyn Any + Send>>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let inner = &mut self.as_mut().get_mut().0;
        match catch_unwind(AssertUnwindSafe(|| inner.as_mut().poll(cx))) {
            Ok(Poll::Ready(value)) => Poll::Ready(Ok(value)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(payload) => Poll::Ready(Err(payload)),
        }
    }
}

fn cancel_targets(target: RequestId, running: RequestId) -> bool {
    target == running || target.0 == 0
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn catch_unwind_turns_a_panic_into_an_error_and_allows_recovery() {
        let result = CatchUnwind::new(async { panic!("boom") }).await;
        let payload = result.expect_err("panic should be captured");
        assert_eq!(panic_message(payload.as_ref()), "boom");

        let recovered = CatchUnwind::new(async { 42 }).await;
        assert_eq!(recovered.expect("next future runs"), 42);
    }

    #[test]
    fn explicit_rules_keep_the_configured_comment_prefix() {
        let settings = ReviewRule {
            comment_prefix: "[AI] ".to_owned(),
            ..ReviewRule::default()
        };
        let resolved = resolve_review_rule(None, &settings, &["src/**".to_owned()]);
        assert_eq!(resolved.ignore_globs, vec!["src/**".to_owned()]);
        assert_eq!(resolved.comment_prefix, "[AI] ");

        let explicit = ReviewRule {
            instructions: "custom".to_owned(),
            ..ReviewRule::default()
        };
        let resolved = resolve_review_rule(Some(explicit), &settings, &[]);
        assert_eq!(resolved.instructions, "custom");
        assert_eq!(resolved.comment_prefix, "[AI] ");

        let explicit = ReviewRule {
            comment_prefix: "> ".to_owned(),
            ..ReviewRule::default()
        };
        let resolved = resolve_review_rule(Some(explicit), &settings, &[]);
        assert_eq!(resolved.comment_prefix, "> ");
    }

    #[test]
    fn cancel_zero_targets_the_running_command() {
        assert!(cancel_targets(RequestId(0), RequestId(9)));
        assert!(cancel_targets(RequestId(9), RequestId(9)));
        assert!(!cancel_targets(RequestId(8), RequestId(9)));
    }
    #[tokio::test]
    async fn dispatcher_survives_a_panicking_command() {
        let home = tempfile::tempdir().expect("home");
        let backend = Backend::new(AppPaths::from_roots(
            home.path().join("config"),
            home.path().join("state"),
        ))
        .expect("backend");
        let (commands, command_rx) = mpsc::channel(8);
        let (event_tx, mut event_rx) = mpsc::channel(16);
        let cancel = CancellationToken::new();
        let dispatcher = tokio::spawn(run_dispatcher(backend, command_rx, event_tx, cancel));

        commands
            .send(CommandEnvelope::new(RequestId(u64::MAX), Command::Activity))
            .await
            .expect("send panicking command");
        commands
            .send(CommandEnvelope::new(RequestId(2), Command::Activity))
            .await
            .expect("send follow-up command");

        let mut saw_failure = false;
        let mut saw_completion = false;
        for _ in 0..8 {
            let Some(event) = event_rx.recv().await else {
                break;
            };
            match event {
                Event::CommandFailed { error, .. } if error.code == "internal_error" => {
                    saw_failure = true;
                }
                Event::CommandCompleted {
                    request_id: RequestId(2),
                    ..
                } => {
                    saw_completion = true;
                }
                _ => {}
            }
            if saw_failure && saw_completion {
                break;
            }
        }
        drop(commands);
        let _ = dispatcher.await;
        assert!(saw_failure, "panicking command must produce an error event");
        assert!(
            saw_completion,
            "dispatcher must keep serving commands after a panic"
        );
    }
}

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
use crate::agent_jobs::{AgentLimits, AgentRunConfig};
use crate::config::Settings;
use crate::error::BackendError;
use crate::paths::AppPaths;
use crate::registry::RepositoryRegistry;
use crate::repo;

#[derive(Debug)]
pub struct Backend {
    paths: AppPaths,
    settings: Settings,
    registry: RepositoryRegistry,
    activity: ActivityTracker,
    reviews: crate::review_jobs::ReviewManager,
    agents: crate::agent_jobs::AgentManager,
    next_agent_id: u64,
}

impl Backend {
    pub fn new(paths: AppPaths) -> Result<Self, BackendError> {
        paths.ensure()?;
        let settings = Settings::load(&paths)?;
        crate::sessions::mark_interrupted(&paths.sessions_dir());
        let sessions_dir = paths.sessions_dir();
        let agents = crate::agent_jobs::AgentManager::new(sessions_dir.clone());
        let _ = agents.restore();
        Ok(Self {
            paths,
            settings,
            registry: RepositoryRegistry::default(),
            activity: ActivityTracker::default(),
            reviews: crate::review_jobs::ReviewManager::new(sessions_dir),
            agents,
            next_agent_id: 0,
        })
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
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
        match command {
            Command::OpenRepo { path } => {
                let discovered = repo::discover(path, cancel).await?;
                let info = self.registry.register(discovered);
                Ok(CommandResult::RepoOpened { repo: info })
            }
            Command::CloseRepo { repo } => {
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
            Command::ProposeConflictFix {
                repo,
                path,
                provider_id,
            } => {
                let info = self.registry.get(repo)?.clone();
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput("No AI provider configured".to_owned())
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let fix =
                    crate::conflict_fix::propose(&info.path, &path, &provider, &api_key, cancel)
                        .await?;
                Ok(CommandResult::ConflictFixProposed { fix })
            }
            Command::ApplyConflictFix {
                repo,
                path,
                kind,
                content,
            } => {
                let info = self.registry.get(repo)?.clone();
                crate::conflict_fix::apply(&info.path, &path, kind, content.as_deref(), cancel)
                    .await?;
                Ok(CommandResult::ConflictFixApplied { path })
            }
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
            } => {
                let info = self.registry.get(repo)?.clone();
                repo::add_worktree(&info.path, &path, &branch, create_branch, cancel).await?;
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
            Command::GetSettings => Ok(CommandResult::SettingsLoaded {
                settings: self.settings.public(),
            }),
            Command::UpdateSettings { patch } => {
                let comment_prefix = patch
                    .review
                    .as_ref()
                    .and_then(|review| review.comment_prefix.clone());
                self.settings.apply_patch(*patch);
                self.settings.save(&self.paths)?;
                if let Some(prefix) = comment_prefix {
                    self.reviews.set_live_comment_prefix(&prefix);
                }
                Ok(CommandResult::SettingsUpdated {
                    settings: self.settings.public(),
                })
            }
            Command::ResolveForge { repo } => {
                let info = self.registry.get(repo)?.clone();
                let origin = repo::origin_url(&info.path, cancel).await?;
                let kind = crate::forge::resolve_forge(
                    self.settings.forge,
                    origin.as_deref(),
                    &self.settings.github.base_url,
                    &self.settings.gitlab.base_url,
                    !self.settings.github_token().is_empty(),
                    !self.settings.gitlab_token().is_empty(),
                );
                let (label, short_label) = crate::forge::forge_label(kind);
                Ok(CommandResult::ForgeResolved {
                    forge: ForgeInfo {
                        kind,
                        label: label.to_owned(),
                        short_label: short_label.to_owned(),
                    },
                })
            }
            Command::ListAiModels { provider_id } => {
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput("No AI provider configured".to_owned())
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let models = crate::ai::list_provider_models(&provider, &api_key, cancel).await?;
                Ok(CommandResult::AiModels { models })
            }
            Command::TestAi { provider_id } => {
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput("No AI provider configured".to_owned())
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let reply = crate::ai::test_provider(&provider, &api_key, cancel).await?;
                Ok(CommandResult::AiTested { reply })
            }
            Command::GenerateCommitMessage {
                repo,
                paths,
                provider_id,
            } => {
                let info = self.registry.get(repo)?.clone();
                if paths.is_empty() {
                    return Err(BackendError::InvalidInput(
                        "No files selected for the commit message".to_owned(),
                    ));
                }
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput("No AI provider configured".to_owned())
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let rule = self.settings.commit.clone();
                let diff = repo::selected_worktree_diffs(
                    &info.path,
                    &paths,
                    rule.max_diff_chars as usize,
                    cancel,
                )
                .await?;
                let history = if rule.include_history {
                    repo::recent_subjects(&info.path, 20, cancel).await?
                } else {
                    Vec::new()
                };
                let message = crate::ai::generate_commit_message(
                    &provider, &api_key, &rule, &diff, &history, cancel,
                )
                .await?;
                Ok(CommandResult::CommitMessage { message })
            }
            Command::ListSessions { repo } => {
                let info = self.registry.get(repo)?.clone();
                let sessions = crate::sessions::list(&self.paths.sessions_dir(), &info.path);
                Ok(CommandResult::Sessions { sessions })
            }
            Command::ReadSession { repo, id } => {
                let session = crate::sessions::read(&self.paths.sessions_dir(), &id);
                let session = match (session, repo) {
                    (Some(session), Some(repo)) => {
                        let info = self.registry.get(repo)?;
                        (session.repo_path == info.path).then_some(session)
                    }
                    (session, _) => session,
                };
                Ok(CommandResult::SessionLoaded { session })
            }
            Command::SaveSession { repo, mut session } => {
                let info = self.registry.get(repo)?.clone();
                session.repo_path = info.path.clone();
                crate::sessions::write(&self.paths.sessions_dir(), &session)?;
                Ok(CommandResult::SessionSaved { id: session.id })
            }
            Command::DeleteSession { repo, id } => {
                let sessions_dir = self.paths.sessions_dir();
                let deleted = match repo {
                    Some(repo) => {
                        let info = self.registry.get(repo)?;
                        match crate::sessions::read(&sessions_dir, &id) {
                            Some(session) if session.repo_path == info.path => {
                                crate::sessions::delete(&sessions_dir, &id)
                            }
                            _ => false,
                        }
                    }
                    None => crate::sessions::delete(&sessions_dir, &id),
                };
                Ok(CommandResult::SessionDeleted { id, deleted })
            }
            Command::ForgeTest { forge } => {
                let kind = forge.unwrap_or(ForgeKind::GitLab);
                let account =
                    crate::forge_client::ForgeAccount::from_settings(&self.settings, kind, None);
                let username = crate::forge_client::test(&account, cancel).await?;
                Ok(CommandResult::ForgeTested { username })
            }
            Command::ListReviewRequests { repo } => {
                let info = self.registry.get(repo)?.clone();
                let (kind, origin) = self.forge_target(&info.path, None, cancel).await?;
                let account = crate::forge_client::ForgeAccount::from_settings(
                    &self.settings,
                    kind,
                    origin.as_deref(),
                );
                let requests = crate::forge_client::list_requests(&account, cancel).await?;
                Ok(CommandResult::ReviewRequests { requests })
            }
            Command::GetReviewChanges { repo, iid } => {
                let info = self.registry.get(repo)?.clone();
                let (kind, origin) = self.forge_target(&info.path, None, cancel).await?;
                let account = crate::forge_client::ForgeAccount::from_settings(
                    &self.settings,
                    kind,
                    origin.as_deref(),
                );
                let changes = crate::forge_client::get_changes(&account, iid, cancel).await?;
                Ok(CommandResult::ReviewChanges { changes })
            }
            Command::CompareChanges { repo, base, head } => {
                let info = self.registry.get(repo)?.clone();
                let (forge, _) = self.forge_target(&info.path, None, cancel).await?;
                let changes = crate::review_target::review_changes_for_compare(
                    &info.path, &base, &head, false, forge, cancel,
                )
                .await?;
                Ok(CommandResult::ReviewChanges { changes })
            }
            Command::EnsureReviewRefs { repo, changes } => {
                let info = self.registry.get(repo)?.clone();
                let fetched =
                    crate::forge_client::ensure_refs(&info.path, &changes, cancel).await?;
                Ok(CommandResult::ReviewRefsEnsured { fetched })
            }
            Command::CheckoutReviewBranch {
                repo,
                iid,
                kind,
                branch,
            } => {
                if iid < 1 {
                    return Err(BackendError::InvalidInput(
                        "Missing request number".to_owned(),
                    ));
                }
                let info = self.registry.get(repo)?.clone();
                let (kind, _) = self.forge_target(&info.path, kind, cancel).await?;
                let hidden = crate::forge::hidden_head_ref(kind, iid);
                let message =
                    crate::forge_client::checkout_branch(&info.path, &branch, &hidden, cancel)
                        .await?;
                Ok(CommandResult::ReviewBranchCheckedOut { branch, message })
            }
            Command::ApproveReview { repo, iid, forge } => {
                if iid < 1 {
                    return Err(BackendError::InvalidInput(
                        "Missing request number".to_owned(),
                    ));
                }
                let info = self.registry.get(repo)?.clone();
                let (kind, origin) = self.forge_target(&info.path, forge, cancel).await?;
                let account = crate::forge_client::ForgeAccount::from_settings(
                    &self.settings,
                    kind,
                    origin.as_deref(),
                );
                crate::forge_client::approve(&account, iid, cancel).await?;
                Ok(CommandResult::ReviewApproved)
            }
            Command::StartReview {
                repo,
                changes,
                provider_id,
                rule,
            } => {
                let info = self.registry.get(repo)?.clone();
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "No AI provider configured — add one in Settings".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let rule = resolve_review_rule(rule, &self.settings.review);
                if changes.commit.is_none() && changes.compare.is_none() {
                    // Match the request-review route: make the head commit available
                    // before starting, then fail with an actionable error if it is not.
                    let _ = crate::forge_client::ensure_refs(&info.path, &changes, cancel).await;
                }
                let job = self
                    .reviews
                    .start(info.path, *changes, &provider, &api_key, Some(rule), cancel)
                    .await?;
                Ok(CommandResult::ReviewStarted { job })
            }
            Command::StartCommitReview {
                repo,
                hash,
                provider_id,
                rule,
            } => {
                let info = self.registry.get(repo)?.clone();
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "No AI provider configured — add one in Settings".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let (forge, _) = self.forge_target(&info.path, None, cancel).await?;
                let changes = crate::review_target::review_changes_for_commit(
                    &info.path, &hash, forge, cancel,
                )
                .await?;
                let rule = resolve_review_rule(rule, &self.settings.review);
                let job = self
                    .reviews
                    .start(
                        info.path,
                        changes.clone(),
                        &provider,
                        &api_key,
                        Some(rule),
                        cancel,
                    )
                    .await?;
                Ok(CommandResult::ReviewStartedWithChanges { job, changes })
            }
            Command::StartCompareReview {
                repo,
                base,
                head,
                provider_id,
                rule,
            } => {
                let info = self.registry.get(repo)?.clone();
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "No AI provider configured — add one in Settings".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let (forge, _) = self.forge_target(&info.path, None, cancel).await?;
                let changes = crate::review_target::review_changes_for_compare(
                    &info.path, &base, &head, false, forge, cancel,
                )
                .await?;
                let rule = resolve_review_rule(rule, &self.settings.review);
                let job = self
                    .reviews
                    .start(
                        info.path,
                        changes.clone(),
                        &provider,
                        &api_key,
                        Some(rule),
                        cancel,
                    )
                    .await?;
                Ok(CommandResult::ReviewStartedWithChanges { job, changes })
            }
            Command::StartAgentJob {
                repo,
                mode,
                task,
                base_ref,
                provider_id,
                network_allowed,
                mount_git,
                test_command,
            } => {
                let info = self.registry.get(repo)?.clone();
                let provider = self
                    .settings
                    .resolve_provider(provider_id.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "No AI provider configured — add one in Settings".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                self.next_agent_id = self.next_agent_id.wrapping_add(1);
                let config = AgentRunConfig {
                    job_id: format!("agent-{}-{}", crate::sessions::now_ms(), self.next_agent_id),
                    repo: info.path.clone(),
                    base_ref: base_ref.unwrap_or_else(|| "HEAD".to_owned()),
                    mode,
                    task,
                    worktree_root: self.settings.agent.worktree_root.clone(),
                    docker_image: self.settings.agent.docker_image.clone(),
                    network_allowed: network_allowed.unwrap_or(self.settings.agent.docker_network),
                    mount_git: mount_git.unwrap_or(self.settings.agent.mount_git_in_container),
                    use_docker: true,
                    exec_timeout_ms: self.settings.agent.exec_timeout_ms,
                    tool_result_chars: provider.tool_result_chars as usize,
                    test_command: test_command.or_else(|| self.settings.agent.test_command.clone()),
                    question_timeout_ms: self.settings.agent.question_timeout_ms,
                    provider_id: Some(provider.id.clone()),
                    limits: AgentLimits::default(),
                };
                let job = match self
                    .agents
                    .start(config.clone(), provider.clone(), api_key.clone())
                    .await
                {
                    Ok(job) => job,
                    Err(error) => {
                        let mut fallback = config;
                        fallback.use_docker = false;
                        self.agents
                            .start(fallback, provider, api_key)
                            .await
                            .map_err(|_| error)?
                    }
                };
                Ok(CommandResult::AgentStarted { job })
            }
            Command::ReviewStatus { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.reviews.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown review job".to_owned()));
                }
                let job = self
                    .reviews
                    .status(&job_id)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown review job".to_owned()))?;
                Ok(CommandResult::ReviewStatus { job })
            }
            Command::ReviewLog {
                repo,
                job_id,
                index,
            } => {
                let info = self.registry.get(repo)?.clone();
                if self.reviews.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown review job".to_owned()));
                }
                let prompt = self
                    .reviews
                    .log(&job_id, index as usize)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown review step".to_owned()))?;
                Ok(CommandResult::ReviewLog { prompt })
            }
            Command::ExportReviewLog { repo, job_id, path } => {
                let info = self.registry.get(repo)?.clone();
                if self.reviews.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown review job".to_owned()));
                }
                let job = self
                    .reviews
                    .export(&job_id)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown review job".to_owned()))?;
                let json = serde_json::to_string_pretty(&job)?;
                std::fs::write(&path, json.as_bytes())?;
                Ok(CommandResult::ReviewLogExported {
                    path,
                    bytes: json.len() as u64,
                })
            }
            Command::PauseReview { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.reviews.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown review job".to_owned()));
                }
                Ok(CommandResult::ReviewPaused {
                    paused: self.reviews.pause(&job_id),
                })
            }
            Command::ResumeReview { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                let saved = self.reviews.provider_id(&job_id).flatten();
                let provider = self
                    .settings
                    .resolve_provider(saved.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "No AI provider configured — add one in Settings".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                self.reviews
                    .set_comment_prefix(&job_id, &self.settings.review.comment_prefix);
                let job = self
                    .reviews
                    .resume(&info.path, &job_id, &provider, &api_key)
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "No paused or errored review to resume".to_owned(),
                        )
                    })?;
                Ok(CommandResult::ReviewResumed { job })
            }
            Command::ResumeReviewAtStep {
                repo,
                job_id,
                index,
            } => {
                let info = self.registry.get(repo)?.clone();
                let saved = self.reviews.provider_id(&job_id).flatten();
                let provider = self
                    .settings
                    .resolve_provider(saved.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "No AI provider configured — add one in Settings".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                self.reviews
                    .set_comment_prefix(&job_id, &self.settings.review.comment_prefix);
                let job = self
                    .reviews
                    .resume_at_step(&info.path, &job_id, index as usize, &provider, &api_key)
                    .ok_or_else(|| {
                        BackendError::Conflict(
                            "Cannot resume from that step — the review is running, or the step log is unavailable"
                                .to_owned(),
                        )
                    })?;
                Ok(CommandResult::ReviewResumed { job })
            }
            Command::CancelReview { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.reviews.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown review job".to_owned()));
                }
                Ok(CommandResult::ReviewCancelled {
                    cancelled: self.reviews.cancel(&job_id),
                })
            }
            Command::AgentStatus { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                let job = self
                    .agents
                    .status(&job_id)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown agent job".to_owned()))?;
                Ok(CommandResult::AgentStatus { job })
            }
            Command::AgentLog {
                repo,
                job_id,
                index,
            } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                let prompt = self
                    .agents
                    .log(&job_id, index as usize)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown agent log".to_owned()))?;
                Ok(CommandResult::AgentLog { prompt })
            }
            Command::AgentDiff { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                let patch = self.agents.diff(&job_id).await?;
                Ok(CommandResult::AgentDiff { patch })
            }
            Command::PauseAgent { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                Ok(CommandResult::AgentPaused {
                    paused: self.agents.pause(&job_id),
                })
            }
            Command::ResumeAgent { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                let saved = self.agents.provider_id(&job_id);
                let provider = self
                    .settings
                    .resolve_provider(saved.as_deref())
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::InvalidInput(
                            "The agent's provider was deleted — start a new run".to_owned(),
                        )
                    })?;
                let api_key = self.settings.provider_api_key(&provider);
                let job = self.agents.resume(&job_id, provider, api_key).await?;
                Ok(CommandResult::AgentResumed { job })
            }
            Command::AnswerAgentQuestion {
                repo,
                job_id,
                question_id,
                answer,
            } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                match self.agents.pending_question(&job_id) {
                    Some(question) if question.id == question_id => {}
                    Some(_) => {
                        return Err(BackendError::Conflict(
                            "That agent question is stale".to_owned(),
                        ));
                    }
                    None => {
                        return Err(BackendError::Conflict(
                            "The agent is not waiting for an answer".to_owned(),
                        ));
                    }
                }
                Ok(CommandResult::AgentAnswered {
                    answered: self.agents.answer(&job_id, answer),
                })
            }
            Command::CancelAgent { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                Ok(CommandResult::AgentCancelled {
                    cancelled: self.agents.cancel(&job_id),
                })
            }
            Command::DiscardAgent { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                self.agents.discard(&job_id).await?;
                Ok(CommandResult::AgentDiscarded { discarded: true })
            }
            Command::MergeAgentResult { repo, job_id } => {
                let info = self.registry.get(repo)?.clone();
                if self.agents.repo_of(&job_id).as_deref() != Some(info.path.as_path()) {
                    return Err(BackendError::InvalidInput("Unknown agent job".to_owned()));
                }
                let branch = self
                    .agents
                    .branch(&job_id)
                    .ok_or_else(|| BackendError::InvalidInput("Unknown agent job".to_owned()))?;
                crate::exec::run_git_checked(
                    &info.path,
                    &["merge".to_owned(), "--ff-only".to_owned(), branch],
                    cancel,
                )
                .await?;
                self.agents.discard(&job_id).await?;
                Ok(CommandResult::AgentMerged { merged: true })
            }
            Command::ListAgentSessions { repo } => {
                let info = self.registry.get(repo)?.clone();
                Ok(CommandResult::AgentSessions {
                    sessions: self.agents.list_for_repo(&info.path),
                })
            }
            Command::ListReviewSessions { repo } => {
                let info = self.registry.get(repo)?.clone();
                Ok(CommandResult::ReviewSessions {
                    sessions: self.reviews.list_sessions(&info.path),
                })
            }
            Command::LoadReviewSession { repo, session_id } => {
                let info = self.registry.get(repo)?.clone();
                let view = self
                    .reviews
                    .load_session(&info.path, &session_id)
                    .ok_or_else(|| {
                        BackendError::InvalidInput("Unknown review session".to_owned())
                    })?;
                Ok(CommandResult::ReviewSessionLoaded { view })
            }
            Command::SaveReviewSessionComments {
                repo,
                session_id,
                comments,
            } => {
                let info = self.registry.get(repo)?.clone();
                Ok(CommandResult::ReviewSessionSaved {
                    saved: self
                        .reviews
                        .save_comments(&info.path, &session_id, &comments),
                })
            }
            Command::DeleteReviewSession { repo, session_id } => {
                let info = self.registry.get(repo)?.clone();
                Ok(CommandResult::ReviewSessionDeleted {
                    deleted: self.reviews.delete(&info.path, &session_id),
                })
            }
            Command::PostReviewComments {
                repo,
                iid,
                comments,
                diff_refs,
                forge,
            } => {
                if iid < 1 {
                    return Err(BackendError::InvalidInput(
                        "Missing request number".to_owned(),
                    ));
                }
                let info = self.registry.get(repo)?.clone();
                let (kind, origin) = self.forge_target(&info.path, forge, cancel).await?;
                let account = crate::forge_client::ForgeAccount::from_settings(
                    &self.settings,
                    kind,
                    origin.as_deref(),
                );
                let mut results = Vec::new();
                for comment in comments {
                    if comment.status != git_centola_types::ReviewCommentStatus::Approved {
                        continue;
                    }
                    match crate::forge_client::post_comment(
                        &account, iid, &comment, &diff_refs, cancel,
                    )
                    .await
                    {
                        Ok(discussion_id) => results.push(git_centola_types::ReviewPostResult {
                            id: comment.id,
                            ok: true,
                            discussion_id: Some(discussion_id),
                            error: None,
                        }),
                        Err(error) => results.push(git_centola_types::ReviewPostResult {
                            id: comment.id,
                            ok: false,
                            discussion_id: None,
                            error: Some(error.to_string()),
                        }),
                    }
                }
                Ok(CommandResult::ReviewPosted { results })
            }
            Command::ReviewFileContents {
                repo,
                base_sha,
                head_sha,
                path,
                old_path,
            } => {
                let info = self.registry.get(repo)?.clone();
                let contents = crate::review_target::file_contents_between(
                    &info.path,
                    &base_sha,
                    &head_sha,
                    &path,
                    old_path.as_deref(),
                    cancel,
                )
                .await?;
                Ok(CommandResult::ReviewFileContents { contents })
            }
            Command::Activity => Ok(CommandResult::Activity {
                activity: self.activity.snapshot(),
            }),
            Command::Cancel { .. } => Err(BackendError::InvalidInput(
                "cancel is handled by the dispatcher".to_owned(),
            )),
            Command::Shutdown => {
                self.reviews.shutdown();
                Ok(CommandResult::Shutdown)
            }
            _ => Err(BackendError::InvalidInput(
                "command is not supported by this build".to_owned(),
            )),
        }
    }

    pub async fn handle(&mut self, envelope: CommandEnvelope, cancel: &CancellationToken) -> Event {
        #[cfg(test)]
        if envelope.request_id == RequestId(u64::MAX) {
            panic!("deliberate dispatcher test panic");
        }
        let request_id = envelope.request_id;
        let kind = envelope.command.kind();
        let guard = (!matches!(&envelope.command, Command::Activity))
            .then(|| self.activity.begin(kind.as_str(), kind.is_user_initiated()));

        match self.execute(envelope.command, cancel).await {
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
fn resolve_review_rule(explicit: Option<ReviewRule>, settings: &ReviewRule) -> ReviewRule {
    let mut rule = explicit.unwrap_or_else(|| settings.clone());
    if rule.comment_prefix.trim().is_empty() {
        rule.comment_prefix = settings.comment_prefix.clone();
    }
    rule
}

pub async fn run_dispatcher(
    mut backend: Backend,
    mut commands: mpsc::Receiver<CommandEnvelope>,
    events: mpsc::Sender<Event>,
    cancel: CancellationToken,
) {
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
        let mut future = CatchUnwind::new(backend.handle(envelope, &command_cancel));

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
        let resolved = resolve_review_rule(None, &settings);
        assert_eq!(resolved.comment_prefix, "[AI] ");

        let explicit = ReviewRule {
            instructions: "custom".to_owned(),
            ..ReviewRule::default()
        };
        let resolved = resolve_review_rule(Some(explicit), &settings);
        assert_eq!(resolved.instructions, "custom");
        assert_eq!(resolved.comment_prefix, "[AI] ");

        let explicit = ReviewRule {
            comment_prefix: "> ".to_owned(),
            ..ReviewRule::default()
        };
        let resolved = resolve_review_rule(Some(explicit), &settings);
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

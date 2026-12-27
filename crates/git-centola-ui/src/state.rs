use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::status::StatusMessage;
use git_centola_types::{
    ActivitySnapshot, Commit, CommitDetails, ConflictEntry, ConflictSides, Event, FileNodeInfo,
    LogLevel, OperationKind, RefInfo, RemoteInfo, RemoteStatus, RepoInfo, RepoStatus, RequestId,
    ResetMode, StashEntry, SubmoduleInfo, WorktreeInfo,
};

/// Editor worktree explorer state: which folders are expanded and cached
/// directory listings keyed by `(worktree, path)`. The worktree shown by the
/// Editor sidebar is always the one of the active editor file.
#[derive(Default)]
pub struct ExplorerState {
    pub expanded: HashSet<(PathBuf, String)>,
    pub listings: HashMap<(PathBuf, String), Vec<FileNodeInfo>>,
    pub loading: HashSet<(PathBuf, String)>,
    pub failed: HashSet<(PathBuf, String)>,
    /// The active editor file last revealed in the tree.
    pub revealed: Option<(PathBuf, String)>,
    /// The file waiting to be scrolled into view once its row renders.
    pub scroll_to: Option<(PathBuf, String)>,
}

#[derive(Default)]
pub struct AppState {
    pub repo_path: String,
    pub repo: Option<RepoInfo>,
    pub repos: Vec<RepoInfo>,
    pub status: Option<RepoStatus>,
    pub commits: Vec<Commit>,
    pub refs: Vec<RefInfo>,
    pub stashes: Vec<StashEntry>,
    pub conflicts: Vec<ConflictEntry>,
    pub conflict_sides: Option<ConflictSides>,
    pub remotes: Vec<RemoteInfo>,
    pub remote_status: Option<RemoteStatus>,
    pub selected_remote: String,
    pub submodules: Vec<SubmoduleInfo>,
    pub worktrees: Vec<WorktreeInfo>,
    pub explorer: ExplorerState,
    pub submodule_log: Option<(String, Vec<Commit>)>,
    pub activity: Option<ActivitySnapshot>,
    pub error: Option<String>,
    /// Request whose failure produced `error`, so completions of commands sent
    /// before it cannot dismiss a newer error.
    pub error_request: Option<RequestId>,
    pub notice: Option<String>,
    pub search: String,
    pub branch_search: String,
    pub tag_search: String,
    pub branch_name: String,
    pub tag_name: String,
    pub stash_message: String,
    pub stash_include_untracked: bool,
    pub merge_branch: String,
    pub reset_target: String,
    pub reset_mode: ResetMode,
    pub selected_commit: Option<String>,
    pub commit_details: Option<CommitDetails>,
    pub diff: Option<String>,
    pub diff_path: Option<String>,
    pub history_loading: bool,
    pub history_exhausted: bool,
    pub history_loaded: bool,
    pub history_operation: Option<OperationKind>,
    pub history_revision: u64,
    pub history_generation: u64,
    pub pending_log_pages: HashMap<RequestId, u64>,
    pub needs_refresh: bool,
}

pub const HISTORY_PAGE_SIZE: usize = 200;

impl AppState {
    pub fn status_message(&self) -> Option<StatusMessage> {
        if let Some(error) = &self.error {
            Some(StatusMessage::error(error.clone()))
        } else {
            self.notice
                .as_ref()
                .map(|notice| StatusMessage::info(notice.clone()))
        }
    }

    pub fn set_notice(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
        self.clear_error();
    }

    pub fn set_error(&mut self, error: impl Into<String>) {
        self.error = Some(error.into());
        self.error_request = None;
    }

    pub fn clear_error(&mut self) {
        self.error = None;
        self.error_request = None;
    }

    pub fn clear_repo_data(&mut self) {
        self.status = None;
        self.commits.clear();
        self.refs.clear();
        self.stashes.clear();
        self.conflicts.clear();
        self.conflict_sides = None;
        self.remotes.clear();
        self.remote_status = None;
        self.selected_remote.clear();
        self.submodules.clear();
        self.worktrees.clear();
        self.submodule_log = None;
        self.commit_details = None;
        self.diff = None;
        self.diff_path = None;
        self.history_loading = false;
        self.history_exhausted = false;
        self.history_loaded = false;
        self.history_operation = None;
        self.history_revision = self.history_revision.wrapping_add(1);
        self.history_generation = self.history_generation.wrapping_add(1);
        self.pending_log_pages.clear();
    }

    /// Record the history generation a log-page request was issued against so
    /// replies that arrive after a refresh can be discarded.
    pub fn track_log_page(&mut self, request_id: RequestId) {
        self.pending_log_pages
            .insert(request_id, self.history_generation);
    }

    fn merge_first_history_page(&mut self, page: Vec<Commit>, done: bool) {
        let old = std::mem::take(&mut self.commits);
        let old_exhausted = self.history_exhausted;
        let (merged, exhausted) = if done || page.is_empty() || old.is_empty() {
            (page, done)
        } else {
            let last = page.last().expect("non-empty page").id.as_str();
            match old.iter().position(|commit| commit.id == last) {
                Some(index) => {
                    let mut merged = page;
                    merged.extend(old[index + 1..].iter().cloned());
                    (merged, old_exhausted)
                }
                None => (page, done),
            }
        };

        if merged != old {
            self.history_revision = self.history_revision.wrapping_add(1);
        }
        self.commits = merged;
        self.history_exhausted = exhausted;
        self.history_loaded = true;
        self.history_loading = false;
        self.history_generation = self.history_generation.wrapping_add(1);
    }

    pub fn apply_event(&mut self, event: Event) {
        match event {
            Event::CommandCompleted { request_id, result } => match result {
                git_centola_types::CommandResult::RepoOpened { repo } => {
                    self.repo_path = repo.path.display().to_string();
                    self.repo = Some(repo);
                    self.clear_error();
                    self.notice = None;
                    self.selected_commit = None;
                    self.commit_details = None;
                    self.diff = None;
                    self.diff_path = None;
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::RepoList { repos } => {
                    self.repos = repos;
                }
                git_centola_types::CommandResult::RepoInfo { repo } => {
                    self.repo = Some(repo);
                }
                git_centola_types::CommandResult::Log { commits } => {
                    self.commits = commits;
                    self.history_exhausted = self.commits.len() < HISTORY_PAGE_SIZE;
                    self.history_loaded = true;
                    self.history_loading = false;
                    self.history_revision = self.history_revision.wrapping_add(1);
                    self.history_generation = self.history_generation.wrapping_add(1);
                }
                git_centola_types::CommandResult::LogPage {
                    commits,
                    skip,
                    done,
                } => {
                    let generation = self.pending_log_pages.remove(&request_id);
                    if skip == 0 {
                        self.merge_first_history_page(commits, done);
                    } else if generation == Some(self.history_generation)
                        && skip as usize == self.commits.len()
                    {
                        if !commits.is_empty() {
                            self.commits.extend(commits);
                            self.history_revision = self.history_revision.wrapping_add(1);
                        }
                        self.history_exhausted = done;
                        self.history_loaded = true;
                    }
                    self.history_loading = false;
                }
                git_centola_types::CommandResult::CommitDetails { details } => {
                    self.selected_commit = Some(details.commit.id.clone());
                    self.commit_details = Some(details);
                    self.diff = None;
                    self.diff_path = None;
                }
                git_centola_types::CommandResult::Diff { path, patch }
                | git_centola_types::CommandResult::WorktreeDiff { path, patch } => {
                    self.diff = Some(patch);
                    self.diff_path = Some(path);
                }
                git_centola_types::CommandResult::Status { status } => {
                    let pending_changes = if status.clean { 0 } else { status.files.len() };
                    let previous_pending_changes = self.status.as_ref().map_or(0, |current| {
                        if current.clean {
                            0
                        } else {
                            current.files.len()
                        }
                    });
                    if self.history_operation != status.operation
                        || previous_pending_changes != pending_changes
                    {
                        self.history_operation = status.operation;
                        self.history_revision = self.history_revision.wrapping_add(1);
                    }
                    self.status = Some(status);
                }
                git_centola_types::CommandResult::Refs { refs } => {
                    self.refs = refs;
                }
                git_centola_types::CommandResult::Stashes { stashes } => {
                    if self.stashes != stashes {
                        self.stashes = stashes;
                        self.history_revision = self.history_revision.wrapping_add(1);
                    }
                }
                git_centola_types::CommandResult::Conflicts { conflicts } => {
                    if self.conflicts != conflicts {
                        self.conflicts = conflicts;
                        self.history_revision = self.history_revision.wrapping_add(1);
                    }
                }
                git_centola_types::CommandResult::ConflictSides { sides } => {
                    self.conflict_sides = Some(sides);
                }
                git_centola_types::CommandResult::ConflictResolved { path } => {
                    self.set_notice(format!("resolved {path}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::ConflictSideResolved { path } => {
                    self.set_notice(format!("resolved {path} from one side"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::Remotes { remotes } => {
                    if !remotes
                        .iter()
                        .any(|remote| remote.name == self.selected_remote)
                    {
                        self.selected_remote = remotes
                            .first()
                            .map(|remote| remote.name.clone())
                            .unwrap_or_default();
                    }
                    self.remotes = remotes;
                }
                git_centola_types::CommandResult::RemoteStatus { status } => {
                    self.remote_status = Some(status);
                }
                git_centola_types::CommandResult::RemoteTested => {
                    self.set_notice("remote reachable".to_owned());
                }
                git_centola_types::CommandResult::RemoteAdded { name } => {
                    self.set_notice(format!("added remote {name}"));
                    self.selected_remote = name;
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::RemoteUpdated { name, new_name } => {
                    if self.selected_remote == name {
                        self.selected_remote = new_name.clone();
                    }
                    if name == new_name {
                        self.set_notice(format!("updated remote {new_name}"));
                    } else {
                        self.set_notice(format!("renamed remote {name} to {new_name}"));
                    }
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::RemoteRemoved { name } => {
                    if self.selected_remote == name {
                        self.selected_remote.clear();
                    }
                    self.set_notice(format!("removed remote {name}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::Submodules { submodules } => {
                    self.submodules = submodules;
                }
                git_centola_types::CommandResult::Worktrees { worktrees } => {
                    self.worktrees = worktrees;
                }
                git_centola_types::CommandResult::SubmoduleUpdated { path } => {
                    self.set_notice(match path {
                        Some(path) => format!("updated submodule {path}"),
                        None => "updated submodules".to_owned(),
                    });
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::SubmodulesSynced => {
                    self.set_notice("synced submodule URLs".to_owned());
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::SubmoduleAdded { path } => {
                    self.set_notice(match path {
                        Some(path) => format!("added submodule {path}"),
                        None => "added submodule".to_owned(),
                    });
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::SubmoduleDeinitialized { path } => {
                    self.set_notice(format!("deinitialized submodule {path}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::SubmoduleLog { path, commits } => {
                    self.submodule_log = Some((path, commits));
                }
                git_centola_types::CommandResult::WorktreeAdded { path, branch } => {
                    self.set_notice(format!("added worktree {} ({branch})", path.display()));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::WorktreeRemoved { path } => {
                    self.set_notice(format!("removed worktree {}", path.display()));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::WorktreesPruned => {
                    self.set_notice("pruned worktrees".to_owned());
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::WorktreeLocked { path } => {
                    self.set_notice(format!("locked worktree {}", path.display()));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::WorktreeUnlocked { path } => {
                    self.set_notice(format!("unlocked worktree {}", path.display()));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::WorktreeMoved { path, to } => {
                    self.set_notice(format!(
                        "moved worktree {} to {}",
                        path.display(),
                        to.display()
                    ));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::CommitCreated { id } => {
                    self.set_notice(format!("commit created: {id}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::PathsReverted { paths } => {
                    self.set_notice(format!("reverted {} files", paths.len()));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::GitignoreUpdated { paths } => {
                    if paths.is_empty() {
                        self.set_notice("already in .gitignore".to_owned());
                    } else {
                        self.set_notice(format!("ignored {} paths", paths.len()));
                    }
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::CommitMessageEdited { id } => {
                    self.set_notice(format!("commit message updated: {id}"));
                    self.selected_commit = None;
                    self.commit_details = None;
                    self.diff = None;
                    self.diff_path = None;
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::CommitFileEdited { id } => {
                    self.set_notice(format!("file updated in commit: {id}"));
                    self.selected_commit = None;
                    self.commit_details = None;
                    self.diff = None;
                    self.diff_path = None;
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::PushCompleted => {
                    self.set_notice("push completed".to_owned());
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::PullCompleted {
                    auto_stashed,
                    reapply_warning,
                } => {
                    let mut notice = "pull completed".to_owned();
                    if auto_stashed {
                        notice.push_str(" (changes auto-stashed)");
                    }
                    if let Some(warning) = reapply_warning {
                        notice.push_str(&format!("; {warning}"));
                    }
                    self.set_notice(notice);
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::FetchCompleted => {
                    self.set_notice("remote branches updated".to_owned());
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::BranchCreated { name } => {
                    self.set_notice(format!("branch created: {name}"));
                    self.branch_name.clear();
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::BranchCheckedOut {
                    branch,
                    auto_stashed,
                    reapply_warning,
                } => {
                    let mut notice = format!("checked out: {branch}");
                    if auto_stashed {
                        notice.push_str(" (changes auto-stashed)");
                    }
                    if let Some(warning) = reapply_warning {
                        notice.push_str(&format!("; {warning}"));
                    }
                    self.set_notice(notice);
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::BranchFastForwarded {
                    branch,
                    target,
                    updated,
                } => {
                    self.set_notice(if updated {
                        format!("updated {branch} to {target}")
                    } else {
                        format!("{branch} already matches {target}")
                    });
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::BranchRenamed { name, new_name } => {
                    self.set_notice(format!("renamed branch {name} to {new_name}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::RemoteBranchRenamed {
                    remote,
                    name,
                    new_name,
                } => {
                    self.set_notice(format!(
                        "renamed remote branch {remote}/{name} to {new_name}"
                    ));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::TagCreated { name } => {
                    self.set_notice(format!("tag created: {name}"));
                    self.tag_name.clear();
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::TagDeleted { name } => {
                    self.set_notice(format!("deleted tag {name}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::StashCreated => {
                    self.set_notice("stash created".to_owned());
                    self.stash_message.clear();
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::StashApplied { selector } => {
                    self.set_notice(format!("applied {selector}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::StashPopped { selector } => {
                    self.set_notice(format!("popped {selector}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::StashDropped { selector } => {
                    self.set_notice(format!("dropped {selector}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::MergeCompleted { branch } => {
                    self.set_notice(format!("merged {branch}"));
                    self.merge_branch.clear();
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::RebaseStarted { upstream } => {
                    self.set_notice(format!("rebased onto {upstream}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::RebaseExecuted { output } => {
                    self.set_notice(format!("rebase finished: {output}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::OperationContinued { operation } => {
                    self.set_notice(format!("continued {operation:?}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::OperationSkipped { operation } => {
                    self.set_notice(format!("skipped {operation:?}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::BranchDeleted { name } => {
                    self.set_notice(format!("deleted branch {name}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::ResetCompleted { target, mode } => {
                    self.set_notice(format!("reset to {target} ({mode:?})"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::CherryPickCompleted { id } => {
                    self.set_notice(format!("cherry-picked {id}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::RevertCompleted { id } => {
                    self.set_notice(format!("reverted {id}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::OperationAborted { operation } => {
                    self.set_notice(format!("aborted {operation:?}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::DirectoryListing { .. } => {}
                git_centola_types::CommandResult::FileCreated { path, is_dir } => {
                    self.set_notice(if is_dir {
                        format!("created folder {path}")
                    } else {
                        format!("created file {path}")
                    });
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::PathRenamed { path, to } => {
                    self.set_notice(format!("renamed {path} to {to}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::PathDeleted { path } => {
                    self.set_notice(format!("deleted {path}"));
                    self.needs_refresh = true;
                }
                git_centola_types::CommandResult::Activity { activity } => {
                    self.activity = Some(activity);
                }
                _ => {}
            },
            Event::CommandFailed {
                request_id, error, ..
            } => {
                self.set_error(error.message);
                self.error_request = Some(request_id);
                self.history_loading = false;
            }
            Event::Progress { message, .. } => {
                self.notice = Some(message);
            }
            Event::Log { level, message } => {
                if matches!(level, LogLevel::Warn | LogLevel::Error) {
                    self.notice = Some(message);
                }
            }
            Event::ActivityChanged { activity } => {
                self.activity = Some(activity);
            }
            Event::RepoChanged { repo } => {
                if self.repo.as_ref().is_some_and(|current| current.id == repo) {
                    self.needs_refresh = true;
                }
            }
            Event::ShutdownRequested => {
                self.set_notice("backend stopped".to_owned());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use git_centola_types::{CommandResult, Event, RequestId};

    fn commit(id: &str) -> Commit {
        Commit {
            id: id.to_owned(),
            short_id: id[..7].to_owned(),
            summary: format!("commit {id}"),
            author_name: "Ada".to_owned(),
            author_email: "ada@example.com".to_owned(),
            authored_at: "2026-01-01T00:00:00+00:00".to_owned(),
            parents: Vec::new(),
            refs: Vec::new(),
        }
    }

    fn completed(result: CommandResult) -> Event {
        completed_for(RequestId(1), result)
    }

    fn completed_for(request_id: RequestId, result: CommandResult) -> Event {
        Event::CommandCompleted { request_id, result }
    }

    #[test]
    fn appends_history_pages_in_order() {
        let mut state = AppState::default();
        state.apply_event(completed(CommandResult::LogPage {
            commits: vec![commit("aaaaaaa"), commit("bbbbbbb")],
            skip: 0,
            done: false,
        }));
        assert_eq!(state.commits.len(), 2);

        state.track_log_page(RequestId(2));
        state.apply_event(completed_for(
            RequestId(2),
            CommandResult::LogPage {
                commits: vec![commit("ccccccc")],
                skip: 2,
                done: true,
            },
        ));
        assert_eq!(state.commits.len(), 3);
        assert!(state.history_exhausted);
    }

    #[test]
    fn a_first_page_refresh_keeps_the_loaded_history_tail() {
        let mut state = AppState::default();
        state.apply_event(completed(CommandResult::LogPage {
            commits: vec![
                commit("aaaaaaa"),
                commit("bbbbbbb"),
                commit("ccccccc"),
                commit("ddddddd"),
            ],
            skip: 0,
            done: false,
        }));

        state.apply_event(completed(CommandResult::LogPage {
            commits: vec![commit("xxxxxxx"), commit("aaaaaaa"), commit("bbbbbbb")],
            skip: 0,
            done: false,
        }));

        let ids: Vec<&str> = state
            .commits
            .iter()
            .map(|commit| commit.id.as_str())
            .collect();
        assert_eq!(ids, ["xxxxxxx", "aaaaaaa", "bbbbbbb", "ccccccc", "ddddddd"]);
    }

    #[test]
    fn a_first_page_refresh_keeps_the_exhausted_tail_exhausted() {
        let mut state = AppState::default();
        state.apply_event(completed(CommandResult::LogPage {
            commits: vec![commit("aaaaaaa"), commit("bbbbbbb")],
            skip: 0,
            done: true,
        }));
        assert!(state.history_exhausted);

        state.apply_event(completed(CommandResult::LogPage {
            commits: vec![commit("aaaaaaa"), commit("bbbbbbb")],
            skip: 0,
            done: false,
        }));

        assert_eq!(state.commits.len(), 2);
        assert!(
            state.history_exhausted,
            "a refresh that overlaps the loaded tail must not re-open pagination"
        );
    }

    #[test]
    fn a_first_page_refresh_replaces_rewritten_history() {
        let mut state = AppState::default();
        state.apply_event(completed(CommandResult::LogPage {
            commits: vec![commit("aaaaaaa"), commit("bbbbbbb")],
            skip: 0,
            done: false,
        }));

        state.apply_event(completed(CommandResult::LogPage {
            commits: vec![commit("xxxxxxx"), commit("yyyyyyy")],
            skip: 0,
            done: false,
        }));

        let ids: Vec<&str> = state
            .commits
            .iter()
            .map(|commit| commit.id.as_str())
            .collect();
        assert_eq!(ids, ["xxxxxxx", "yyyyyyy"]);
    }

    #[test]
    fn ignores_out_of_order_history_pages() {
        let mut state = AppState::default();
        state.apply_event(completed(CommandResult::LogPage {
            commits: vec![commit("aaaaaaa"), commit("bbbbbbb")],
            skip: 0,
            done: false,
        }));

        state.apply_event(completed(CommandResult::LogPage {
            commits: vec![commit("ccccccc")],
            skip: 1,
            done: true,
        }));
        assert_eq!(state.commits.len(), 2);
        assert!(!state.history_exhausted);
    }

    #[test]
    fn discards_a_stale_page_after_a_refresh() {
        let mut state = AppState::default();
        state.apply_event(completed(CommandResult::LogPage {
            commits: vec![commit("aaaaaaa"), commit("bbbbbbb")],
            skip: 0,
            done: false,
        }));
        state.track_log_page(RequestId(9));

        state.apply_event(completed_for(
            RequestId(2),
            CommandResult::LogPage {
                commits: vec![commit("ccccccc")],
                skip: 0,
                done: false,
            },
        ));
        assert_eq!(state.commits.len(), 1);

        state.apply_event(completed_for(
            RequestId(9),
            CommandResult::LogPage {
                commits: vec![commit("ddddddd")],
                skip: 1,
                done: false,
            },
        ));
        assert_eq!(state.commits.len(), 1);
    }

    #[test]
    fn explorer_mutations_report_a_notice_and_schedule_a_refresh() {
        let mut state = AppState::default();
        state.apply_event(completed(CommandResult::FileCreated {
            path: "notes.txt".to_owned(),
            is_dir: false,
        }));
        assert!(state.needs_refresh);
        assert_eq!(state.notice.as_deref(), Some("created file notes.txt"));

        state.apply_event(completed(CommandResult::PathRenamed {
            path: "notes.txt".to_owned(),
            to: "todo.txt".to_owned(),
        }));
        assert!(state.needs_refresh);
        assert_eq!(
            state.notice.as_deref(),
            Some("renamed notes.txt to todo.txt")
        );

        state.apply_event(completed(CommandResult::PathDeleted {
            path: "todo.txt".to_owned(),
        }));
        assert!(state.needs_refresh);
        assert_eq!(state.notice.as_deref(), Some("deleted todo.txt"));
    }

    #[test]
    fn pending_changes_refresh_the_history_layout() {
        let mut state = AppState::default();
        state.apply_event(completed(CommandResult::Status {
            status: RepoStatus {
                clean: true,
                ..RepoStatus::default()
            },
        }));
        let clean_revision = state.history_revision;

        let file = |path: &str| git_centola_types::StatusFile {
            path: path.to_owned(),
            old_path: None,
            status: git_centola_types::StatusEntry {
                index: ' ',
                worktree: 'M',
            },
            additions: 0,
            deletions: 0,
            binary: false,
        };
        state.apply_event(completed(CommandResult::Status {
            status: RepoStatus {
                clean: false,
                files: vec![file("a.rs")],
                ..RepoStatus::default()
            },
        }));
        assert!(state.history_revision > clean_revision);

        let one_file_revision = state.history_revision;
        state.apply_event(completed(CommandResult::Status {
            status: RepoStatus {
                clean: false,
                files: vec![file("a.rs"), file("b.rs")],
                ..RepoStatus::default()
            },
        }));
        assert!(state.history_revision > one_file_revision);
    }
}

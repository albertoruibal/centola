use super::*;

pub(super) fn session_matches_window(kind: SessionKind, window: AgentWindowKind) -> bool {
    matches!(
        (kind, window),
        (SessionKind::Reviewer, AgentWindowKind::Reviewer)
            | (SessionKind::Coder, AgentWindowKind::Coder)
            | (SessionKind::Auditor, AgentWindowKind::Auditor)
    )
}

pub(super) use crate::workspace::same_path;

/// Whether a status entry has working-tree changes that can be staged.
pub(super) fn can_stage(status: git_centola_types::StatusEntry) -> bool {
    status.worktree != ' '
}

/// Whether a status entry has index changes that can be unstaged.
pub(super) fn can_unstage(status: git_centola_types::StatusEntry) -> bool {
    !matches!(status.index, ' ' | '?')
}

/// The paths to act on for a status entry: both sides of a rename, otherwise
/// just the file path.
pub(super) fn status_paths(file: &git_centola_types::StatusFile) -> Vec<String> {
    let mut paths = Vec::new();
    if let Some(old_path) = &file.old_path
        && old_path != &file.path
    {
        paths.push(old_path.clone());
    }
    if !paths.contains(&file.path) {
        paths.push(file.path.clone());
    }
    paths
}

pub(super) fn pending_action_label(command: &Command) -> Option<String> {
    let kind = command.kind();
    if !kind.is_user_initiated() {
        return None;
    }
    Some(match command {
        Command::CheckoutBranch { name, .. } => format!("checking out {name}"),
        Command::FastForwardBranch { name, target, .. } => {
            format!("fast-forwarding {name} to {target}")
        }
        Command::Push { remote, branch, .. } => format!("pushing {branch} to {remote}"),
        Command::Pull { remote, branch, .. } => format!("pulling {branch} from {remote}"),
        Command::Fetch { .. } => "fetching remote branches".to_owned(),
        Command::Commit { .. } => "committing".to_owned(),
        Command::RevertPaths { paths, .. } => format!("reverting {} files", paths.len()),
        Command::AddToGitignore { paths, .. } => format!("ignoring {} files", paths.len()),
        Command::MergeBranch { branch, .. } => format!("merging {branch}"),
        Command::Rebase { upstream, .. } => format!("rebasing onto {upstream}"),
        Command::ExecuteRebase { onto, .. } => format!("rebasing onto {onto}"),
        Command::CherryPick { id, .. } => format!("cherry-picking {id}"),
        Command::Revert { id, .. } => format!("reverting {id}"),
        Command::EditCommitFile { path, .. } => format!("editing {path} in commit"),
        Command::Reset { target, .. } => format!("resetting to {target}"),
        Command::CreateBranch { name, .. } => format!("creating branch {name}"),
        Command::DeleteBranch { name, .. } => format!("deleting branch {name}"),
        Command::RenameBranch { name, new_name, .. } => {
            format!("renaming branch {name} to {new_name}")
        }
        Command::RenameRemoteBranch { name, new_name, .. } => {
            format!("renaming remote branch {name} to {new_name}")
        }
        Command::CreateTag { name, .. } => format!("creating tag {name}"),
        Command::DeleteTag { name, .. } => format!("deleting tag {name}"),
        Command::StashPush { .. } => "stashing changes".to_owned(),
        Command::StashApply { selector, .. } => format!("applying {selector}"),
        Command::StashPop { selector, .. } => format!("popping {selector}"),
        Command::StashDrop { selector, .. } => format!("dropping {selector}"),
        Command::UpdateSubmodule { path, .. } => match path {
            Some(path) => format!("updating submodule {path}"),
            None => "updating submodules".to_owned(),
        },
        Command::AddRemote { name, .. } => format!("adding remote {name}"),
        Command::UpdateRemote { name, new_name, .. } if name != new_name => {
            format!("renaming remote {name} to {new_name}")
        }
        Command::UpdateRemote { new_name, .. } => format!("updating remote {new_name}"),
        Command::RemoveRemote { name, .. } => format!("removing remote {name}"),
        Command::AddSubmodule { url, .. } => format!("adding submodule {url}"),
        Command::DeinitSubmodule { path, .. } => format!("deinitializing submodule {path}"),
        Command::InitRepo { path, .. } => format!("initializing {}", path.display()),
        Command::AddWorktree { path, .. } => format!("adding worktree {}", path.display()),
        Command::RemoveWorktree { path, .. } => format!("removing worktree {}", path.display()),
        Command::MoveWorktree { path, to, .. } => {
            format!("moving worktree {} to {}", path.display(), to.display())
        }
        Command::LockWorktree { path, .. } => format!("locking worktree {}", path.display()),
        Command::UnlockWorktree { path, .. } => format!("unlocking worktree {}", path.display()),
        Command::CreateFile { path, is_dir, .. } => {
            if *is_dir {
                format!("creating folder {path}")
            } else {
                format!("creating file {path}")
            }
        }
        Command::RenamePath { path, new_name, .. } => {
            format!("renaming {path} to {new_name}")
        }
        Command::DeletePath { path, .. } => format!("deleting {path}"),
        _ => kind.as_str().to_owned(),
    })
}

#[derive(Debug)]
pub(super) enum UiAction {
    /// Discard all changes to the given paths, after confirmation.
    RevertPaths(Vec<String>),
    ContinueOperation,
    SkipOperation,
    AbortOperation,
    LoadConflictSides(String),
    ResolveConflictSide {
        path: String,
        side: ConflictResolution,
    },
    /// Start a coder session on the repository's own checkout to resolve every
    /// conflicted file of the in-progress operation and continue it.
    FixConflictsWithAi,
    CheckoutBranch {
        name: String,
        remote: bool,
        update: bool,
    },
    DeleteBranch {
        name: String,
        force: bool,
        remote: bool,
    },
    DeleteTag(String),
    TestRemote(String),
    RemoveRemote(String),
    UpdateSubmodule {
        path: Option<String>,
        remote: bool,
        init: bool,
    },
    SyncSubmodules,
    DeinitSubmodule {
        path: String,
        force: bool,
    },
    SubmoduleLog(String),
    OpenWorktree(PathBuf),
    LockWorktree(PathBuf),
    UnlockWorktree(PathBuf),
    RemoveWorktree {
        path: PathBuf,
        force: bool,
    },
    PruneWorktrees,
    LoadDiff {
        id: String,
        path: String,
    },
    LoadWorktreeDiff {
        path: String,
        old_path: Option<String>,
    },
    OpenWorktreeFile(String),
    OpenExplorerFile {
        worktree: PathBuf,
        path: String,
    },
    RefreshExplorer {
        worktree: PathBuf,
    },
    ToggleExplorerDir {
        worktree: PathBuf,
        path: String,
    },
    RefreshExplorerDir {
        worktree: PathBuf,
        path: String,
    },
    NewExplorerEntry {
        worktree: PathBuf,
        parent: String,
        is_dir: bool,
    },
    RenameExplorerEntry {
        worktree: PathBuf,
        path: String,
    },
    DeleteExplorerEntry {
        worktree: PathBuf,
        path: String,
        is_dir: bool,
    },
    StagePaths(Vec<String>),
    UnstagePaths(Vec<String>),
    AddToGitignore(Vec<String>),
    StashApply(String),
    StashPop(String),
    StashDrop(String),
    StashPush,
    MergeBranch,
    Reset,
    CherryPick(String),
    Revert(String),
    EditCommitMessage(String),
    EditCommitFile {
        id: String,
        path: String,
    },
    PromptEditCommitFile(String),
    ReviewWithAi(String),
    CompareWithBranch(String),
}

#[derive(Debug, Clone)]
pub(super) enum PendingTarget {
    MergeRequests {
        tab: usize,
    },
    MergeRequestStart {
        tab: usize,
        iid: u64,
        rule: Option<ReviewRule>,
        key: Option<AgentKey>,
        provider_id: Option<String>,
        model: Option<String>,
    },
    ReviewerStart {
        repo: RepoId,
        changes: Box<ReviewChanges>,
        key: Option<AgentKey>,
    },
    ReviewerNewSession {
        repo: RepoId,
        key: Option<AgentKey>,
    },
    CoderWindow {
        key: AgentKey,
    },
    AuditorStart {
        key: AgentKey,
    },
    AuditorJob {
        key: AgentKey,
    },
    CoderJobList {
        repo: RepoId,
    },
    CoderRestore {
        repo: RepoId,
    },
    ReviewerSession {
        session_id: String,
    },
    SavedSessions {
        repo: RepoId,
        kind: AgentWindowKind,
    },
    ReviewerRestore {
        repo: RepoId,
        repo_path: PathBuf,
        session_id: String,
        position: usize,
        selected_file: usize,
        panel: ReviewerPanelTab,
        show_hidden_comments: bool,
        active: bool,
    },
    AuditorRestore {
        repo: RepoId,
        position: usize,
        entry: PersistedAgentSession,
        active: bool,
    },
    Push {
        remote: String,
        branch: String,
        force_with_lease: bool,
    },
    DeleteBranch {
        name: String,
        remote: bool,
        force: bool,
    },
    RemoveWorktree {
        path: PathBuf,
        force: bool,
    },
    CopyComment,
    WorkspaceRepo,
    /// A directory picked by the user to open as a repository. When the
    /// backend reports it is not a git worktree, the app offers to initialize
    /// one there.
    OpenDirectory {
        path: PathBuf,
    },
    CompareDialog,
    ExplorerListing {
        worktree: PathBuf,
        path: String,
    },
    ExplorerMutation {
        worktree: PathBuf,
        parent: String,
    },
    EditorLoad {
        key: crate::editor::EditorKey,
    },
    EditorSave {
        key: crate::editor::EditorKey,
    },
    EditorBlame {
        key: crate::editor::EditorKey,
    },
}

impl PendingTarget {
    pub(super) fn routes_to_agent(&self) -> bool {
        matches!(
            self,
            Self::MergeRequests { .. }
                | Self::MergeRequestStart { .. }
                | Self::ReviewerStart { .. }
                | Self::ReviewerNewSession { .. }
                | Self::CoderWindow { .. }
                | Self::AuditorStart { .. }
                | Self::AuditorJob { .. }
                | Self::CoderJobList { .. }
                | Self::CoderRestore { .. }
                | Self::ReviewerSession { .. }
                | Self::SavedSessions { .. }
                | Self::ReviewerRestore { .. }
                | Self::AuditorRestore { .. }
        )
    }
}

#[derive(Debug, Clone)]
pub(super) struct PendingRequest {
    pub(super) target: Option<PendingTarget>,
    pub(super) repo: Option<RepoId>,
    pub(super) kind: CommandKind,
    pub(super) label: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum DetailView {
    #[default]
    Empty,
    Commit,
    PendingChanges,
    Conflicts,
}

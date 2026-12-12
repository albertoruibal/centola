use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::agent::{AgentAnswer, AgentTaskMode};
use crate::models::{ConflictFixKind, ConflictResolution, RebaseTodoItem, RepoId, ResetMode};
use crate::review::{DiffRefs, ReviewChanges, ReviewComment};
use crate::sessions::StoredSession;
use crate::settings::{ForgeKind, ReviewRule, SettingsPatch};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RequestId(pub u64);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandEnvelope {
    pub request_id: RequestId,
    pub command: Command,
}

impl CommandEnvelope {
    pub fn new(request_id: RequestId, command: Command) -> Self {
        Self {
            request_id,
            command,
        }
    }
}

#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    OpenRepo {
        path: PathBuf,
    },
    CloseRepo {
        repo: RepoId,
    },
    ListRepos,
    RepoInfo {
        repo: RepoId,
    },
    Log {
        repo: RepoId,
        limit: u32,
    },
    LogPage {
        repo: RepoId,
        skip: u32,
        limit: u32,
    },
    CommitDetails {
        repo: RepoId,
        id: String,
    },
    Diff {
        repo: RepoId,
        id: String,
        path: String,
    },
    WorktreeDiff {
        repo: RepoId,
        path: String,
        old_path: Option<String>,
    },
    FileContents {
        repo: RepoId,
        hash: Option<String>,
        path: String,
        old_path: Option<String>,
    },
    Status {
        repo: RepoId,
    },
    Refs {
        repo: RepoId,
    },
    Stashes {
        repo: RepoId,
    },
    StagePaths {
        repo: RepoId,
        paths: Vec<String>,
    },
    UnstagePaths {
        repo: RepoId,
        paths: Vec<String>,
    },
    Conflicts {
        repo: RepoId,
    },
    ConflictSides {
        repo: RepoId,
        path: String,
    },
    ResolveConflict {
        repo: RepoId,
        path: String,
        content: String,
    },
    ResolveConflictSide {
        repo: RepoId,
        path: String,
        side: ConflictResolution,
    },
    ProposeConflictFix {
        repo: RepoId,
        path: String,
        provider_id: Option<String>,
    },
    ApplyConflictFix {
        repo: RepoId,
        path: String,
        kind: ConflictFixKind,
        content: Option<String>,
    },
    Remotes {
        repo: RepoId,
    },
    RemoteStatus {
        repo: RepoId,
    },
    TestRemote {
        repo: RepoId,
        remote: String,
    },
    Submodules {
        repo: RepoId,
    },
    Worktrees {
        repo: RepoId,
    },
    UpdateSubmodule {
        repo: RepoId,
        path: Option<String>,
        remote: bool,
        init: bool,
    },
    SyncSubmodules {
        repo: RepoId,
    },
    AddSubmodule {
        repo: RepoId,
        url: String,
        path: Option<String>,
        branch: Option<String>,
    },
    DeinitSubmodule {
        repo: RepoId,
        path: String,
        force: bool,
    },
    SubmoduleLog {
        repo: RepoId,
        path: String,
        limit: u32,
    },
    AddWorktree {
        repo: RepoId,
        path: PathBuf,
        branch: String,
        create_branch: bool,
    },
    RemoveWorktree {
        repo: RepoId,
        path: PathBuf,
        force: bool,
    },
    PruneWorktrees {
        repo: RepoId,
    },
    LockWorktree {
        repo: RepoId,
        path: PathBuf,
        reason: Option<String>,
    },
    UnlockWorktree {
        repo: RepoId,
        path: PathBuf,
    },
    MoveWorktree {
        repo: RepoId,
        path: PathBuf,
        to: PathBuf,
    },
    Commit {
        repo: RepoId,
        message: String,
        all: bool,
    },
    Push {
        repo: RepoId,
        remote: String,
        branch: String,
        set_upstream: bool,
        force_with_lease: bool,
    },
    Pull {
        repo: RepoId,
        remote: String,
        branch: String,
    },
    /// Fetch every remote and prune stale remote-tracking branches.
    Fetch {
        repo: RepoId,
    },
    CreateBranch {
        repo: RepoId,
        name: String,
        start_point: Option<String>,
    },
    CheckoutBranch {
        repo: RepoId,
        name: String,
        remote: bool,
        /// Fast-forward an existing local branch to the remote branch before
        /// switching to it.
        #[serde(default)]
        update: bool,
    },
    FastForwardBranch {
        repo: RepoId,
        name: String,
        target: String,
    },
    RenameBranch {
        repo: RepoId,
        name: String,
        new_name: String,
    },
    RenameRemoteBranch {
        repo: RepoId,
        remote: String,
        name: String,
        new_name: String,
    },
    CreateTag {
        repo: RepoId,
        name: String,
        target: Option<String>,
    },
    DeleteTag {
        repo: RepoId,
        name: String,
    },
    StashPush {
        repo: RepoId,
        message: String,
        include_untracked: bool,
    },
    StashApply {
        repo: RepoId,
        selector: String,
    },
    StashPop {
        repo: RepoId,
        selector: String,
    },
    StashDrop {
        repo: RepoId,
        selector: String,
    },
    MergeBranch {
        repo: RepoId,
        branch: String,
        no_ff: bool,
    },
    Rebase {
        repo: RepoId,
        upstream: String,
    },
    RebasePlan {
        repo: RepoId,
        onto: String,
    },
    ExecuteRebase {
        repo: RepoId,
        onto: String,
        items: Vec<RebaseTodoItem>,
    },
    ContinueOperation {
        repo: RepoId,
    },
    SkipOperation {
        repo: RepoId,
    },
    DeleteBranch {
        repo: RepoId,
        name: String,
        force: bool,
        remote: bool,
    },
    Reset {
        repo: RepoId,
        target: String,
        mode: ResetMode,
    },
    CherryPick {
        repo: RepoId,
        id: String,
        mainline: Option<u32>,
        record: bool,
    },
    Revert {
        repo: RepoId,
        id: String,
        mainline: Option<u32>,
    },
    AbortOperation {
        repo: RepoId,
    },
    ReadFile {
        repo: RepoId,
        path: String,
    },
    WriteFile {
        repo: RepoId,
        path: String,
        content: String,
    },
    GetSettings,
    UpdateSettings {
        patch: Box<SettingsPatch>,
    },
    ResolveForge {
        repo: RepoId,
    },
    ListAiModels {
        provider_id: Option<String>,
    },
    TestAi {
        provider_id: Option<String>,
    },
    GenerateCommitMessage {
        repo: RepoId,
        paths: Vec<String>,
        provider_id: Option<String>,
    },
    ListSessions {
        repo: RepoId,
    },
    ReadSession {
        #[serde(default)]
        repo: Option<RepoId>,
        id: String,
    },
    SaveSession {
        repo: RepoId,
        session: StoredSession,
    },
    DeleteSession {
        #[serde(default)]
        repo: Option<RepoId>,
        id: String,
    },
    ForgeTest {
        forge: Option<ForgeKind>,
    },
    ListReviewRequests {
        repo: RepoId,
    },
    GetReviewChanges {
        repo: RepoId,
        iid: u64,
    },
    CompareChanges {
        repo: RepoId,
        base: String,
        head: String,
    },
    EnsureReviewRefs {
        repo: RepoId,
        changes: Box<ReviewChanges>,
    },
    CheckoutReviewBranch {
        repo: RepoId,
        iid: u64,
        kind: Option<ForgeKind>,
        branch: String,
    },
    ApproveReview {
        repo: RepoId,
        iid: u64,
        forge: Option<ForgeKind>,
    },
    StartReview {
        repo: RepoId,
        changes: Box<ReviewChanges>,
        provider_id: Option<String>,
        rule: Option<ReviewRule>,
    },
    StartCommitReview {
        repo: RepoId,
        hash: String,
        provider_id: Option<String>,
        rule: Option<ReviewRule>,
    },
    StartCompareReview {
        repo: RepoId,
        base: String,
        head: String,
        provider_id: Option<String>,
        rule: Option<ReviewRule>,
    },
    StartAgentJob {
        repo: RepoId,
        mode: AgentTaskMode,
        task: String,
        base_ref: Option<String>,
        provider_id: Option<String>,
        network_allowed: Option<bool>,
        mount_git: Option<bool>,
        test_command: Option<String>,
    },
    ReviewStatus {
        repo: RepoId,
        job_id: String,
    },
    ReviewLog {
        repo: RepoId,
        job_id: String,
        index: u32,
    },
    ExportReviewLog {
        repo: RepoId,
        job_id: String,
        path: PathBuf,
    },
    PauseReview {
        repo: RepoId,
        job_id: String,
    },
    ResumeReview {
        repo: RepoId,
        job_id: String,
    },
    ResumeReviewAtStep {
        repo: RepoId,
        job_id: String,
        index: u32,
    },
    CancelReview {
        repo: RepoId,
        job_id: String,
    },
    AgentStatus {
        repo: RepoId,
        job_id: String,
    },
    AgentLog {
        repo: RepoId,
        job_id: String,
        index: u32,
    },
    AgentDiff {
        repo: RepoId,
        job_id: String,
    },
    PauseAgent {
        repo: RepoId,
        job_id: String,
    },
    ResumeAgent {
        repo: RepoId,
        job_id: String,
    },
    AnswerAgentQuestion {
        repo: RepoId,
        job_id: String,
        question_id: String,
        answer: AgentAnswer,
    },
    CancelAgent {
        repo: RepoId,
        job_id: String,
    },
    DiscardAgent {
        repo: RepoId,
        job_id: String,
    },
    MergeAgentResult {
        repo: RepoId,
        job_id: String,
    },
    ListAgentSessions {
        repo: RepoId,
    },
    ListReviewSessions {
        repo: RepoId,
    },
    LoadReviewSession {
        repo: RepoId,
        session_id: String,
    },
    SaveReviewSessionComments {
        repo: RepoId,
        session_id: String,
        comments: Vec<ReviewComment>,
    },
    DeleteReviewSession {
        repo: RepoId,
        session_id: String,
    },
    PostReviewComments {
        repo: RepoId,
        iid: u64,
        comments: Vec<ReviewComment>,
        diff_refs: DiffRefs,
        forge: Option<ForgeKind>,
    },
    ReviewFileContents {
        repo: RepoId,
        base_sha: String,
        head_sha: String,
        path: String,
        old_path: Option<String>,
    },
    Cancel {
        request_id: RequestId,
    },
    Activity,
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandKind {
    OpenRepo,
    CloseRepo,
    ListRepos,
    RepoInfo,
    Log,
    LogPage,
    CommitDetails,
    Diff,
    WorktreeDiff,
    FileContents,
    Status,
    Refs,
    Stashes,
    StagePaths,
    UnstagePaths,
    Conflicts,
    ConflictSides,
    ResolveConflict,
    ResolveConflictSide,
    ProposeConflictFix,
    ApplyConflictFix,
    Remotes,
    RemoteStatus,
    TestRemote,
    Submodules,
    Worktrees,
    UpdateSubmodule,
    SyncSubmodules,
    AddSubmodule,
    DeinitSubmodule,
    SubmoduleLog,
    AddWorktree,
    RemoveWorktree,
    PruneWorktrees,
    LockWorktree,
    UnlockWorktree,
    MoveWorktree,
    Commit,
    Push,
    Pull,
    Fetch,
    CreateBranch,
    CheckoutBranch,
    FastForwardBranch,
    RenameBranch,
    RenameRemoteBranch,
    CreateTag,
    DeleteTag,
    StashPush,
    StashApply,
    StashPop,
    StashDrop,
    MergeBranch,
    Rebase,
    RebasePlan,
    ExecuteRebase,
    ContinueOperation,
    SkipOperation,
    DeleteBranch,
    Reset,
    CherryPick,
    Revert,
    AbortOperation,
    ReadFile,
    WriteFile,
    GetSettings,
    UpdateSettings,
    ResolveForge,
    ListAiModels,
    TestAi,
    GenerateCommitMessage,
    ListSessions,
    ReadSession,
    SaveSession,
    DeleteSession,
    ForgeTest,
    ListReviewRequests,
    GetReviewChanges,
    CompareChanges,
    EnsureReviewRefs,
    CheckoutReviewBranch,
    ApproveReview,
    StartReview,
    StartCommitReview,
    StartCompareReview,
    StartAgentJob,
    ReviewStatus,
    ReviewLog,
    ExportReviewLog,
    PauseReview,
    ResumeReview,
    ResumeReviewAtStep,
    CancelReview,
    AgentStatus,
    AgentLog,
    AgentDiff,
    PauseAgent,
    ResumeAgent,
    AnswerAgentQuestion,
    CancelAgent,
    DiscardAgent,
    MergeAgentResult,
    ListAgentSessions,
    ListReviewSessions,
    LoadReviewSession,
    SaveReviewSessionComments,
    DeleteReviewSession,
    PostReviewComments,
    ReviewFileContents,
    Cancel,
    Activity,
    Shutdown,
}

impl CommandKind {
    pub const ALL: &'static [Self] = &[
        Self::OpenRepo,
        Self::CloseRepo,
        Self::ListRepos,
        Self::RepoInfo,
        Self::Log,
        Self::LogPage,
        Self::CommitDetails,
        Self::Diff,
        Self::WorktreeDiff,
        Self::FileContents,
        Self::Status,
        Self::Refs,
        Self::Stashes,
        Self::StagePaths,
        Self::UnstagePaths,
        Self::Conflicts,
        Self::ConflictSides,
        Self::ResolveConflict,
        Self::ResolveConflictSide,
        Self::ProposeConflictFix,
        Self::ApplyConflictFix,
        Self::Remotes,
        Self::RemoteStatus,
        Self::TestRemote,
        Self::Submodules,
        Self::Worktrees,
        Self::UpdateSubmodule,
        Self::SyncSubmodules,
        Self::AddSubmodule,
        Self::DeinitSubmodule,
        Self::SubmoduleLog,
        Self::AddWorktree,
        Self::RemoveWorktree,
        Self::PruneWorktrees,
        Self::LockWorktree,
        Self::UnlockWorktree,
        Self::MoveWorktree,
        Self::Commit,
        Self::Push,
        Self::Pull,
        Self::Fetch,
        Self::CreateBranch,
        Self::CheckoutBranch,
        Self::FastForwardBranch,
        Self::RenameBranch,
        Self::RenameRemoteBranch,
        Self::CreateTag,
        Self::DeleteTag,
        Self::StashPush,
        Self::StashApply,
        Self::StashPop,
        Self::StashDrop,
        Self::MergeBranch,
        Self::Rebase,
        Self::RebasePlan,
        Self::ExecuteRebase,
        Self::ContinueOperation,
        Self::SkipOperation,
        Self::DeleteBranch,
        Self::Reset,
        Self::CherryPick,
        Self::Revert,
        Self::AbortOperation,
        Self::ReadFile,
        Self::WriteFile,
        Self::GetSettings,
        Self::UpdateSettings,
        Self::ResolveForge,
        Self::ListAiModels,
        Self::TestAi,
        Self::GenerateCommitMessage,
        Self::ListSessions,
        Self::ReadSession,
        Self::SaveSession,
        Self::DeleteSession,
        Self::ForgeTest,
        Self::ListReviewRequests,
        Self::GetReviewChanges,
        Self::CompareChanges,
        Self::EnsureReviewRefs,
        Self::CheckoutReviewBranch,
        Self::ApproveReview,
        Self::StartReview,
        Self::StartCommitReview,
        Self::StartCompareReview,
        Self::StartAgentJob,
        Self::ReviewStatus,
        Self::ReviewLog,
        Self::ExportReviewLog,
        Self::PauseReview,
        Self::ResumeReview,
        Self::ResumeReviewAtStep,
        Self::CancelReview,
        Self::AgentStatus,
        Self::AgentLog,
        Self::AgentDiff,
        Self::PauseAgent,
        Self::ResumeAgent,
        Self::AnswerAgentQuestion,
        Self::CancelAgent,
        Self::DiscardAgent,
        Self::MergeAgentResult,
        Self::ListAgentSessions,
        Self::ListReviewSessions,
        Self::LoadReviewSession,
        Self::SaveReviewSessionComments,
        Self::DeleteReviewSession,
        Self::PostReviewComments,
        Self::ReviewFileContents,
        Self::Cancel,
        Self::Activity,
        Self::Shutdown,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OpenRepo => "open repo",
            Self::CloseRepo => "close repo",
            Self::ListRepos => "list repos",
            Self::RepoInfo => "repo info",
            Self::Log => "log",
            Self::LogPage => "log page",
            Self::CommitDetails => "commit details",
            Self::Diff => "diff",
            Self::WorktreeDiff => "worktree diff",
            Self::FileContents => "file contents",
            Self::Status => "status",
            Self::Refs => "refs",
            Self::Stashes => "stashes",
            Self::StagePaths => "stage paths",
            Self::UnstagePaths => "unstage paths",
            Self::Conflicts => "conflicts",
            Self::ConflictSides => "conflict sides",
            Self::ResolveConflict => "resolve conflict",
            Self::ResolveConflictSide => "resolve conflict side",
            Self::ProposeConflictFix => "propose conflict fix",
            Self::ApplyConflictFix => "apply conflict fix",
            Self::Remotes => "remotes",
            Self::RemoteStatus => "remote status",
            Self::TestRemote => "test remote",
            Self::Submodules => "submodules",
            Self::Worktrees => "worktrees",
            Self::UpdateSubmodule => "update submodule",
            Self::SyncSubmodules => "sync submodules",
            Self::AddSubmodule => "add submodule",
            Self::DeinitSubmodule => "deinit submodule",
            Self::SubmoduleLog => "submodule log",
            Self::AddWorktree => "add worktree",
            Self::RemoveWorktree => "remove worktree",
            Self::PruneWorktrees => "prune worktrees",
            Self::LockWorktree => "lock worktree",
            Self::UnlockWorktree => "unlock worktree",
            Self::MoveWorktree => "move worktree",
            Self::Commit => "commit",
            Self::Push => "push",
            Self::Pull => "pull",
            Self::Fetch => "fetch",
            Self::CreateBranch => "create branch",
            Self::CheckoutBranch => "checkout branch",
            Self::FastForwardBranch => "fast-forward branch",
            Self::RenameBranch => "rename branch",
            Self::RenameRemoteBranch => "rename remote branch",
            Self::CreateTag => "create tag",
            Self::DeleteTag => "delete tag",
            Self::StashPush => "stash push",
            Self::StashApply => "stash apply",
            Self::StashPop => "stash pop",
            Self::StashDrop => "stash drop",
            Self::MergeBranch => "merge branch",
            Self::Rebase => "rebase",
            Self::RebasePlan => "rebase plan",
            Self::ExecuteRebase => "execute rebase",
            Self::ContinueOperation => "continue operation",
            Self::SkipOperation => "skip operation",
            Self::DeleteBranch => "delete branch",
            Self::Reset => "reset",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
            Self::AbortOperation => "abort operation",
            Self::ReadFile => "read file",
            Self::WriteFile => "write file",
            Self::GetSettings => "get settings",
            Self::UpdateSettings => "update settings",
            Self::ResolveForge => "resolve forge",
            Self::ListAiModels => "list AI models",
            Self::TestAi => "test AI",
            Self::GenerateCommitMessage => "generate commit message",
            Self::ListSessions => "list sessions",
            Self::ReadSession => "read session",
            Self::SaveSession => "save session",
            Self::DeleteSession => "delete session",
            Self::ForgeTest => "test forge",
            Self::ListReviewRequests => "list review requests",
            Self::GetReviewChanges => "get review changes",
            Self::CompareChanges => "get compare changes",
            Self::EnsureReviewRefs => "ensure review refs",
            Self::CheckoutReviewBranch => "checkout review branch",
            Self::ApproveReview => "approve review",
            Self::StartReview => "start review",
            Self::StartCommitReview => "start commit review",
            Self::StartCompareReview => "start compare review",
            Self::StartAgentJob => "start agent job",
            Self::ReviewStatus => "review status",
            Self::ReviewLog => "review log",
            Self::ExportReviewLog => "export review log",
            Self::PauseReview => "pause review",
            Self::ResumeReview => "resume review",
            Self::ResumeReviewAtStep => "resume review at step",
            Self::CancelReview => "cancel review",
            Self::AgentStatus => "agent status",
            Self::AgentLog => "agent log",
            Self::AgentDiff => "agent diff",
            Self::PauseAgent => "pause agent",
            Self::ResumeAgent => "resume agent",
            Self::AnswerAgentQuestion => "answer agent question",
            Self::CancelAgent => "cancel agent",
            Self::DiscardAgent => "discard agent",
            Self::MergeAgentResult => "merge agent result",
            Self::ListAgentSessions => "list agent sessions",
            Self::ListReviewSessions => "list review sessions",
            Self::LoadReviewSession => "load review session",
            Self::SaveReviewSessionComments => "save review session comments",
            Self::DeleteReviewSession => "delete review session",
            Self::PostReviewComments => "post review comments",
            Self::ReviewFileContents => "review file contents",
            Self::Cancel => "cancel",
            Self::Activity => "activity",
            Self::Shutdown => "shutdown",
        }
    }

    pub const fn is_user_initiated(self) -> bool {
        matches!(
            self,
            Self::OpenRepo
                | Self::Commit
                | Self::Push
                | Self::Pull
                | Self::Fetch
                | Self::CreateBranch
                | Self::CheckoutBranch
                | Self::FastForwardBranch
                | Self::RenameBranch
                | Self::RenameRemoteBranch
                | Self::CreateTag
                | Self::DeleteTag
                | Self::StashPush
                | Self::StashApply
                | Self::StashPop
                | Self::StashDrop
                | Self::StagePaths
                | Self::UnstagePaths
                | Self::ResolveConflict
                | Self::ResolveConflictSide
                | Self::ProposeConflictFix
                | Self::ApplyConflictFix
                | Self::UpdateSubmodule
                | Self::SyncSubmodules
                | Self::AddSubmodule
                | Self::DeinitSubmodule
                | Self::AddWorktree
                | Self::RemoveWorktree
                | Self::PruneWorktrees
                | Self::LockWorktree
                | Self::UnlockWorktree
                | Self::MoveWorktree
                | Self::MergeBranch
                | Self::Rebase
                | Self::ExecuteRebase
                | Self::ContinueOperation
                | Self::SkipOperation
                | Self::DeleteBranch
                | Self::Reset
                | Self::CherryPick
                | Self::Revert
                | Self::AbortOperation
                | Self::WriteFile
                | Self::UpdateSettings
                | Self::SaveSession
                | Self::DeleteSession
                | Self::CheckoutReviewBranch
                | Self::ApproveReview
                | Self::StartReview
                | Self::StartCommitReview
                | Self::StartCompareReview
                | Self::StartAgentJob
                | Self::PauseReview
                | Self::ResumeReview
                | Self::ResumeReviewAtStep
                | Self::CancelReview
                | Self::PauseAgent
                | Self::ResumeAgent
                | Self::AnswerAgentQuestion
                | Self::CancelAgent
                | Self::DiscardAgent
                | Self::MergeAgentResult
                | Self::ExportReviewLog
                | Self::SaveReviewSessionComments
                | Self::DeleteReviewSession
                | Self::PostReviewComments
                | Self::GenerateCommitMessage
                | Self::TestRemote
                | Self::Cancel
        )
    }
}

impl Command {
    pub fn kind(&self) -> CommandKind {
        match self {
            Self::OpenRepo { .. } => CommandKind::OpenRepo,
            Self::CloseRepo { .. } => CommandKind::CloseRepo,
            Self::ListRepos => CommandKind::ListRepos,
            Self::RepoInfo { .. } => CommandKind::RepoInfo,
            Self::Log { .. } => CommandKind::Log,
            Self::LogPage { .. } => CommandKind::LogPage,
            Self::CommitDetails { .. } => CommandKind::CommitDetails,
            Self::Diff { .. } => CommandKind::Diff,
            Self::WorktreeDiff { .. } => CommandKind::WorktreeDiff,
            Self::FileContents { .. } => CommandKind::FileContents,
            Self::Status { .. } => CommandKind::Status,
            Self::Refs { .. } => CommandKind::Refs,
            Self::Stashes { .. } => CommandKind::Stashes,
            Self::StagePaths { .. } => CommandKind::StagePaths,
            Self::UnstagePaths { .. } => CommandKind::UnstagePaths,
            Self::Conflicts { .. } => CommandKind::Conflicts,
            Self::ConflictSides { .. } => CommandKind::ConflictSides,
            Self::ResolveConflict { .. } => CommandKind::ResolveConflict,
            Self::ResolveConflictSide { .. } => CommandKind::ResolveConflictSide,
            Self::ProposeConflictFix { .. } => CommandKind::ProposeConflictFix,
            Self::ApplyConflictFix { .. } => CommandKind::ApplyConflictFix,
            Self::Remotes { .. } => CommandKind::Remotes,
            Self::RemoteStatus { .. } => CommandKind::RemoteStatus,
            Self::TestRemote { .. } => CommandKind::TestRemote,
            Self::Submodules { .. } => CommandKind::Submodules,
            Self::Worktrees { .. } => CommandKind::Worktrees,
            Self::UpdateSubmodule { .. } => CommandKind::UpdateSubmodule,
            Self::SyncSubmodules { .. } => CommandKind::SyncSubmodules,
            Self::AddSubmodule { .. } => CommandKind::AddSubmodule,
            Self::DeinitSubmodule { .. } => CommandKind::DeinitSubmodule,
            Self::SubmoduleLog { .. } => CommandKind::SubmoduleLog,
            Self::AddWorktree { .. } => CommandKind::AddWorktree,
            Self::RemoveWorktree { .. } => CommandKind::RemoveWorktree,
            Self::PruneWorktrees { .. } => CommandKind::PruneWorktrees,
            Self::LockWorktree { .. } => CommandKind::LockWorktree,
            Self::UnlockWorktree { .. } => CommandKind::UnlockWorktree,
            Self::MoveWorktree { .. } => CommandKind::MoveWorktree,
            Self::Commit { .. } => CommandKind::Commit,
            Self::Push { .. } => CommandKind::Push,
            Self::Pull { .. } => CommandKind::Pull,
            Self::Fetch { .. } => CommandKind::Fetch,
            Self::CreateBranch { .. } => CommandKind::CreateBranch,
            Self::CheckoutBranch { .. } => CommandKind::CheckoutBranch,
            Self::FastForwardBranch { .. } => CommandKind::FastForwardBranch,
            Self::RenameBranch { .. } => CommandKind::RenameBranch,
            Self::RenameRemoteBranch { .. } => CommandKind::RenameRemoteBranch,
            Self::CreateTag { .. } => CommandKind::CreateTag,
            Self::DeleteTag { .. } => CommandKind::DeleteTag,
            Self::StashPush { .. } => CommandKind::StashPush,
            Self::StashApply { .. } => CommandKind::StashApply,
            Self::StashPop { .. } => CommandKind::StashPop,
            Self::StashDrop { .. } => CommandKind::StashDrop,
            Self::MergeBranch { .. } => CommandKind::MergeBranch,
            Self::Rebase { .. } => CommandKind::Rebase,
            Self::RebasePlan { .. } => CommandKind::RebasePlan,
            Self::ExecuteRebase { .. } => CommandKind::ExecuteRebase,
            Self::ContinueOperation { .. } => CommandKind::ContinueOperation,
            Self::SkipOperation { .. } => CommandKind::SkipOperation,
            Self::DeleteBranch { .. } => CommandKind::DeleteBranch,
            Self::Reset { .. } => CommandKind::Reset,
            Self::CherryPick { .. } => CommandKind::CherryPick,
            Self::Revert { .. } => CommandKind::Revert,
            Self::AbortOperation { .. } => CommandKind::AbortOperation,
            Self::ReadFile { .. } => CommandKind::ReadFile,
            Self::WriteFile { .. } => CommandKind::WriteFile,
            Self::GetSettings => CommandKind::GetSettings,
            Self::UpdateSettings { .. } => CommandKind::UpdateSettings,
            Self::ResolveForge { .. } => CommandKind::ResolveForge,
            Self::ListAiModels { .. } => CommandKind::ListAiModels,
            Self::TestAi { .. } => CommandKind::TestAi,
            Self::GenerateCommitMessage { .. } => CommandKind::GenerateCommitMessage,
            Self::ListSessions { .. } => CommandKind::ListSessions,
            Self::ReadSession { .. } => CommandKind::ReadSession,
            Self::SaveSession { .. } => CommandKind::SaveSession,
            Self::DeleteSession { .. } => CommandKind::DeleteSession,
            Self::ForgeTest { .. } => CommandKind::ForgeTest,
            Self::ListReviewRequests { .. } => CommandKind::ListReviewRequests,
            Self::GetReviewChanges { .. } => CommandKind::GetReviewChanges,
            Self::CompareChanges { .. } => CommandKind::CompareChanges,
            Self::EnsureReviewRefs { .. } => CommandKind::EnsureReviewRefs,
            Self::CheckoutReviewBranch { .. } => CommandKind::CheckoutReviewBranch,
            Self::ApproveReview { .. } => CommandKind::ApproveReview,
            Self::StartReview { .. } => CommandKind::StartReview,
            Self::StartCommitReview { .. } => CommandKind::StartCommitReview,
            Self::StartCompareReview { .. } => CommandKind::StartCompareReview,
            Self::StartAgentJob { .. } => CommandKind::StartAgentJob,
            Self::ReviewStatus { .. } => CommandKind::ReviewStatus,
            Self::ReviewLog { .. } => CommandKind::ReviewLog,
            Self::ExportReviewLog { .. } => CommandKind::ExportReviewLog,
            Self::PauseReview { .. } => CommandKind::PauseReview,
            Self::ResumeReview { .. } => CommandKind::ResumeReview,
            Self::ResumeReviewAtStep { .. } => CommandKind::ResumeReviewAtStep,
            Self::CancelReview { .. } => CommandKind::CancelReview,
            Self::AgentStatus { .. } => CommandKind::AgentStatus,
            Self::AgentLog { .. } => CommandKind::AgentLog,
            Self::AgentDiff { .. } => CommandKind::AgentDiff,
            Self::PauseAgent { .. } => CommandKind::PauseAgent,
            Self::ResumeAgent { .. } => CommandKind::ResumeAgent,
            Self::AnswerAgentQuestion { .. } => CommandKind::AnswerAgentQuestion,
            Self::CancelAgent { .. } => CommandKind::CancelAgent,
            Self::DiscardAgent { .. } => CommandKind::DiscardAgent,
            Self::MergeAgentResult { .. } => CommandKind::MergeAgentResult,
            Self::ListAgentSessions { .. } => CommandKind::ListAgentSessions,
            Self::ListReviewSessions { .. } => CommandKind::ListReviewSessions,
            Self::LoadReviewSession { .. } => CommandKind::LoadReviewSession,
            Self::SaveReviewSessionComments { .. } => CommandKind::SaveReviewSessionComments,
            Self::DeleteReviewSession { .. } => CommandKind::DeleteReviewSession,
            Self::PostReviewComments { .. } => CommandKind::PostReviewComments,
            Self::ReviewFileContents { .. } => CommandKind::ReviewFileContents,
            Self::Cancel { .. } => CommandKind::Cancel,
            Self::Activity => CommandKind::Activity,
            Self::Shutdown => CommandKind::Shutdown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{GitHubPatch, GitLabPatch, ProviderPatch, SettingsPatch};

    #[test]
    fn debug_does_not_leak_secrets() {
        let command = Command::UpdateSettings {
            patch: Box::new(SettingsPatch {
                ai: Some(crate::settings::AiSettingsPatch {
                    providers: Some(vec![ProviderPatch {
                        api_key: Some("sk-super-secret".to_owned()),
                        ..ProviderPatch::default()
                    }]),
                    ..Default::default()
                }),
                gitlab: Some(GitLabPatch {
                    token: Some("gitlab-secret".to_owned()),
                    ..GitLabPatch::default()
                }),
                github: Some(GitHubPatch {
                    token: Some("github-secret".to_owned()),
                    ..GitHubPatch::default()
                }),
                ..SettingsPatch::default()
            }),
        };

        let debug = format!("{command:?}");
        assert!(!debug.contains("sk-super-secret"), "{debug}");
        assert!(!debug.contains("gitlab-secret"), "{debug}");
        assert!(!debug.contains("github-secret"), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
    }
}

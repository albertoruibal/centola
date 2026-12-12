use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::agent::{AgentJob, AgentPromptStep};
use crate::commands::{CommandKind, RequestId};
use crate::models::{
    ActivitySnapshot, Commit, GitError, RefInfo, RepoId, RepoInfo, RepoStatus, StashEntry,
};
use crate::models::{OperationKind, ResetMode};
use crate::settings::PublicSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResultKind {
    RepoOpened,
    RepoClosed,
    RepoList,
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
    PathsStaged,
    PathsUnstaged,
    Conflicts,
    ConflictSides,
    ConflictResolved,
    ConflictSideResolved,
    ConflictFixProposed,
    ConflictFixApplied,
    Remotes,
    RemoteStatus,
    RemoteTested,
    Submodules,
    Worktrees,
    SubmoduleUpdated,
    SubmodulesSynced,
    SubmoduleAdded,
    SubmoduleDeinitialized,
    SubmoduleLog,
    WorktreeAdded,
    WorktreeRemoved,
    WorktreesPruned,
    WorktreeLocked,
    WorktreeUnlocked,
    WorktreeMoved,
    CommitCreated,
    PushCompleted,
    PullCompleted,
    FetchCompleted,
    BranchCreated,
    BranchCheckedOut,
    BranchFastForwarded,
    BranchRenamed,
    RemoteBranchRenamed,
    TagCreated,
    TagDeleted,
    StashCreated,
    StashApplied,
    StashPopped,
    StashDropped,
    MergeCompleted,
    RebaseStarted,
    RebasePlan,
    RebaseExecuted,
    OperationContinued,
    OperationSkipped,
    BranchDeleted,
    ResetCompleted,
    CherryPickCompleted,
    RevertCompleted,
    OperationAborted,
    FileContent,
    FileSaved,
    SettingsLoaded,
    SettingsUpdated,
    ForgeResolved,
    AiModels,
    AiTested,
    CommitMessage,
    Sessions,
    SessionLoaded,
    SessionSaved,
    SessionDeleted,
    ForgeTested,
    ReviewRequests,
    ReviewChanges,
    ReviewRefsEnsured,
    ReviewBranchCheckedOut,
    ReviewApproved,
    ReviewStarted,
    ReviewStartedWithChanges,
    ReviewStatus,
    ReviewLog,
    ReviewLogExported,
    ReviewPaused,
    ReviewResumed,
    ReviewCancelled,
    ReviewSessions,
    ReviewSessionLoaded,
    ReviewSessionSaved,
    ReviewSessionDeleted,
    ReviewPosted,
    ReviewFileContents,
    AgentStarted,
    AgentStatus,
    AgentLog,
    AgentDiff,
    AgentPaused,
    AgentResumed,
    AgentAnswered,
    AgentCancelled,
    AgentDiscarded,
    AgentMerged,
    AgentSessions,
    Cancel,
    Activity,
    Shutdown,
}

impl ResultKind {
    pub const ALL: &'static [Self] = &[
        Self::RepoOpened,
        Self::RepoClosed,
        Self::RepoList,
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
        Self::PathsStaged,
        Self::PathsUnstaged,
        Self::Conflicts,
        Self::ConflictSides,
        Self::ConflictResolved,
        Self::ConflictSideResolved,
        Self::ConflictFixProposed,
        Self::ConflictFixApplied,
        Self::Remotes,
        Self::RemoteStatus,
        Self::RemoteTested,
        Self::Submodules,
        Self::Worktrees,
        Self::SubmoduleUpdated,
        Self::SubmodulesSynced,
        Self::SubmoduleAdded,
        Self::SubmoduleDeinitialized,
        Self::SubmoduleLog,
        Self::WorktreeAdded,
        Self::WorktreeRemoved,
        Self::WorktreesPruned,
        Self::WorktreeLocked,
        Self::WorktreeUnlocked,
        Self::WorktreeMoved,
        Self::CommitCreated,
        Self::PushCompleted,
        Self::PullCompleted,
        Self::FetchCompleted,
        Self::BranchCreated,
        Self::BranchCheckedOut,
        Self::BranchFastForwarded,
        Self::BranchRenamed,
        Self::RemoteBranchRenamed,
        Self::TagCreated,
        Self::TagDeleted,
        Self::StashCreated,
        Self::StashApplied,
        Self::StashPopped,
        Self::StashDropped,
        Self::MergeCompleted,
        Self::RebaseStarted,
        Self::RebasePlan,
        Self::RebaseExecuted,
        Self::OperationContinued,
        Self::OperationSkipped,
        Self::BranchDeleted,
        Self::ResetCompleted,
        Self::CherryPickCompleted,
        Self::RevertCompleted,
        Self::OperationAborted,
        Self::FileContent,
        Self::FileSaved,
        Self::SettingsLoaded,
        Self::SettingsUpdated,
        Self::ForgeResolved,
        Self::AiModels,
        Self::AiTested,
        Self::CommitMessage,
        Self::Sessions,
        Self::SessionLoaded,
        Self::SessionSaved,
        Self::SessionDeleted,
        Self::ForgeTested,
        Self::ReviewRequests,
        Self::ReviewChanges,
        Self::ReviewRefsEnsured,
        Self::ReviewBranchCheckedOut,
        Self::ReviewApproved,
        Self::ReviewStarted,
        Self::ReviewStartedWithChanges,
        Self::ReviewStatus,
        Self::ReviewLog,
        Self::ReviewLogExported,
        Self::ReviewPaused,
        Self::ReviewResumed,
        Self::ReviewCancelled,
        Self::ReviewSessions,
        Self::ReviewSessionLoaded,
        Self::ReviewSessionSaved,
        Self::ReviewSessionDeleted,
        Self::ReviewPosted,
        Self::ReviewFileContents,
        Self::AgentStarted,
        Self::AgentStatus,
        Self::AgentLog,
        Self::AgentDiff,
        Self::AgentPaused,
        Self::AgentResumed,
        Self::AgentAnswered,
        Self::AgentCancelled,
        Self::AgentDiscarded,
        Self::AgentMerged,
        Self::AgentSessions,
        Self::Cancel,
        Self::Activity,
        Self::Shutdown,
    ];
}

#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CommandResult {
    RepoOpened {
        repo: RepoInfo,
    },
    RepoClosed {
        repo: RepoId,
    },
    RepoList {
        repos: Vec<RepoInfo>,
    },
    RepoInfo {
        repo: RepoInfo,
    },
    Log {
        commits: Vec<Commit>,
    },
    LogPage {
        commits: Vec<Commit>,
        skip: u32,
        done: bool,
    },
    CommitDetails {
        details: crate::models::CommitDetails,
    },
    Diff {
        path: String,
        patch: String,
    },
    WorktreeDiff {
        path: String,
        patch: String,
    },
    FileContents {
        contents: crate::models::FileContents,
    },
    Status {
        status: RepoStatus,
    },
    Refs {
        refs: Vec<RefInfo>,
    },
    Stashes {
        stashes: Vec<StashEntry>,
    },
    PathsStaged {
        paths: Vec<String>,
    },
    PathsUnstaged {
        paths: Vec<String>,
    },
    Conflicts {
        conflicts: Vec<crate::models::ConflictEntry>,
    },
    ConflictSides {
        sides: crate::models::ConflictSides,
    },
    ConflictResolved {
        path: String,
    },
    ConflictSideResolved {
        path: String,
    },
    ConflictFixProposed {
        fix: crate::models::AiConflictFix,
    },
    ConflictFixApplied {
        path: String,
    },
    Remotes {
        remotes: Vec<crate::models::RemoteInfo>,
    },
    RemoteStatus {
        status: crate::models::RemoteStatus,
    },
    RemoteTested,
    Submodules {
        submodules: Vec<crate::models::SubmoduleInfo>,
    },
    Worktrees {
        worktrees: Vec<crate::models::WorktreeInfo>,
    },
    SubmoduleUpdated {
        path: Option<String>,
    },
    SubmodulesSynced,
    SubmoduleAdded {
        path: Option<String>,
    },
    SubmoduleDeinitialized {
        path: String,
    },
    SubmoduleLog {
        path: String,
        commits: Vec<Commit>,
    },
    WorktreeAdded {
        path: std::path::PathBuf,
        branch: String,
    },
    WorktreeRemoved {
        path: std::path::PathBuf,
    },
    WorktreesPruned,
    WorktreeLocked {
        path: std::path::PathBuf,
    },
    WorktreeUnlocked {
        path: std::path::PathBuf,
    },
    WorktreeMoved {
        path: std::path::PathBuf,
        to: std::path::PathBuf,
    },
    CommitCreated {
        id: String,
    },
    PushCompleted,
    PullCompleted {
        auto_stashed: bool,
        reapply_warning: Option<String>,
    },
    FetchCompleted,
    BranchCreated {
        name: String,
    },
    BranchCheckedOut {
        branch: String,
        auto_stashed: bool,
        reapply_warning: Option<String>,
    },
    BranchFastForwarded {
        branch: String,
        target: String,
        updated: bool,
    },
    BranchRenamed {
        name: String,
        new_name: String,
    },
    RemoteBranchRenamed {
        remote: String,
        name: String,
        new_name: String,
    },
    TagCreated {
        name: String,
    },
    TagDeleted {
        name: String,
    },
    StashCreated,
    StashApplied {
        selector: String,
    },
    StashPopped {
        selector: String,
    },
    StashDropped {
        selector: String,
    },
    MergeCompleted {
        branch: String,
    },
    RebaseStarted {
        upstream: String,
    },
    RebasePlan {
        plan: crate::models::RebasePlan,
    },
    RebaseExecuted {
        output: String,
    },
    OperationContinued {
        operation: OperationKind,
    },
    OperationSkipped {
        operation: OperationKind,
    },
    BranchDeleted {
        name: String,
    },
    ResetCompleted {
        target: String,
        mode: ResetMode,
    },
    CherryPickCompleted {
        id: String,
    },
    RevertCompleted {
        id: String,
    },
    OperationAborted {
        operation: OperationKind,
    },
    FileContent {
        path: String,
        content: String,
    },
    FileSaved {
        path: String,
    },
    SettingsLoaded {
        settings: PublicSettings,
    },
    SettingsUpdated {
        settings: PublicSettings,
    },
    ForgeResolved {
        forge: crate::settings::ForgeInfo,
    },
    AiModels {
        models: Vec<crate::settings::AiModelInfo>,
    },
    AiTested {
        reply: String,
    },
    CommitMessage {
        message: String,
    },
    Sessions {
        sessions: Vec<crate::sessions::StoredSession>,
    },
    SessionLoaded {
        session: Option<crate::sessions::StoredSession>,
    },
    SessionSaved {
        id: String,
    },
    SessionDeleted {
        id: String,
        deleted: bool,
    },
    ForgeTested {
        username: String,
    },
    ReviewRequests {
        requests: Vec<crate::review::ReviewRequest>,
    },
    ReviewChanges {
        changes: crate::review::ReviewChanges,
    },
    ReviewRefsEnsured {
        fetched: bool,
    },
    ReviewBranchCheckedOut {
        branch: String,
        message: String,
    },
    ReviewApproved,
    ReviewStarted {
        job: crate::review::ReviewJob,
    },
    ReviewStartedWithChanges {
        job: crate::review::ReviewJob,
        changes: crate::review::ReviewChanges,
    },
    #[serde(rename = "review_status", alias = "review_status_result")]
    ReviewStatus {
        job: crate::review::ReviewJob,
    },
    #[serde(rename = "review_log", alias = "review_log_result")]
    ReviewLog {
        prompt: crate::review::ReviewPromptStep,
    },
    ReviewLogExported {
        path: PathBuf,
        bytes: u64,
    },
    ReviewPaused {
        paused: bool,
    },
    ReviewResumed {
        job: crate::review::ReviewJob,
    },
    ReviewCancelled {
        cancelled: bool,
    },
    ReviewSessions {
        sessions: Vec<crate::review::ReviewSession>,
    },
    ReviewSessionLoaded {
        view: crate::review::ReviewSessionView,
    },
    ReviewSessionSaved {
        saved: bool,
    },
    ReviewSessionDeleted {
        deleted: bool,
    },
    ReviewPosted {
        results: Vec<crate::review::ReviewPostResult>,
    },
    ReviewFileContents {
        contents: crate::models::FileContents,
    },
    AgentStarted {
        job: AgentJob,
    },
    AgentStatus {
        job: AgentJob,
    },
    AgentLog {
        prompt: AgentPromptStep,
    },
    AgentDiff {
        patch: String,
    },
    AgentPaused {
        paused: bool,
    },
    AgentResumed {
        job: AgentJob,
    },
    AgentAnswered {
        answered: bool,
    },
    AgentCancelled {
        cancelled: bool,
    },
    AgentDiscarded {
        discarded: bool,
    },
    AgentMerged {
        merged: bool,
    },
    AgentSessions {
        sessions: Vec<AgentJob>,
    },
    Activity {
        activity: ActivitySnapshot,
    },
    Shutdown,
}

impl CommandResult {
    pub fn kind(&self) -> ResultKind {
        match self {
            Self::RepoOpened { .. } => ResultKind::RepoOpened,
            Self::RepoClosed { .. } => ResultKind::RepoClosed,
            Self::RepoList { .. } => ResultKind::RepoList,
            Self::RepoInfo { .. } => ResultKind::RepoInfo,
            Self::Log { .. } => ResultKind::Log,
            Self::LogPage { .. } => ResultKind::LogPage,
            Self::CommitDetails { .. } => ResultKind::CommitDetails,
            Self::Diff { .. } => ResultKind::Diff,
            Self::WorktreeDiff { .. } => ResultKind::WorktreeDiff,
            Self::FileContents { .. } => ResultKind::FileContents,
            Self::Status { .. } => ResultKind::Status,
            Self::Refs { .. } => ResultKind::Refs,
            Self::Stashes { .. } => ResultKind::Stashes,
            Self::PathsStaged { .. } => ResultKind::PathsStaged,
            Self::PathsUnstaged { .. } => ResultKind::PathsUnstaged,
            Self::Conflicts { .. } => ResultKind::Conflicts,
            Self::ConflictSides { .. } => ResultKind::ConflictSides,
            Self::ConflictResolved { .. } => ResultKind::ConflictResolved,
            Self::ConflictSideResolved { .. } => ResultKind::ConflictSideResolved,
            Self::ConflictFixProposed { .. } => ResultKind::ConflictFixProposed,
            Self::ConflictFixApplied { .. } => ResultKind::ConflictFixApplied,
            Self::Remotes { .. } => ResultKind::Remotes,
            Self::RemoteStatus { .. } => ResultKind::RemoteStatus,
            Self::RemoteTested => ResultKind::RemoteTested,
            Self::Submodules { .. } => ResultKind::Submodules,
            Self::Worktrees { .. } => ResultKind::Worktrees,
            Self::SubmoduleUpdated { .. } => ResultKind::SubmoduleUpdated,
            Self::SubmodulesSynced => ResultKind::SubmodulesSynced,
            Self::SubmoduleAdded { .. } => ResultKind::SubmoduleAdded,
            Self::SubmoduleDeinitialized { .. } => ResultKind::SubmoduleDeinitialized,
            Self::SubmoduleLog { .. } => ResultKind::SubmoduleLog,
            Self::WorktreeAdded { .. } => ResultKind::WorktreeAdded,
            Self::WorktreeRemoved { .. } => ResultKind::WorktreeRemoved,
            Self::WorktreesPruned => ResultKind::WorktreesPruned,
            Self::WorktreeLocked { .. } => ResultKind::WorktreeLocked,
            Self::WorktreeUnlocked { .. } => ResultKind::WorktreeUnlocked,
            Self::WorktreeMoved { .. } => ResultKind::WorktreeMoved,
            Self::CommitCreated { .. } => ResultKind::CommitCreated,
            Self::PushCompleted => ResultKind::PushCompleted,
            Self::PullCompleted { .. } => ResultKind::PullCompleted,
            Self::FetchCompleted => ResultKind::FetchCompleted,
            Self::BranchCreated { .. } => ResultKind::BranchCreated,
            Self::BranchCheckedOut { .. } => ResultKind::BranchCheckedOut,
            Self::BranchFastForwarded { .. } => ResultKind::BranchFastForwarded,
            Self::BranchRenamed { .. } => ResultKind::BranchRenamed,
            Self::RemoteBranchRenamed { .. } => ResultKind::RemoteBranchRenamed,
            Self::TagCreated { .. } => ResultKind::TagCreated,
            Self::TagDeleted { .. } => ResultKind::TagDeleted,
            Self::StashCreated => ResultKind::StashCreated,
            Self::StashApplied { .. } => ResultKind::StashApplied,
            Self::StashPopped { .. } => ResultKind::StashPopped,
            Self::StashDropped { .. } => ResultKind::StashDropped,
            Self::MergeCompleted { .. } => ResultKind::MergeCompleted,
            Self::RebaseStarted { .. } => ResultKind::RebaseStarted,
            Self::RebasePlan { .. } => ResultKind::RebasePlan,
            Self::RebaseExecuted { .. } => ResultKind::RebaseExecuted,
            Self::OperationContinued { .. } => ResultKind::OperationContinued,
            Self::OperationSkipped { .. } => ResultKind::OperationSkipped,
            Self::BranchDeleted { .. } => ResultKind::BranchDeleted,
            Self::ResetCompleted { .. } => ResultKind::ResetCompleted,
            Self::CherryPickCompleted { .. } => ResultKind::CherryPickCompleted,
            Self::RevertCompleted { .. } => ResultKind::RevertCompleted,
            Self::OperationAborted { .. } => ResultKind::OperationAborted,
            Self::FileContent { .. } => ResultKind::FileContent,
            Self::FileSaved { .. } => ResultKind::FileSaved,
            Self::SettingsLoaded { .. } => ResultKind::SettingsLoaded,
            Self::SettingsUpdated { .. } => ResultKind::SettingsUpdated,
            Self::ForgeResolved { .. } => ResultKind::ForgeResolved,
            Self::AiModels { .. } => ResultKind::AiModels,
            Self::AiTested { .. } => ResultKind::AiTested,
            Self::CommitMessage { .. } => ResultKind::CommitMessage,
            Self::Sessions { .. } => ResultKind::Sessions,
            Self::SessionLoaded { .. } => ResultKind::SessionLoaded,
            Self::SessionSaved { .. } => ResultKind::SessionSaved,
            Self::SessionDeleted { .. } => ResultKind::SessionDeleted,
            Self::ForgeTested { .. } => ResultKind::ForgeTested,
            Self::ReviewRequests { .. } => ResultKind::ReviewRequests,
            Self::ReviewChanges { .. } => ResultKind::ReviewChanges,
            Self::ReviewRefsEnsured { .. } => ResultKind::ReviewRefsEnsured,
            Self::ReviewBranchCheckedOut { .. } => ResultKind::ReviewBranchCheckedOut,
            Self::ReviewApproved => ResultKind::ReviewApproved,
            Self::ReviewStarted { .. } => ResultKind::ReviewStarted,
            Self::ReviewStartedWithChanges { .. } => ResultKind::ReviewStartedWithChanges,
            Self::ReviewStatus { .. } => ResultKind::ReviewStatus,
            Self::ReviewLog { .. } => ResultKind::ReviewLog,
            Self::ReviewLogExported { .. } => ResultKind::ReviewLogExported,
            Self::ReviewPaused { .. } => ResultKind::ReviewPaused,
            Self::ReviewResumed { .. } => ResultKind::ReviewResumed,
            Self::ReviewCancelled { .. } => ResultKind::ReviewCancelled,
            Self::ReviewSessions { .. } => ResultKind::ReviewSessions,
            Self::ReviewSessionLoaded { .. } => ResultKind::ReviewSessionLoaded,
            Self::ReviewSessionSaved { .. } => ResultKind::ReviewSessionSaved,
            Self::ReviewSessionDeleted { .. } => ResultKind::ReviewSessionDeleted,
            Self::ReviewPosted { .. } => ResultKind::ReviewPosted,
            Self::ReviewFileContents { .. } => ResultKind::ReviewFileContents,
            Self::AgentStarted { .. } => ResultKind::AgentStarted,
            Self::AgentStatus { .. } => ResultKind::AgentStatus,
            Self::AgentLog { .. } => ResultKind::AgentLog,
            Self::AgentDiff { .. } => ResultKind::AgentDiff,
            Self::AgentPaused { .. } => ResultKind::AgentPaused,
            Self::AgentResumed { .. } => ResultKind::AgentResumed,
            Self::AgentAnswered { .. } => ResultKind::AgentAnswered,
            Self::AgentCancelled { .. } => ResultKind::AgentCancelled,
            Self::AgentDiscarded { .. } => ResultKind::AgentDiscarded,
            Self::AgentMerged { .. } => ResultKind::AgentMerged,
            Self::AgentSessions { .. } => ResultKind::AgentSessions,
            Self::Activity { .. } => ResultKind::Activity,
            Self::Shutdown => ResultKind::Shutdown,
        }
    }
}

impl CommandKind {
    pub const fn result_kind(self) -> ResultKind {
        match self {
            Self::OpenRepo => ResultKind::RepoOpened,
            Self::CloseRepo => ResultKind::RepoClosed,
            Self::ListRepos => ResultKind::RepoList,
            Self::RepoInfo => ResultKind::RepoInfo,
            Self::Log => ResultKind::Log,
            Self::LogPage => ResultKind::LogPage,
            Self::CommitDetails => ResultKind::CommitDetails,
            Self::Diff => ResultKind::Diff,
            Self::WorktreeDiff => ResultKind::WorktreeDiff,
            Self::FileContents => ResultKind::FileContents,
            Self::Status => ResultKind::Status,
            Self::Refs => ResultKind::Refs,
            Self::Stashes => ResultKind::Stashes,
            Self::StagePaths => ResultKind::PathsStaged,
            Self::UnstagePaths => ResultKind::PathsUnstaged,
            Self::Conflicts => ResultKind::Conflicts,
            Self::ConflictSides => ResultKind::ConflictSides,
            Self::ResolveConflict => ResultKind::ConflictResolved,
            Self::ResolveConflictSide => ResultKind::ConflictSideResolved,
            Self::ProposeConflictFix => ResultKind::ConflictFixProposed,
            Self::ApplyConflictFix => ResultKind::ConflictFixApplied,
            Self::Remotes => ResultKind::Remotes,
            Self::RemoteStatus => ResultKind::RemoteStatus,
            Self::TestRemote => ResultKind::RemoteTested,
            Self::Submodules => ResultKind::Submodules,
            Self::Worktrees => ResultKind::Worktrees,
            Self::UpdateSubmodule => ResultKind::SubmoduleUpdated,
            Self::SyncSubmodules => ResultKind::SubmodulesSynced,
            Self::AddSubmodule => ResultKind::SubmoduleAdded,
            Self::DeinitSubmodule => ResultKind::SubmoduleDeinitialized,
            Self::SubmoduleLog => ResultKind::SubmoduleLog,
            Self::AddWorktree => ResultKind::WorktreeAdded,
            Self::RemoveWorktree => ResultKind::WorktreeRemoved,
            Self::PruneWorktrees => ResultKind::WorktreesPruned,
            Self::LockWorktree => ResultKind::WorktreeLocked,
            Self::UnlockWorktree => ResultKind::WorktreeUnlocked,
            Self::MoveWorktree => ResultKind::WorktreeMoved,
            Self::Commit => ResultKind::CommitCreated,
            Self::Push => ResultKind::PushCompleted,
            Self::Pull => ResultKind::PullCompleted,
            Self::Fetch => ResultKind::FetchCompleted,
            Self::CreateBranch => ResultKind::BranchCreated,
            Self::CheckoutBranch => ResultKind::BranchCheckedOut,
            Self::FastForwardBranch => ResultKind::BranchFastForwarded,
            Self::RenameBranch => ResultKind::BranchRenamed,
            Self::RenameRemoteBranch => ResultKind::RemoteBranchRenamed,
            Self::CreateTag => ResultKind::TagCreated,
            Self::DeleteTag => ResultKind::TagDeleted,
            Self::StashPush => ResultKind::StashCreated,
            Self::StashApply => ResultKind::StashApplied,
            Self::StashPop => ResultKind::StashPopped,
            Self::StashDrop => ResultKind::StashDropped,
            Self::MergeBranch => ResultKind::MergeCompleted,
            Self::Rebase => ResultKind::RebaseStarted,
            Self::RebasePlan => ResultKind::RebasePlan,
            Self::ExecuteRebase => ResultKind::RebaseExecuted,
            Self::ContinueOperation => ResultKind::OperationContinued,
            Self::SkipOperation => ResultKind::OperationSkipped,
            Self::DeleteBranch => ResultKind::BranchDeleted,
            Self::Reset => ResultKind::ResetCompleted,
            Self::CherryPick => ResultKind::CherryPickCompleted,
            Self::Revert => ResultKind::RevertCompleted,
            Self::AbortOperation => ResultKind::OperationAborted,
            Self::ReadFile => ResultKind::FileContent,
            Self::WriteFile => ResultKind::FileSaved,
            Self::GetSettings => ResultKind::SettingsLoaded,
            Self::UpdateSettings => ResultKind::SettingsUpdated,
            Self::ResolveForge => ResultKind::ForgeResolved,
            Self::ListAiModels => ResultKind::AiModels,
            Self::TestAi => ResultKind::AiTested,
            Self::GenerateCommitMessage => ResultKind::CommitMessage,
            Self::ListSessions => ResultKind::Sessions,
            Self::ReadSession => ResultKind::SessionLoaded,
            Self::SaveSession => ResultKind::SessionSaved,
            Self::DeleteSession => ResultKind::SessionDeleted,
            Self::ForgeTest => ResultKind::ForgeTested,
            Self::ListReviewRequests => ResultKind::ReviewRequests,
            Self::GetReviewChanges => ResultKind::ReviewChanges,
            Self::CompareChanges => ResultKind::ReviewChanges,
            Self::EnsureReviewRefs => ResultKind::ReviewRefsEnsured,
            Self::CheckoutReviewBranch => ResultKind::ReviewBranchCheckedOut,
            Self::ApproveReview => ResultKind::ReviewApproved,
            Self::StartReview => ResultKind::ReviewStarted,
            Self::StartCommitReview => ResultKind::ReviewStartedWithChanges,
            Self::StartCompareReview => ResultKind::ReviewStartedWithChanges,
            Self::StartAgentJob => ResultKind::AgentStarted,
            Self::ReviewStatus => ResultKind::ReviewStatus,
            Self::ReviewLog => ResultKind::ReviewLog,
            Self::ExportReviewLog => ResultKind::ReviewLogExported,
            Self::PauseReview => ResultKind::ReviewPaused,
            Self::ResumeReview => ResultKind::ReviewResumed,
            Self::ResumeReviewAtStep => ResultKind::ReviewResumed,
            Self::CancelReview => ResultKind::ReviewCancelled,
            Self::AgentStatus => ResultKind::AgentStatus,
            Self::AgentLog => ResultKind::AgentLog,
            Self::AgentDiff => ResultKind::AgentDiff,
            Self::PauseAgent => ResultKind::AgentPaused,
            Self::ResumeAgent => ResultKind::AgentResumed,
            Self::AnswerAgentQuestion => ResultKind::AgentAnswered,
            Self::CancelAgent => ResultKind::AgentCancelled,
            Self::DiscardAgent => ResultKind::AgentDiscarded,
            Self::MergeAgentResult => ResultKind::AgentMerged,
            Self::ListAgentSessions => ResultKind::AgentSessions,
            Self::ListReviewSessions => ResultKind::ReviewSessions,
            Self::LoadReviewSession => ResultKind::ReviewSessionLoaded,
            Self::SaveReviewSessionComments => ResultKind::ReviewSessionSaved,
            Self::DeleteReviewSession => ResultKind::ReviewSessionDeleted,
            Self::PostReviewComments => ResultKind::ReviewPosted,
            Self::ReviewFileContents => ResultKind::ReviewFileContents,
            Self::Cancel => ResultKind::Cancel,
            Self::Activity => ResultKind::Activity,
            Self::Shutdown => ResultKind::Shutdown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
    pub detail: String,
}

impl ErrorPayload {
    pub fn new(
        code: impl Into<String>,
        message: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            detail: detail.into(),
        }
    }
}

impl From<GitError> for ErrorPayload {
    fn from(error: GitError) -> Self {
        let detail = if error.stderr.is_empty() {
            format!("exit code: {}", error.code)
        } else {
            format!("{}\nexit code: {}", error.stderr, error.code)
        };
        Self::new("git_error", error.message, detail)
    }
}

#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum Event {
    CommandCompleted {
        request_id: RequestId,
        result: CommandResult,
    },
    CommandFailed {
        request_id: RequestId,
        command: CommandKind,
        error: ErrorPayload,
    },
    Progress {
        request_id: Option<RequestId>,
        operation: String,
        message: String,
    },
    Log {
        level: LogLevel,
        message: String,
    },
    ActivityChanged {
        activity: ActivitySnapshot,
    },
    RepoChanged {
        repo: RepoId,
    },
    ShutdownRequested,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use super::*;
    use crate::commands::Command;
    use crate::models::RepoId;

    fn sample_commands() -> Vec<Command> {
        vec![
            Command::OpenRepo {
                path: PathBuf::from("/tmp/repo"),
            },
            Command::CloseRepo { repo: RepoId(1) },
            Command::ListRepos,
            Command::RepoInfo { repo: RepoId(1) },
            Command::Log {
                repo: RepoId(1),
                limit: 50,
            },
            Command::LogPage {
                repo: RepoId(1),
                skip: 0,
                limit: 50,
            },
            Command::CommitDetails {
                repo: RepoId(1),
                id: "abc".to_owned(),
            },
            Command::Diff {
                repo: RepoId(1),
                id: "abc".to_owned(),
                path: "README.md".to_owned(),
            },
            Command::WorktreeDiff {
                repo: RepoId(1),
                path: "README.md".to_owned(),
                old_path: None,
            },
            Command::FileContents {
                repo: RepoId(1),
                hash: Some("abc".to_owned()),
                path: "README.md".to_owned(),
                old_path: None,
            },
            Command::Status { repo: RepoId(1) },
            Command::Refs { repo: RepoId(1) },
            Command::Stashes { repo: RepoId(1) },
            Command::StagePaths {
                repo: RepoId(1),
                paths: vec!["README.md".to_owned()],
            },
            Command::UnstagePaths {
                repo: RepoId(1),
                paths: vec!["README.md".to_owned()],
            },
            Command::Conflicts { repo: RepoId(1) },
            Command::ConflictSides {
                repo: RepoId(1),
                path: "README.md".to_owned(),
            },
            Command::ResolveConflict {
                repo: RepoId(1),
                path: "README.md".to_owned(),
                content: "resolved".to_owned(),
            },
            Command::ResolveConflictSide {
                repo: RepoId(1),
                path: "README.md".to_owned(),
                side: crate::models::ConflictResolution::Ours,
            },
            Command::ProposeConflictFix {
                repo: RepoId(1),
                path: "README.md".to_owned(),
                provider_id: None,
            },
            Command::ApplyConflictFix {
                repo: RepoId(1),
                path: "README.md".to_owned(),
                kind: crate::models::ConflictFixKind::Content,
                content: Some("merged".to_owned()),
            },
            Command::Remotes { repo: RepoId(1) },
            Command::RemoteStatus { repo: RepoId(1) },
            Command::TestRemote {
                repo: RepoId(1),
                remote: "origin".to_owned(),
            },
            Command::Submodules { repo: RepoId(1) },
            Command::Worktrees { repo: RepoId(1) },
            Command::UpdateSubmodule {
                repo: RepoId(1),
                path: Some("vendor/lib".to_owned()),
                remote: false,
                init: true,
            },
            Command::SyncSubmodules { repo: RepoId(1) },
            Command::AddSubmodule {
                repo: RepoId(1),
                url: "https://example.com/lib.git".to_owned(),
                path: Some("vendor/lib".to_owned()),
                branch: None,
            },
            Command::DeinitSubmodule {
                repo: RepoId(1),
                path: "vendor/lib".to_owned(),
                force: true,
            },
            Command::SubmoduleLog {
                repo: RepoId(1),
                path: "vendor/lib".to_owned(),
                limit: 10,
            },
            Command::AddWorktree {
                repo: RepoId(1),
                path: PathBuf::from("/tmp/worktree"),
                branch: "topic".to_owned(),
                create_branch: false,
            },
            Command::RemoveWorktree {
                repo: RepoId(1),
                path: PathBuf::from("/tmp/worktree"),
                force: false,
            },
            Command::PruneWorktrees { repo: RepoId(1) },
            Command::LockWorktree {
                repo: RepoId(1),
                path: PathBuf::from("/tmp/worktree"),
                reason: Some("busy".to_owned()),
            },
            Command::UnlockWorktree {
                repo: RepoId(1),
                path: PathBuf::from("/tmp/worktree"),
            },
            Command::MoveWorktree {
                repo: RepoId(1),
                path: PathBuf::from("/tmp/worktree"),
                to: PathBuf::from("/tmp/worktree-moved"),
            },
            Command::Commit {
                repo: RepoId(1),
                message: "message".to_owned(),
                all: true,
            },
            Command::Push {
                repo: RepoId(1),
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
                set_upstream: true,
                force_with_lease: false,
            },
            Command::Pull {
                repo: RepoId(1),
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
            },
            Command::Fetch { repo: RepoId(1) },
            Command::CreateBranch {
                repo: RepoId(1),
                name: "topic".to_owned(),
                start_point: None,
            },
            Command::CheckoutBranch {
                repo: RepoId(1),
                name: "topic".to_owned(),
                remote: false,
                update: false,
            },
            Command::FastForwardBranch {
                repo: RepoId(1),
                name: "topic".to_owned(),
                target: "origin/topic".to_owned(),
            },
            Command::RenameBranch {
                repo: RepoId(1),
                name: "topic".to_owned(),
                new_name: "renamed".to_owned(),
            },
            Command::RenameRemoteBranch {
                repo: RepoId(1),
                remote: "origin".to_owned(),
                name: "topic".to_owned(),
                new_name: "renamed".to_owned(),
            },
            Command::CreateTag {
                repo: RepoId(1),
                name: "v1".to_owned(),
                target: None,
            },
            Command::DeleteTag {
                repo: RepoId(1),
                name: "v1".to_owned(),
            },
            Command::StashPush {
                repo: RepoId(1),
                message: "WIP".to_owned(),
                include_untracked: true,
            },
            Command::StashApply {
                repo: RepoId(1),
                selector: "stash@{0}".to_owned(),
            },
            Command::StashPop {
                repo: RepoId(1),
                selector: "stash@{0}".to_owned(),
            },
            Command::StashDrop {
                repo: RepoId(1),
                selector: "stash@{0}".to_owned(),
            },
            Command::MergeBranch {
                repo: RepoId(1),
                branch: "topic".to_owned(),
                no_ff: true,
            },
            Command::Rebase {
                repo: RepoId(1),
                upstream: "main".to_owned(),
            },
            Command::RebasePlan {
                repo: RepoId(1),
                onto: "main".to_owned(),
            },
            Command::ExecuteRebase {
                repo: RepoId(1),
                onto: "main".to_owned(),
                items: vec![crate::models::RebaseTodoItem {
                    hash: "abc".to_owned(),
                    subject: "Commit".to_owned(),
                    author: "Ada".to_owned(),
                    timestamp: 1,
                    action: crate::models::RebaseAction::Pick,
                    message: None,
                }],
            },
            Command::ContinueOperation { repo: RepoId(1) },
            Command::SkipOperation { repo: RepoId(1) },
            Command::DeleteBranch {
                repo: RepoId(1),
                name: "topic".to_owned(),
                force: false,
                remote: false,
            },
            Command::Reset {
                repo: RepoId(1),
                target: "HEAD~1".to_owned(),
                mode: ResetMode::Mixed,
            },
            Command::CherryPick {
                repo: RepoId(1),
                id: "abc".to_owned(),
                mainline: None,
                record: false,
            },
            Command::Revert {
                repo: RepoId(1),
                id: "abc".to_owned(),
                mainline: None,
            },
            Command::AbortOperation { repo: RepoId(1) },
            Command::ReadFile {
                repo: RepoId(1),
                path: "README.md".to_owned(),
            },
            Command::WriteFile {
                repo: RepoId(1),
                path: "README.md".to_owned(),
                content: "hello".to_owned(),
            },
            Command::GetSettings,
            Command::UpdateSettings {
                patch: Box::new(crate::settings::SettingsPatch::default()),
            },
            Command::ResolveForge { repo: RepoId(1) },
            Command::ListAiModels { provider_id: None },
            Command::TestAi {
                provider_id: Some("p1".to_owned()),
            },
            Command::GenerateCommitMessage {
                repo: RepoId(1),
                paths: vec!["README.md".to_owned()],
                provider_id: None,
            },
            Command::ListSessions { repo: RepoId(1) },
            Command::ReadSession {
                repo: None,
                id: "s1".to_owned(),
            },
            Command::SaveSession {
                repo: RepoId(1),
                session: crate::sessions::StoredSession {
                    id: "s1".to_owned(),
                    repo_path: PathBuf::from("/tmp/repo"),
                    created_at: 1,
                    updated_at: 2,
                    content: serde_json::Map::new(),
                },
            },
            Command::DeleteSession {
                repo: None,
                id: "s1".to_owned(),
            },
            Command::ForgeTest { forge: None },
            Command::ListReviewRequests { repo: RepoId(1) },
            Command::GetReviewChanges {
                repo: RepoId(1),
                iid: 1,
            },
            Command::CompareChanges {
                repo: RepoId(1),
                base: "main".to_owned(),
                head: "topic".to_owned(),
            },
            Command::EnsureReviewRefs {
                repo: RepoId(1),
                changes: Box::new(crate::review::ReviewChanges {
                    forge: crate::settings::ForgeKind::GitLab,
                    mr: crate::review::ReviewRequest {
                        iid: 1,
                        title: String::new(),
                        author: String::new(),
                        source_branch: "topic".to_owned(),
                        target_branch: "main".to_owned(),
                        state: "opened".to_owned(),
                        web_url: String::new(),
                        updated_at: String::new(),
                        draft: false,
                        approved: false,
                        approvals: 0,
                        approvals_required: 0,
                    },
                    files: Vec::new(),
                    diff_refs: crate::review::DiffRefs {
                        base_sha: String::new(),
                        head_sha: String::new(),
                        start_sha: String::new(),
                    },
                    commit: None,
                    compare: None,
                }),
            },
            Command::CheckoutReviewBranch {
                repo: RepoId(1),
                iid: 1,
                kind: None,
                branch: "topic".to_owned(),
            },
            Command::ApproveReview {
                repo: RepoId(1),
                iid: 1,
                forge: None,
            },
            Command::StartReview {
                repo: RepoId(1),
                changes: Box::new(sample_review_changes()),
                provider_id: None,
                rule: None,
            },
            Command::StartCommitReview {
                repo: RepoId(1),
                hash: "abc".to_owned(),
                provider_id: None,
                rule: None,
            },
            Command::StartCompareReview {
                repo: RepoId(1),
                base: "main".to_owned(),
                head: "topic".to_owned(),
                provider_id: None,
                rule: None,
            },
            Command::ReviewStatus {
                repo: RepoId(1),
                job_id: "rev1".to_owned(),
            },
            Command::ReviewLog {
                repo: RepoId(1),
                job_id: "rev1".to_owned(),
                index: 0,
            },
            Command::ExportReviewLog {
                repo: RepoId(1),
                job_id: "rev1".to_owned(),
                path: "review-log.json".into(),
            },
            Command::PauseReview {
                repo: RepoId(1),
                job_id: "rev1".to_owned(),
            },
            Command::ResumeReview {
                repo: RepoId(1),
                job_id: "rev1".to_owned(),
            },
            Command::ResumeReviewAtStep {
                repo: RepoId(1),
                job_id: "rev1".to_owned(),
                index: 0,
            },
            Command::CancelReview {
                repo: RepoId(1),
                job_id: "rev1".to_owned(),
            },
            Command::ListReviewSessions { repo: RepoId(1) },
            Command::LoadReviewSession {
                repo: RepoId(1),
                session_id: "rev1".to_owned(),
            },
            Command::SaveReviewSessionComments {
                repo: RepoId(1),
                session_id: "rev1".to_owned(),
                comments: Vec::new(),
            },
            Command::DeleteReviewSession {
                repo: RepoId(1),
                session_id: "rev1".to_owned(),
            },
            Command::PostReviewComments {
                repo: RepoId(1),
                iid: 1,
                comments: Vec::new(),
                diff_refs: crate::review::DiffRefs {
                    base_sha: String::new(),
                    head_sha: String::new(),
                    start_sha: String::new(),
                },
                forge: None,
            },
            Command::ReviewFileContents {
                repo: RepoId(1),
                base_sha: "base".to_owned(),
                head_sha: "head".to_owned(),
                path: "README.md".to_owned(),
                old_path: None,
            },
            Command::StartAgentJob {
                repo: RepoId(1),
                mode: crate::agent::AgentTaskMode::Fix,
                task: "fix it".to_owned(),
                base_ref: None,
                provider_id: None,
                network_allowed: None,
                mount_git: None,
                test_command: None,
            },
            Command::AgentStatus {
                repo: RepoId(1),
                job_id: "agent".to_owned(),
            },
            Command::AgentLog {
                repo: RepoId(1),
                job_id: "agent".to_owned(),
                index: 0,
            },
            Command::AgentDiff {
                repo: RepoId(1),
                job_id: "agent".to_owned(),
            },
            Command::PauseAgent {
                repo: RepoId(1),
                job_id: "agent".to_owned(),
            },
            Command::ResumeAgent {
                repo: RepoId(1),
                job_id: "agent".to_owned(),
            },
            Command::AnswerAgentQuestion {
                repo: RepoId(1),
                job_id: "agent".to_owned(),
                question_id: "q1".to_owned(),
                answer: crate::agent::AgentAnswer {
                    option: Some("a".to_owned()),
                    free_text: None,
                },
            },
            Command::CancelAgent {
                repo: RepoId(1),
                job_id: "agent".to_owned(),
            },
            Command::DiscardAgent {
                repo: RepoId(1),
                job_id: "agent".to_owned(),
            },
            Command::MergeAgentResult {
                repo: RepoId(1),
                job_id: "agent".to_owned(),
            },
            Command::ListAgentSessions { repo: RepoId(1) },
            Command::Activity,
            Command::Cancel {
                request_id: RequestId(1),
            },
            Command::Shutdown,
        ]
    }

    fn sample_review_changes() -> crate::review::ReviewChanges {
        crate::review::ReviewChanges {
            forge: crate::settings::ForgeKind::GitLab,
            mr: crate::review::ReviewRequest {
                iid: 1,
                title: String::new(),
                author: String::new(),
                source_branch: "topic".to_owned(),
                target_branch: "main".to_owned(),
                state: "opened".to_owned(),
                web_url: String::new(),
                updated_at: String::new(),
                draft: false,
                approved: false,
                approvals: 0,
                approvals_required: 0,
            },
            files: Vec::new(),
            diff_refs: crate::review::DiffRefs {
                base_sha: String::new(),
                head_sha: String::new(),
                start_sha: String::new(),
            },
            commit: None,
            compare: None,
        }
    }

    fn expected_result_kind(command: &Command) -> ResultKind {
        match command {
            Command::OpenRepo { .. } => ResultKind::RepoOpened,
            Command::CloseRepo { .. } => ResultKind::RepoClosed,
            Command::ListRepos => ResultKind::RepoList,
            Command::RepoInfo { .. } => ResultKind::RepoInfo,
            Command::Log { .. } => ResultKind::Log,
            Command::LogPage { .. } => ResultKind::LogPage,
            Command::CommitDetails { .. } => ResultKind::CommitDetails,
            Command::Diff { .. } => ResultKind::Diff,
            Command::WorktreeDiff { .. } => ResultKind::WorktreeDiff,
            Command::FileContents { .. } => ResultKind::FileContents,
            Command::Status { .. } => ResultKind::Status,
            Command::Refs { .. } => ResultKind::Refs,
            Command::Stashes { .. } => ResultKind::Stashes,
            Command::StagePaths { .. } => ResultKind::PathsStaged,
            Command::UnstagePaths { .. } => ResultKind::PathsUnstaged,
            Command::Conflicts { .. } => ResultKind::Conflicts,
            Command::ConflictSides { .. } => ResultKind::ConflictSides,
            Command::ResolveConflict { .. } => ResultKind::ConflictResolved,
            Command::ResolveConflictSide { .. } => ResultKind::ConflictSideResolved,
            Command::ProposeConflictFix { .. } => ResultKind::ConflictFixProposed,
            Command::ApplyConflictFix { .. } => ResultKind::ConflictFixApplied,
            Command::Remotes { .. } => ResultKind::Remotes,
            Command::RemoteStatus { .. } => ResultKind::RemoteStatus,
            Command::TestRemote { .. } => ResultKind::RemoteTested,
            Command::Submodules { .. } => ResultKind::Submodules,
            Command::Worktrees { .. } => ResultKind::Worktrees,
            Command::UpdateSubmodule { .. } => ResultKind::SubmoduleUpdated,
            Command::SyncSubmodules { .. } => ResultKind::SubmodulesSynced,
            Command::AddSubmodule { .. } => ResultKind::SubmoduleAdded,
            Command::DeinitSubmodule { .. } => ResultKind::SubmoduleDeinitialized,
            Command::SubmoduleLog { .. } => ResultKind::SubmoduleLog,
            Command::AddWorktree { .. } => ResultKind::WorktreeAdded,
            Command::RemoveWorktree { .. } => ResultKind::WorktreeRemoved,
            Command::PruneWorktrees { .. } => ResultKind::WorktreesPruned,
            Command::LockWorktree { .. } => ResultKind::WorktreeLocked,
            Command::UnlockWorktree { .. } => ResultKind::WorktreeUnlocked,
            Command::MoveWorktree { .. } => ResultKind::WorktreeMoved,
            Command::Commit { .. } => ResultKind::CommitCreated,
            Command::Push { .. } => ResultKind::PushCompleted,
            Command::Pull { .. } => ResultKind::PullCompleted,
            Command::Fetch { .. } => ResultKind::FetchCompleted,
            Command::CreateBranch { .. } => ResultKind::BranchCreated,
            Command::CheckoutBranch { .. } => ResultKind::BranchCheckedOut,
            Command::FastForwardBranch { .. } => ResultKind::BranchFastForwarded,
            Command::RenameBranch { .. } => ResultKind::BranchRenamed,
            Command::RenameRemoteBranch { .. } => ResultKind::RemoteBranchRenamed,
            Command::CreateTag { .. } => ResultKind::TagCreated,
            Command::DeleteTag { .. } => ResultKind::TagDeleted,
            Command::StashPush { .. } => ResultKind::StashCreated,
            Command::StashApply { .. } => ResultKind::StashApplied,
            Command::StashPop { .. } => ResultKind::StashPopped,
            Command::StashDrop { .. } => ResultKind::StashDropped,
            Command::MergeBranch { .. } => ResultKind::MergeCompleted,
            Command::Rebase { .. } => ResultKind::RebaseStarted,
            Command::RebasePlan { .. } => ResultKind::RebasePlan,
            Command::ExecuteRebase { .. } => ResultKind::RebaseExecuted,
            Command::ContinueOperation { .. } => ResultKind::OperationContinued,
            Command::SkipOperation { .. } => ResultKind::OperationSkipped,
            Command::DeleteBranch { .. } => ResultKind::BranchDeleted,
            Command::Reset { .. } => ResultKind::ResetCompleted,
            Command::CherryPick { .. } => ResultKind::CherryPickCompleted,
            Command::Revert { .. } => ResultKind::RevertCompleted,
            Command::AbortOperation { .. } => ResultKind::OperationAborted,
            Command::ReadFile { .. } => ResultKind::FileContent,
            Command::WriteFile { .. } => ResultKind::FileSaved,
            Command::GetSettings => ResultKind::SettingsLoaded,
            Command::UpdateSettings { .. } => ResultKind::SettingsUpdated,
            Command::ResolveForge { .. } => ResultKind::ForgeResolved,
            Command::ListAiModels { .. } => ResultKind::AiModels,
            Command::TestAi { .. } => ResultKind::AiTested,
            Command::GenerateCommitMessage { .. } => ResultKind::CommitMessage,
            Command::ListSessions { .. } => ResultKind::Sessions,
            Command::ReadSession { .. } => ResultKind::SessionLoaded,
            Command::SaveSession { .. } => ResultKind::SessionSaved,
            Command::DeleteSession { .. } => ResultKind::SessionDeleted,
            Command::ForgeTest { .. } => ResultKind::ForgeTested,
            Command::ListReviewRequests { .. } => ResultKind::ReviewRequests,
            Command::GetReviewChanges { .. } => ResultKind::ReviewChanges,
            Command::CompareChanges { .. } => ResultKind::ReviewChanges,
            Command::EnsureReviewRefs { .. } => ResultKind::ReviewRefsEnsured,
            Command::CheckoutReviewBranch { .. } => ResultKind::ReviewBranchCheckedOut,
            Command::ApproveReview { .. } => ResultKind::ReviewApproved,
            Command::StartReview { .. } => ResultKind::ReviewStarted,
            Command::StartCommitReview { .. } => ResultKind::ReviewStartedWithChanges,
            Command::StartCompareReview { .. } => ResultKind::ReviewStartedWithChanges,
            Command::ReviewStatus { .. } => ResultKind::ReviewStatus,
            Command::ReviewLog { .. } => ResultKind::ReviewLog,
            Command::ExportReviewLog { .. } => ResultKind::ReviewLogExported,
            Command::PauseReview { .. } => ResultKind::ReviewPaused,
            Command::ResumeReview { .. } => ResultKind::ReviewResumed,
            Command::ResumeReviewAtStep { .. } => ResultKind::ReviewResumed,
            Command::CancelReview { .. } => ResultKind::ReviewCancelled,
            Command::ListReviewSessions { .. } => ResultKind::ReviewSessions,
            Command::LoadReviewSession { .. } => ResultKind::ReviewSessionLoaded,
            Command::SaveReviewSessionComments { .. } => ResultKind::ReviewSessionSaved,
            Command::DeleteReviewSession { .. } => ResultKind::ReviewSessionDeleted,
            Command::PostReviewComments { .. } => ResultKind::ReviewPosted,
            Command::ReviewFileContents { .. } => ResultKind::ReviewFileContents,
            Command::StartAgentJob { .. } => ResultKind::AgentStarted,
            Command::AgentStatus { .. } => ResultKind::AgentStatus,
            Command::AgentLog { .. } => ResultKind::AgentLog,
            Command::AgentDiff { .. } => ResultKind::AgentDiff,
            Command::PauseAgent { .. } => ResultKind::AgentPaused,
            Command::ResumeAgent { .. } => ResultKind::AgentResumed,
            Command::AnswerAgentQuestion { .. } => ResultKind::AgentAnswered,
            Command::CancelAgent { .. } => ResultKind::AgentCancelled,
            Command::DiscardAgent { .. } => ResultKind::AgentDiscarded,
            Command::MergeAgentResult { .. } => ResultKind::AgentMerged,
            Command::ListAgentSessions { .. } => ResultKind::AgentSessions,
            Command::Cancel { .. } => ResultKind::Cancel,
            Command::Activity => ResultKind::Activity,
            Command::Shutdown => ResultKind::Shutdown,
        }
    }

    #[test]
    fn every_command_has_a_result_event() {
        let commands = sample_commands();
        assert_eq!(
            commands.len(),
            CommandKind::ALL.len(),
            "every command variant needs a sample"
        );

        let mut seen_commands = BTreeSet::new();
        let mut seen_results = BTreeSet::new();
        for command in commands {
            let kind = command.kind();
            assert!(seen_commands.insert(kind), "duplicate sample for {kind:?}");
            let result = kind.result_kind();
            assert_eq!(result, expected_result_kind(&command));
            seen_results.insert(result);
        }

        assert_eq!(seen_commands.len(), CommandKind::ALL.len());
        assert_eq!(seen_results.len(), ResultKind::ALL.len());
        assert_eq!(
            seen_results.into_iter().collect::<Vec<_>>(),
            ResultKind::ALL.to_vec()
        );
    }
}

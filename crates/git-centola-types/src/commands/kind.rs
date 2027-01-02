use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandKind {
    OpenRepo,
    InitRepo,
    CloseRepo,
    ListRepos,
    RepoInfo,
    Log,
    LogPage,
    CommitDetails,
    ReadCommitMessage,
    CheckCommitMessageEdit,
    ReadCommitFileEdit,
    EditCommitMessage,
    EditCommitFile,
    Diff,
    WorktreeDiff,
    FileContents,
    BlameFile,
    Status,
    Refs,
    Stashes,
    StagePaths,
    UnstagePaths,
    RevertPaths,
    AddToGitignore,
    Conflicts,
    ConflictSides,
    ResolveConflict,
    ResolveConflictSide,
    Remotes,
    RemoteStatus,
    TestRemote,
    AddRemote,
    UpdateRemote,
    RemoveRemote,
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
    ListDirectory,
    CreateFile,
    RenamePath,
    DeletePath,
    GetSettings,
    UpdateSettings,
    ListSkills,
    GetSkill,
    SaveSkill,
    DeleteSkill,
    SetSkillEnabled,
    ListSkillRepositories,
    InstallSkillRepository,
    RebuildSandboxImage,
    ListSandboxContainers,
    StopSandboxContainers,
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
    ReviewTrace,
    ExportReviewLog,
    PauseReview,
    ResumeReview,
    ResumeReviewAtStep,
    CancelReview,
    AgentStatus,
    AgentLog,
    AgentTrace,
    ExportAgentLog,
    AgentDiff,
    AgentHistory,
    SendAgentPrompt,
    SetAgentMode,
    SetAgentMergeOnFinish,
    PauseAgent,
    ResumeAgent,
    AnswerAgentQuestion,
    CancelAgent,
    DiscardAgent,
    MergeAgentResult,
    RebaseAndMergeAgent,
    RebaseAgentWorktree,
    ContinueAgentRebase,
    StartAudit,
    AuditStatus,
    AuditLog,
    AuditTrace,
    ExportAuditLog,
    ExportAuditReport,
    PauseAudit,
    ResumeAudit,
    ResumeAuditAtStep,
    CancelAudit,
    ListAuditSessions,
    LoadAuditSession,
    DeleteAuditSession,
    ListAgentSessions,
    ListReviewSessions,
    ListSavedSessions,
    DeleteSavedSession,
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
        Self::InitRepo,
        Self::CloseRepo,
        Self::ListRepos,
        Self::RepoInfo,
        Self::Log,
        Self::LogPage,
        Self::CommitDetails,
        Self::ReadCommitMessage,
        Self::CheckCommitMessageEdit,
        Self::ReadCommitFileEdit,
        Self::EditCommitMessage,
        Self::EditCommitFile,
        Self::Diff,
        Self::WorktreeDiff,
        Self::FileContents,
        Self::BlameFile,
        Self::Status,
        Self::Refs,
        Self::Stashes,
        Self::StagePaths,
        Self::UnstagePaths,
        Self::RevertPaths,
        Self::AddToGitignore,
        Self::Conflicts,
        Self::ConflictSides,
        Self::ResolveConflict,
        Self::ResolveConflictSide,
        Self::Remotes,
        Self::RemoteStatus,
        Self::TestRemote,
        Self::AddRemote,
        Self::UpdateRemote,
        Self::RemoveRemote,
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
        Self::ListDirectory,
        Self::CreateFile,
        Self::RenamePath,
        Self::DeletePath,
        Self::GetSettings,
        Self::UpdateSettings,
        Self::ListSkills,
        Self::GetSkill,
        Self::SaveSkill,
        Self::DeleteSkill,
        Self::SetSkillEnabled,
        Self::ListSkillRepositories,
        Self::InstallSkillRepository,
        Self::RebuildSandboxImage,
        Self::ListSandboxContainers,
        Self::StopSandboxContainers,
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
        Self::ReviewTrace,
        Self::ExportReviewLog,
        Self::PauseReview,
        Self::ResumeReview,
        Self::ResumeReviewAtStep,
        Self::CancelReview,
        Self::AgentStatus,
        Self::AgentLog,
        Self::AgentTrace,
        Self::ExportAgentLog,
        Self::AgentDiff,
        Self::AgentHistory,
        Self::SendAgentPrompt,
        Self::SetAgentMode,
        Self::SetAgentMergeOnFinish,
        Self::PauseAgent,
        Self::ResumeAgent,
        Self::AnswerAgentQuestion,
        Self::CancelAgent,
        Self::DiscardAgent,
        Self::MergeAgentResult,
        Self::RebaseAndMergeAgent,
        Self::RebaseAgentWorktree,
        Self::ContinueAgentRebase,
        Self::StartAudit,
        Self::AuditStatus,
        Self::AuditLog,
        Self::AuditTrace,
        Self::ExportAuditLog,
        Self::ExportAuditReport,
        Self::PauseAudit,
        Self::ResumeAudit,
        Self::ResumeAuditAtStep,
        Self::CancelAudit,
        Self::ListAuditSessions,
        Self::LoadAuditSession,
        Self::DeleteAuditSession,
        Self::ListAgentSessions,
        Self::ListReviewSessions,
        Self::ListSavedSessions,
        Self::DeleteSavedSession,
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
            Self::InitRepo => "init repo",
            Self::CloseRepo => "close repo",
            Self::ListRepos => "list repos",
            Self::RepoInfo => "repo info",
            Self::Log => "log",
            Self::LogPage => "log page",
            Self::CommitDetails => "commit details",
            Self::ReadCommitMessage => "read commit message",
            Self::CheckCommitMessageEdit => "check commit message edit",
            Self::ReadCommitFileEdit => "read commit file edit",
            Self::EditCommitMessage => "edit commit message",
            Self::EditCommitFile => "edit commit file",
            Self::Diff => "diff",
            Self::WorktreeDiff => "worktree diff",
            Self::FileContents => "file contents",
            Self::BlameFile => "blame file",
            Self::Status => "status",
            Self::Refs => "refs",
            Self::Stashes => "stashes",
            Self::StagePaths => "stage paths",
            Self::UnstagePaths => "unstage paths",
            Self::RevertPaths => "revert paths",
            Self::AddToGitignore => "add to gitignore",
            Self::Conflicts => "conflicts",
            Self::ConflictSides => "conflict sides",
            Self::ResolveConflict => "resolve conflict",
            Self::ResolveConflictSide => "resolve conflict side",
            Self::Remotes => "remotes",
            Self::RemoteStatus => "remote status",
            Self::TestRemote => "test remote",
            Self::AddRemote => "add remote",
            Self::UpdateRemote => "update remote",
            Self::RemoveRemote => "remove remote",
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
            Self::ListDirectory => "list directory",
            Self::CreateFile => "create file",
            Self::RenamePath => "rename path",
            Self::DeletePath => "delete path",
            Self::GetSettings => "get settings",
            Self::ListSkills => "list skills",
            Self::GetSkill => "get skill",
            Self::SaveSkill => "save skill",
            Self::DeleteSkill => "delete skill",
            Self::SetSkillEnabled => "set skill enabled",
            Self::ListSkillRepositories => "list skill repositories",
            Self::InstallSkillRepository => "install skill repository",
            Self::UpdateSettings => "update settings",
            Self::RebuildSandboxImage => "rebuild sandboxes",
            Self::ListSandboxContainers => "list sandbox containers",
            Self::StopSandboxContainers => "stop sandbox containers",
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
            Self::ReviewTrace => "review trace",
            Self::ExportReviewLog => "export review log",
            Self::PauseReview => "pause review",
            Self::ResumeReview => "resume review",
            Self::ResumeReviewAtStep => "resume review at step",
            Self::CancelReview => "cancel review",
            Self::AgentStatus => "agent status",
            Self::AgentLog => "agent log",
            Self::AgentTrace => "agent trace",
            Self::ExportAgentLog => "export agent log",
            Self::AgentDiff => "agent diff",
            Self::AgentHistory => "agent history",
            Self::SendAgentPrompt => "send agent prompt",
            Self::SetAgentMode => "set agent mode",
            Self::SetAgentMergeOnFinish => "set agent merge on finish",
            Self::PauseAgent => "pause agent",
            Self::ResumeAgent => "resume agent",
            Self::AnswerAgentQuestion => "answer agent question",
            Self::CancelAgent => "cancel agent",
            Self::DiscardAgent => "discard agent",
            Self::MergeAgentResult => "merge agent result",
            Self::RebaseAndMergeAgent => "rebase and merge agent result",
            Self::RebaseAgentWorktree => "rebase agent worktree",
            Self::ContinueAgentRebase => "continue agent rebase",
            Self::StartAudit => "start audit",
            Self::AuditStatus => "audit status",
            Self::AuditLog => "audit log",
            Self::AuditTrace => "audit trace",
            Self::ExportAuditLog => "export audit log",
            Self::ExportAuditReport => "export audit report",
            Self::PauseAudit => "pause audit",
            Self::ResumeAudit => "resume audit",
            Self::ResumeAuditAtStep => "resume audit at step",
            Self::CancelAudit => "cancel audit",
            Self::ListAuditSessions => "list audit sessions",
            Self::LoadAuditSession => "load audit session",
            Self::DeleteAuditSession => "delete audit session",
            Self::ListAgentSessions => "list agent sessions",
            Self::ListReviewSessions => "list review sessions",
            Self::ListSavedSessions => "list saved sessions",
            Self::DeleteSavedSession => "delete saved session",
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
                | Self::InitRepo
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
                | Self::RevertPaths
                | Self::AddToGitignore
                | Self::ResolveConflict
                | Self::ResolveConflictSide
                | Self::AddRemote
                | Self::UpdateRemote
                | Self::RemoveRemote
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
                | Self::EditCommitMessage
                | Self::EditCommitFile
                | Self::AbortOperation
                | Self::WriteFile
                | Self::ListDirectory
                | Self::CreateFile
                | Self::RenamePath
                | Self::DeletePath
                | Self::ListSkills
                | Self::GetSkill
                | Self::SaveSkill
                | Self::DeleteSkill
                | Self::SetSkillEnabled
                | Self::ListSkillRepositories
                | Self::InstallSkillRepository
                | Self::UpdateSettings
                | Self::RebuildSandboxImage
                | Self::ListSandboxContainers
                | Self::StopSandboxContainers
                | Self::SaveSession
                | Self::DeleteSession
                | Self::CheckoutReviewBranch
                | Self::ApproveReview
                | Self::StartReview
                | Self::StartCommitReview
                | Self::StartCompareReview
                | Self::StartAgentJob
                | Self::SendAgentPrompt
                | Self::SetAgentMode
                | Self::SetAgentMergeOnFinish
                | Self::PauseReview
                | Self::ResumeReview
                | Self::ResumeReviewAtStep
                | Self::CancelReview
                | Self::PauseAgent
                | Self::ResumeAgent
                | Self::AnswerAgentQuestion
                | Self::CancelAgent
                | Self::ExportAgentLog
                | Self::AgentTrace
                | Self::DiscardAgent
                | Self::MergeAgentResult
                | Self::RebaseAndMergeAgent
                | Self::RebaseAgentWorktree
                | Self::ContinueAgentRebase
                | Self::ExportReviewLog
                | Self::StartAudit
                | Self::ExportAuditLog
                | Self::ExportAuditReport
                | Self::PauseAudit
                | Self::ResumeAudit
                | Self::ResumeAuditAtStep
                | Self::CancelAudit
                | Self::LoadAuditSession
                | Self::DeleteAuditSession
                | Self::SaveReviewSessionComments
                | Self::DeleteReviewSession
                | Self::DeleteSavedSession
                | Self::PostReviewComments
                | Self::GenerateCommitMessage
                | Self::TestRemote
                | Self::Cancel
        )
    }
}

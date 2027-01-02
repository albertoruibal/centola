use super::*;

#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    OpenRepo {
        path: PathBuf,
    },
    InitRepo {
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
    ReadCommitMessage {
        repo: RepoId,
        id: String,
    },
    CheckCommitMessageEdit {
        repo: RepoId,
        id: String,
    },
    ReadCommitFileEdit {
        repo: RepoId,
        id: String,
        path: String,
    },
    EditCommitMessage {
        repo: RepoId,
        id: String,
        message: String,
    },
    EditCommitFile {
        repo: RepoId,
        id: String,
        path: String,
        content: String,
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
    BlameFile {
        repo: RepoId,
        hash: Option<String>,
        path: String,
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
    RevertPaths {
        repo: RepoId,
        paths: Vec<String>,
    },
    AddToGitignore {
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
    AddRemote {
        repo: RepoId,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    },
    UpdateRemote {
        repo: RepoId,
        name: String,
        new_name: String,
        fetch_url: String,
        push_url: Option<String>,
    },
    RemoveRemote {
        repo: RepoId,
        name: String,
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
        #[serde(default)]
        start_point: Option<String>,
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
    ListDirectory {
        repo: RepoId,
        worktree: PathBuf,
        path: String,
    },
    CreateFile {
        repo: RepoId,
        worktree: PathBuf,
        path: String,
        is_dir: bool,
    },
    RenamePath {
        repo: RepoId,
        worktree: PathBuf,
        path: String,
        new_name: String,
    },
    DeletePath {
        repo: RepoId,
        worktree: PathBuf,
        path: String,
        recursive: bool,
    },
    GetSettings,
    UpdateSettings {
        patch: Box<SettingsPatch>,
    },
    ListSkills,
    GetSkill {
        id: String,
    },
    SaveSkill {
        id: Option<String>,
        name: String,
        description: String,
        body: String,
    },
    DeleteSkill {
        id: String,
    },
    SetSkillEnabled {
        id: String,
        enabled: bool,
    },
    ListSkillRepositories,
    InstallSkillRepository {
        repo: String,
    },
    RebuildSandboxImage {
        #[serde(default)]
        clean: bool,
    },
    ListSandboxContainers,
    StopSandboxContainers {
        #[serde(default)]
        remove: bool,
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
        #[serde(default)]
        model: Option<String>,
        rule: Option<ReviewRule>,
    },
    StartCommitReview {
        repo: RepoId,
        hash: String,
        provider_id: Option<String>,
        #[serde(default)]
        model: Option<String>,
        rule: Option<ReviewRule>,
    },
    StartCompareReview {
        repo: RepoId,
        base: String,
        head: String,
        provider_id: Option<String>,
        #[serde(default)]
        model: Option<String>,
        rule: Option<ReviewRule>,
    },
    StartAgentJob {
        repo: RepoId,
        mode: AgentTaskMode,
        task: String,
        /// Images attached to the task prompt.
        #[serde(default)]
        images: Vec<AgentImage>,
        base_ref: Option<String>,
        provider_id: Option<String>,
        #[serde(default)]
        model: Option<String>,
        network_allowed: Option<bool>,
        test_command: Option<String>,
        /// Automatically rebase and merge the finished branch into HEAD.
        #[serde(default)]
        merge_on_finish: bool,
        /// Run the session on the repository's own working tree (not a scratch
        /// worktree) with a task built from the in-progress operation, so the
        /// coder resolves every conflicted file and continues the operation.
        #[serde(default)]
        fix_conflicts: bool,
        /// Run the session in the repository's main worktree with writable
        /// git access instead of a scratch worktree. Opt-in per session.
        #[serde(default)]
        main_worktree: bool,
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
    /// Fetch one tool call's full input and output for the review model log.
    ReviewTrace {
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
    /// Fetch one tool call's full input and output for a coder session.
    AgentTrace {
        repo: RepoId,
        job_id: String,
        index: u32,
    },
    ExportAgentLog {
        repo: RepoId,
        job_id: String,
        path: PathBuf,
    },
    AgentDiff {
        repo: RepoId,
        job_id: String,
    },
    AgentHistory {
        repo: RepoId,
        job_id: String,
    },
    SendAgentPrompt {
        repo: RepoId,
        job_id: String,
        prompt: String,
        /// Images attached to the follow-up prompt.
        #[serde(default)]
        images: Vec<AgentImage>,
        #[serde(default)]
        mode: Option<AgentTaskMode>,
        #[serde(default)]
        merge_on_finish: Option<bool>,
    },
    /// Switch a coder session's task mode without sending a prompt. Allowed in
    /// any state where the session can still continue, including while it runs.
    SetAgentMode {
        repo: RepoId,
        job_id: String,
        mode: AgentTaskMode,
    },
    /// Enable or disable automatic rebase-and-merge when the current coder run
    /// finishes.
    SetAgentMergeOnFinish {
        repo: RepoId,
        job_id: String,
        #[serde(default)]
        merge_on_finish: bool,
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
    /// Rebase the scratch branch onto HEAD, let the coder resolve conflicts,
    /// and fast-forward merge the result, retrying up to 5 times.
    RebaseAndMergeAgent {
        repo: RepoId,
        job_id: String,
    },
    RebaseAgentWorktree {
        repo: RepoId,
        job_id: String,
    },
    ContinueAgentRebase {
        repo: RepoId,
        job_id: String,
    },
    StartAudit {
        repo: RepoId,
        scope: AuditScope,
        provider_id: Option<String>,
        #[serde(default)]
        model: Option<String>,
        rule: Option<AuditRule>,
    },
    AuditStatus {
        repo: RepoId,
        job_id: String,
    },
    AuditLog {
        repo: RepoId,
        job_id: String,
        index: u32,
    },
    /// Fetch one tool call's full input and output for an audit model log.
    AuditTrace {
        repo: RepoId,
        job_id: String,
        index: u32,
    },
    ExportAuditLog {
        repo: RepoId,
        job_id: String,
        path: PathBuf,
    },
    ExportAuditReport {
        repo: RepoId,
        job_id: String,
        format: AuditReportFormat,
        path: PathBuf,
    },
    PauseAudit {
        repo: RepoId,
        job_id: String,
    },
    ResumeAudit {
        repo: RepoId,
        job_id: String,
    },
    ResumeAuditAtStep {
        repo: RepoId,
        job_id: String,
        index: u32,
    },
    CancelAudit {
        repo: RepoId,
        job_id: String,
    },
    ListAuditSessions {
        repo: RepoId,
    },
    LoadAuditSession {
        repo: RepoId,
        session_id: String,
    },
    DeleteAuditSession {
        repo: RepoId,
        session_id: String,
    },
    ListAgentSessions {
        repo: RepoId,
    },
    ListReviewSessions {
        repo: RepoId,
    },
    ListSavedSessions {
        repo: RepoId,
    },
    DeleteSavedSession {
        repo: RepoId,
        id: String,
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

impl Command {
    pub fn kind(&self) -> CommandKind {
        match self {
            Self::OpenRepo { .. } => CommandKind::OpenRepo,
            Self::InitRepo { .. } => CommandKind::InitRepo,
            Self::CloseRepo { .. } => CommandKind::CloseRepo,
            Self::ListRepos => CommandKind::ListRepos,
            Self::RepoInfo { .. } => CommandKind::RepoInfo,
            Self::Log { .. } => CommandKind::Log,
            Self::LogPage { .. } => CommandKind::LogPage,
            Self::CommitDetails { .. } => CommandKind::CommitDetails,
            Self::ReadCommitMessage { .. } => CommandKind::ReadCommitMessage,
            Self::CheckCommitMessageEdit { .. } => CommandKind::CheckCommitMessageEdit,
            Self::ReadCommitFileEdit { .. } => CommandKind::ReadCommitFileEdit,
            Self::EditCommitMessage { .. } => CommandKind::EditCommitMessage,
            Self::EditCommitFile { .. } => CommandKind::EditCommitFile,
            Self::Diff { .. } => CommandKind::Diff,
            Self::WorktreeDiff { .. } => CommandKind::WorktreeDiff,
            Self::FileContents { .. } => CommandKind::FileContents,
            Self::BlameFile { .. } => CommandKind::BlameFile,
            Self::Status { .. } => CommandKind::Status,
            Self::Refs { .. } => CommandKind::Refs,
            Self::Stashes { .. } => CommandKind::Stashes,
            Self::StagePaths { .. } => CommandKind::StagePaths,
            Self::UnstagePaths { .. } => CommandKind::UnstagePaths,
            Self::RevertPaths { .. } => CommandKind::RevertPaths,
            Self::AddToGitignore { .. } => CommandKind::AddToGitignore,
            Self::Conflicts { .. } => CommandKind::Conflicts,
            Self::ConflictSides { .. } => CommandKind::ConflictSides,
            Self::ResolveConflict { .. } => CommandKind::ResolveConflict,
            Self::ResolveConflictSide { .. } => CommandKind::ResolveConflictSide,
            Self::Remotes { .. } => CommandKind::Remotes,
            Self::RemoteStatus { .. } => CommandKind::RemoteStatus,
            Self::TestRemote { .. } => CommandKind::TestRemote,
            Self::AddRemote { .. } => CommandKind::AddRemote,
            Self::UpdateRemote { .. } => CommandKind::UpdateRemote,
            Self::RemoveRemote { .. } => CommandKind::RemoveRemote,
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
            Self::ListDirectory { .. } => CommandKind::ListDirectory,
            Self::CreateFile { .. } => CommandKind::CreateFile,
            Self::RenamePath { .. } => CommandKind::RenamePath,
            Self::DeletePath { .. } => CommandKind::DeletePath,
            Self::GetSettings => CommandKind::GetSettings,
            Self::UpdateSettings { .. } => CommandKind::UpdateSettings,
            Self::ListSkills => CommandKind::ListSkills,
            Self::GetSkill { .. } => CommandKind::GetSkill,
            Self::SaveSkill { .. } => CommandKind::SaveSkill,
            Self::DeleteSkill { .. } => CommandKind::DeleteSkill,
            Self::SetSkillEnabled { .. } => CommandKind::SetSkillEnabled,
            Self::ListSkillRepositories => CommandKind::ListSkillRepositories,
            Self::InstallSkillRepository { .. } => CommandKind::InstallSkillRepository,
            Self::RebuildSandboxImage { .. } => CommandKind::RebuildSandboxImage,
            Self::ListSandboxContainers => CommandKind::ListSandboxContainers,
            Self::StopSandboxContainers { .. } => CommandKind::StopSandboxContainers,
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
            Self::ReviewTrace { .. } => CommandKind::ReviewTrace,
            Self::ExportReviewLog { .. } => CommandKind::ExportReviewLog,
            Self::PauseReview { .. } => CommandKind::PauseReview,
            Self::ResumeReview { .. } => CommandKind::ResumeReview,
            Self::ResumeReviewAtStep { .. } => CommandKind::ResumeReviewAtStep,
            Self::CancelReview { .. } => CommandKind::CancelReview,
            Self::AgentStatus { .. } => CommandKind::AgentStatus,
            Self::AgentLog { .. } => CommandKind::AgentLog,
            Self::AgentTrace { .. } => CommandKind::AgentTrace,
            Self::ExportAgentLog { .. } => CommandKind::ExportAgentLog,
            Self::AgentDiff { .. } => CommandKind::AgentDiff,
            Self::AgentHistory { .. } => CommandKind::AgentHistory,
            Self::SendAgentPrompt { .. } => CommandKind::SendAgentPrompt,
            Self::SetAgentMode { .. } => CommandKind::SetAgentMode,
            Self::SetAgentMergeOnFinish { .. } => CommandKind::SetAgentMergeOnFinish,
            Self::PauseAgent { .. } => CommandKind::PauseAgent,
            Self::ResumeAgent { .. } => CommandKind::ResumeAgent,
            Self::AnswerAgentQuestion { .. } => CommandKind::AnswerAgentQuestion,
            Self::CancelAgent { .. } => CommandKind::CancelAgent,
            Self::DiscardAgent { .. } => CommandKind::DiscardAgent,
            Self::MergeAgentResult { .. } => CommandKind::MergeAgentResult,
            Self::RebaseAndMergeAgent { .. } => CommandKind::RebaseAndMergeAgent,
            Self::RebaseAgentWorktree { .. } => CommandKind::RebaseAgentWorktree,
            Self::ContinueAgentRebase { .. } => CommandKind::ContinueAgentRebase,
            Self::StartAudit { .. } => CommandKind::StartAudit,
            Self::AuditStatus { .. } => CommandKind::AuditStatus,
            Self::AuditLog { .. } => CommandKind::AuditLog,
            Self::AuditTrace { .. } => CommandKind::AuditTrace,
            Self::ExportAuditLog { .. } => CommandKind::ExportAuditLog,
            Self::ExportAuditReport { .. } => CommandKind::ExportAuditReport,
            Self::PauseAudit { .. } => CommandKind::PauseAudit,
            Self::ResumeAudit { .. } => CommandKind::ResumeAudit,
            Self::ResumeAuditAtStep { .. } => CommandKind::ResumeAuditAtStep,
            Self::CancelAudit { .. } => CommandKind::CancelAudit,
            Self::ListAuditSessions { .. } => CommandKind::ListAuditSessions,
            Self::LoadAuditSession { .. } => CommandKind::LoadAuditSession,
            Self::DeleteAuditSession { .. } => CommandKind::DeleteAuditSession,
            Self::ListAgentSessions { .. } => CommandKind::ListAgentSessions,
            Self::ListReviewSessions { .. } => CommandKind::ListReviewSessions,
            Self::ListSavedSessions { .. } => CommandKind::ListSavedSessions,
            Self::DeleteSavedSession { .. } => CommandKind::DeleteSavedSession,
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

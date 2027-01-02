use super::*;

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
    CommitMessageRead {
        id: String,
        message: String,
    },
    CommitMessageEditChecked {
        id: String,
        blocker: Option<String>,
        warning: Option<String>,
    },
    CommitFileEditLoaded {
        id: String,
        path: String,
        content: Option<String>,
        blocker: Option<String>,
        warning: Option<String>,
    },
    CommitMessageEdited {
        id: String,
    },
    CommitFileEdited {
        id: String,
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
    FileBlame {
        path: String,
        hash: Option<String>,
        lines: Vec<crate::models::BlameLine>,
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
    PathsReverted {
        paths: Vec<String>,
    },
    GitignoreUpdated {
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
    Remotes {
        remotes: Vec<crate::models::RemoteInfo>,
    },
    RemoteStatus {
        status: crate::models::RemoteStatus,
    },
    RemoteTested,
    RemoteAdded {
        name: String,
    },
    RemoteUpdated {
        name: String,
        new_name: String,
    },
    RemoteRemoved {
        name: String,
    },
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
    DirectoryListing {
        path: String,
        entries: Vec<crate::models::FileNodeInfo>,
    },
    FileCreated {
        path: String,
        is_dir: bool,
    },
    PathRenamed {
        path: String,
        to: String,
    },
    PathDeleted {
        path: String,
    },
    SettingsLoaded {
        settings: PublicSettings,
    },
    SettingsUpdated {
        settings: PublicSettings,
    },
    Skills {
        skills: Vec<crate::settings::PublicSkill>,
    },
    SkillLoaded {
        skill: Option<crate::settings::PublicSkillDocument>,
    },
    SkillSaved {
        skill: crate::settings::PublicSkill,
    },
    SkillDeleted {
        id: String,
        deleted: bool,
    },
    SkillRepositories {
        repositories: Vec<crate::settings::SkillRepositoryInfo>,
    },
    SkillRepositoryInstalled {
        report: crate::settings::SkillInstallReport,
    },
    SandboxImageRebuilt {
        image: String,
    },
    SandboxContainers {
        containers: Vec<crate::models::SandboxContainerInfo>,
    },
    SandboxContainersStopped {
        stopped: Vec<String>,
        removed: Vec<String>,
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
        requests: Vec<crate::agent::reviewer::ReviewRequest>,
    },
    ReviewChanges {
        changes: crate::agent::reviewer::ReviewChanges,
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
        job: crate::agent::reviewer::ReviewJob,
    },
    ReviewStartedWithChanges {
        job: crate::agent::reviewer::ReviewJob,
        changes: crate::agent::reviewer::ReviewChanges,
    },
    #[serde(rename = "review_status", alias = "review_status_result")]
    ReviewStatus {
        job: crate::agent::reviewer::ReviewJob,
    },
    #[serde(rename = "review_log", alias = "review_log_result")]
    ReviewLog {
        prompt: crate::agent::reviewer::ReviewPromptStep,
    },
    ReviewTrace {
        job_id: String,
        trace: crate::agent::reviewer::ReviewTraceStep,
    },
    ReviewLogExported {
        path: PathBuf,
        bytes: u64,
    },
    ReviewPaused {
        paused: bool,
    },
    ReviewResumed {
        job: crate::agent::reviewer::ReviewJob,
    },
    ReviewCancelled {
        cancelled: bool,
    },
    ReviewSessions {
        sessions: Vec<crate::agent::reviewer::ReviewSession>,
    },
    ReviewSessionLoaded {
        view: crate::agent::reviewer::ReviewSessionView,
    },
    ReviewSessionSaved {
        saved: bool,
    },
    ReviewSessionDeleted {
        deleted: bool,
    },
    ReviewPosted {
        results: Vec<crate::agent::reviewer::ReviewPostResult>,
    },
    ReviewFileContents {
        contents: crate::models::FileContents,
    },
    AuditStarted {
        job: crate::agent::auditor::AuditJob,
    },
    AuditStatus {
        job: crate::agent::auditor::AuditJob,
    },
    AuditLog {
        prompt: crate::agent::auditor::AuditPromptStep,
    },
    AuditTrace {
        job_id: String,
        trace: crate::agent::reviewer::ReviewTraceStep,
    },
    AuditLogExported {
        path: PathBuf,
        bytes: u64,
    },
    AuditReportExported {
        path: PathBuf,
        bytes: u64,
    },
    AuditPaused {
        paused: bool,
    },
    AuditResumed {
        job: crate::agent::auditor::AuditJob,
    },
    AuditCancelled {
        cancelled: bool,
    },
    AuditSessions {
        sessions: Vec<crate::agent::auditor::AuditSession>,
    },
    AuditSessionLoaded {
        view: crate::agent::auditor::AuditSessionView,
    },
    AuditSessionDeleted {
        deleted: bool,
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
    AgentTrace {
        job_id: String,
        trace: crate::agent::reviewer::ReviewTraceStep,
    },
    AgentLogExported {
        path: PathBuf,
        bytes: u64,
    },
    AgentDiff {
        patch: String,
    },
    AgentHistory {
        job_id: String,
        turns: Vec<AgentTurn>,
    },
    AgentPromptQueued {
        job: AgentJob,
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
    AgentRebased {
        job: AgentJob,
    },
    AgentRebaseFixStarted {
        job: AgentJob,
    },
    AgentSessions {
        sessions: Vec<AgentJob>,
    },
    SavedSessions {
        sessions: Vec<crate::sessions::SessionSummary>,
    },
    SavedSessionDeleted {
        id: String,
        deleted: bool,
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
            Self::CommitMessageRead { .. } => ResultKind::CommitMessageRead,
            Self::CommitMessageEditChecked { .. } => ResultKind::CommitMessageEditChecked,
            Self::CommitFileEditLoaded { .. } => ResultKind::CommitFileEditLoaded,
            Self::CommitMessageEdited { .. } => ResultKind::CommitMessageEdited,
            Self::CommitFileEdited { .. } => ResultKind::CommitFileEdited,
            Self::Diff { .. } => ResultKind::Diff,
            Self::WorktreeDiff { .. } => ResultKind::WorktreeDiff,
            Self::FileContents { .. } => ResultKind::FileContents,
            Self::FileBlame { .. } => ResultKind::FileBlame,
            Self::Status { .. } => ResultKind::Status,
            Self::Refs { .. } => ResultKind::Refs,
            Self::Stashes { .. } => ResultKind::Stashes,
            Self::PathsStaged { .. } => ResultKind::PathsStaged,
            Self::PathsUnstaged { .. } => ResultKind::PathsUnstaged,
            Self::PathsReverted { .. } => ResultKind::PathsReverted,
            Self::GitignoreUpdated { .. } => ResultKind::GitignoreUpdated,
            Self::Conflicts { .. } => ResultKind::Conflicts,
            Self::ConflictSides { .. } => ResultKind::ConflictSides,
            Self::ConflictResolved { .. } => ResultKind::ConflictResolved,
            Self::ConflictSideResolved { .. } => ResultKind::ConflictSideResolved,
            Self::Remotes { .. } => ResultKind::Remotes,
            Self::RemoteStatus { .. } => ResultKind::RemoteStatus,
            Self::RemoteTested => ResultKind::RemoteTested,
            Self::RemoteAdded { .. } => ResultKind::RemoteAdded,
            Self::RemoteUpdated { .. } => ResultKind::RemoteUpdated,
            Self::RemoteRemoved { .. } => ResultKind::RemoteRemoved,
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
            Self::DirectoryListing { .. } => ResultKind::DirectoryListing,
            Self::FileCreated { .. } => ResultKind::FileCreated,
            Self::PathRenamed { .. } => ResultKind::PathRenamed,
            Self::PathDeleted { .. } => ResultKind::PathDeleted,
            Self::SettingsLoaded { .. } => ResultKind::SettingsLoaded,
            Self::SettingsUpdated { .. } => ResultKind::SettingsUpdated,
            Self::Skills { .. } => ResultKind::Skills,
            Self::SkillLoaded { .. } => ResultKind::SkillLoaded,
            Self::SkillSaved { .. } => ResultKind::SkillSaved,
            Self::SkillDeleted { .. } => ResultKind::SkillDeleted,
            Self::SkillRepositories { .. } => ResultKind::SkillRepositories,
            Self::SkillRepositoryInstalled { .. } => ResultKind::SkillRepositoryInstalled,
            Self::SandboxImageRebuilt { .. } => ResultKind::SandboxImageRebuilt,
            Self::SandboxContainers { .. } => ResultKind::SandboxContainers,
            Self::SandboxContainersStopped { .. } => ResultKind::SandboxContainersStopped,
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
            Self::ReviewTrace { .. } => ResultKind::ReviewTrace,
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
            Self::AuditStarted { .. } => ResultKind::AuditStarted,
            Self::AuditStatus { .. } => ResultKind::AuditStatus,
            Self::AuditLog { .. } => ResultKind::AuditLog,
            Self::AuditTrace { .. } => ResultKind::AuditTrace,
            Self::AuditLogExported { .. } => ResultKind::AuditLogExported,
            Self::AuditReportExported { .. } => ResultKind::AuditReportExported,
            Self::AuditPaused { .. } => ResultKind::AuditPaused,
            Self::AuditResumed { .. } => ResultKind::AuditResumed,
            Self::AuditCancelled { .. } => ResultKind::AuditCancelled,
            Self::AuditSessions { .. } => ResultKind::AuditSessions,
            Self::AuditSessionLoaded { .. } => ResultKind::AuditSessionLoaded,
            Self::AuditSessionDeleted { .. } => ResultKind::AuditSessionDeleted,
            Self::AgentStarted { .. } => ResultKind::AgentStarted,
            Self::AgentStatus { .. } => ResultKind::AgentStatus,
            Self::AgentLog { .. } => ResultKind::AgentLog,
            Self::AgentTrace { .. } => ResultKind::AgentTrace,
            Self::AgentLogExported { .. } => ResultKind::AgentLogExported,
            Self::AgentDiff { .. } => ResultKind::AgentDiff,
            Self::AgentHistory { .. } => ResultKind::AgentHistory,
            Self::AgentPromptQueued { .. } => ResultKind::AgentPromptQueued,
            Self::AgentPaused { .. } => ResultKind::AgentPaused,
            Self::AgentResumed { .. } => ResultKind::AgentResumed,
            Self::AgentAnswered { .. } => ResultKind::AgentAnswered,
            Self::AgentCancelled { .. } => ResultKind::AgentCancelled,
            Self::AgentDiscarded { .. } => ResultKind::AgentDiscarded,
            Self::AgentMerged { .. } => ResultKind::AgentMerged,
            Self::AgentRebased { .. } => ResultKind::AgentRebased,
            Self::AgentRebaseFixStarted { .. } => ResultKind::AgentRebaseFixStarted,
            Self::AgentSessions { .. } => ResultKind::AgentSessions,
            Self::SavedSessions { .. } => ResultKind::SavedSessions,
            Self::SavedSessionDeleted { .. } => ResultKind::SavedSessionDeleted,
            Self::Activity { .. } => ResultKind::Activity,
            Self::Shutdown => ResultKind::Shutdown,
        }
    }
}

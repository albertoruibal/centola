pub mod agent;
pub mod commands;
pub mod events;
pub mod models;
pub mod sessions;
pub mod settings;
pub mod time;

pub use agent::auditor::{
    AuditConfidence, AuditFinding, AuditJob, AuditJobState, AuditPromptStep, AuditReportFormat,
    AuditScope, AuditSession, AuditSessionView, AuditSeverity,
};
pub use agent::coder::{MERGE_ON_FINISH_COMMAND, strip_merge_command};
pub use agent::reviewer::{
    CompareMode, DiffRefs, ReviewChanges, ReviewComment, ReviewCommentStage, ReviewCommentStatus,
    ReviewCommitInfo, ReviewCompareInfo, ReviewFile, ReviewJob, ReviewJobState, ReviewOutputKind,
    ReviewOutputSegment, ReviewPostResult, ReviewPromptStep, ReviewRequest, ReviewSession,
    ReviewSessionView, ReviewTraceStep,
};
pub use agent::{
    AgentAnswer, AgentImage, AgentJob, AgentJobState, AgentLogExport, AgentOption, AgentPromptStep,
    AgentQuestion, AgentTaskMode, AgentTodo, AgentTodoStatus, AgentTurn, AgentTurnRole,
    ContextUsage, RunJobState,
};
pub use commands::{Command, CommandEnvelope, CommandKind, RequestId};
pub use events::{CommandResult, ErrorPayload, Event, LogLevel, ResultKind};
pub use models::{
    ActivityEntry, ActivitySnapshot, BlameLine, ChangedFile, Commit, CommitDetails, ConflictEntry,
    ConflictResolution, ConflictSides, FileContents, FileNodeInfo, GitError, OperationKind,
    RebaseAction, RebasePlan, RebasePlanItem, RebaseTodoItem, RefInfo, RefKind, RemoteInfo,
    RemoteStatus, RepoId, RepoInfo, RepoStatus, ResetMode, SandboxContainerInfo, StashEntry,
    StatusEntry, StatusFile, SubmoduleInfo, SubmoduleState, WorktreeInfo,
};
pub use sessions::{SessionKind, SessionState, SessionSummary, StoredSession};
pub use settings::{
    AUDIT_DOCKERFILE, AgentSettings, AgentSettingsPatch, AiModelInfo, AiSettingsPatch,
    AskUserPluginPatch, AuditRule, AuditRulePatch, BrowserPluginPatch, CommitRule, CommitRulePatch,
    DEFAULT_CONTEXT_BUDGET_PERCENT, DEFAULT_DOCKERFILE, DEFAULT_EXEC_TIMEOUT_MS,
    DEFAULT_FIRECRAWL_URL, DEFAULT_INCLUDE_INSTRUCTIONS, DEFAULT_SANDBOX_CPUS,
    DEFAULT_SANDBOX_DISPLAY, DEFAULT_SANDBOX_DISPLAY_SIZE, DEFAULT_SANDBOX_MEMORY_MB,
    DEFAULT_SANDBOX_TMPFS_MB, DiffView, FirecrawlPluginPatch, ForgeInfo, ForgeKind,
    ForgePreference, FunctionPluginsPatch, GitHubPatch, GitLabPatch, ModelRef, ProviderModel,
    ProviderPatch, PublicAgentSettings, PublicAiSettings, PublicAskUserSettings,
    PublicBrowserSettings, PublicFirecrawlSettings, PublicFunctionPlugins, PublicGitHub,
    PublicGitLab, PublicProvider, PublicSettings, PublicSkill, PublicSkillDocument,
    PublicSkillsSettings, PublicUiSettings, REVIEWER_DOCKERFILE, ReviewRule, ReviewRulePatch,
    ReviewSeverity, SandboxBackend, SettingsPatch, SkillInstallReport, SkillRepositoryInfo,
    SkillsPatch, Theme, UiSettingsPatch, default_ignore_globs, normalize_sandbox_display,
    parse_sandbox_display,
};

pub(crate) fn is_false(value: &bool) -> bool {
    !*value
}

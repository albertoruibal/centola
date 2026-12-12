use super::*;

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

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::agent::AgentJob;
use crate::agent::auditor::AuditJob;
use crate::agent::reviewer::ReviewSession;

/// Which harness produced a persisted session. Reviewer and coder sessions
/// share the same store and model-log journal, but stay distinguishable in the
/// UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    #[serde(rename = "review", alias = "reviewer")]
    Reviewer,
    #[serde(rename = "agent", alias = "coder")]
    Coder,
    #[serde(rename = "audit", alias = "auditor")]
    Auditor,
}

impl SessionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reviewer => "review",
            Self::Coder => "agent",
            Self::Auditor => "audit",
        }
    }

    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "review" | "reviewer" => Some(Self::Reviewer),
            "agent" | "coder" => Some(Self::Coder),
            "audit" | "auditor" => Some(Self::Auditor),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Running,
    Paused,
    AwaitingInput,
    Done,
    Error,
    Cancelled,
}

impl SessionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Paused => "paused",
            Self::AwaitingInput => "awaiting_input",
            Self::Done => "done",
            Self::Error => "error",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "running" => Some(Self::Running),
            "paused" => Some(Self::Paused),
            "awaiting_input" => Some(Self::AwaitingInput),
            "done" => Some(Self::Done),
            "error" => Some(Self::Error),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

/// A persisted session envelope. Harness-specific fields are kept in `content`
/// so unknown payloads round-trip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredSession {
    pub id: String,
    pub repo_path: PathBuf,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(flatten)]
    pub content: Map<String, Value>,
}

/// One row in the unified saved-sessions list. Both variants share the common
/// list fields; the embedded payload gives the UI its type-specific cells.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    pub kind: SessionKind,
    pub title: String,
    pub state: SessionState,
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<ReviewSession>,
    #[serde(
        default,
        rename = "agent",
        alias = "coder",
        skip_serializing_if = "Option::is_none"
    )]
    pub coder: Option<AgentJob>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auditor: Option<AuditJob>,
}

impl StoredSession {
    /// The harness that produced this session. Older review sessions predate
    /// the explicit `kind` discriminator; they are recognized by their payload.
    pub fn kind(&self) -> Option<SessionKind> {
        if let Some(kind) = self.content.get("kind").and_then(Value::as_str) {
            return SessionKind::from_wire(kind);
        }
        (self.content.contains_key("job") && self.content.contains_key("changes"))
            .then_some(SessionKind::Reviewer)
    }

    pub fn job_state(&self) -> Option<SessionState> {
        self.content
            .get("job")?
            .get("state")?
            .as_str()
            .and_then(SessionState::from_wire)
    }

    pub fn set_job_state(&mut self, state: SessionState) {
        let job = self
            .content
            .entry("job".to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !job.is_object() {
            *job = Value::Object(Map::new());
        }
        if let Some(job) = job.as_object_mut() {
            job.insert("state".to_owned(), Value::String(state.as_str().to_owned()));
        }
    }

    pub fn clear_job_error(&mut self) {
        if let Some(job) = self.content.get_mut("job").and_then(Value::as_object_mut) {
            job.insert("error".to_owned(), Value::Null);
        }
    }
}

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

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

/// A persisted review session envelope. Review-specific fields are kept in
/// `content` until the review models land, so unknown payloads round-trip.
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

impl StoredSession {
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

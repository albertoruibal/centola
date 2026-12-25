use serde::{Deserialize, Serialize};

/// UI-facing agent types live here (like `types/agent/reviewer/`) so the UI and the
/// dispatcher can use them; the backend-only checkpoint stays in
/// `backend/agent/coder/` because it contains `ChatMessage`.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentTaskMode {
    Plan,
    Ask,
    #[default]
    Build,
}

impl AgentTaskMode {
    /// Plan and Ask only inspect the repository: no file writes, no commits,
    /// no builds/tests/installs/fetches, and `finish` leaves the worktree alone.
    pub fn is_read_only(self) -> bool {
        matches!(self, Self::Plan | Self::Ask)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Plan => "Plan",
            Self::Ask => "Ask",
            Self::Build => "Build",
        }
    }

    /// The slash command that selects this mode in a coder prompt.
    pub fn command(self) -> &'static str {
        match self {
            Self::Plan => "/plan",
            Self::Ask => "/ask",
            Self::Build => "/build",
        }
    }

    /// Every mode, in the order the composer hints list them.
    pub const ALL: &'static [Self] = &[Self::Plan, Self::Ask, Self::Build];

    /// Parse a leading slash command (`/plan`, `/ask`, `/build`) followed by
    /// whitespace or the end of the text. Returns the mode and the remaining
    /// prompt text. Near misses like `/planning` are not commands.
    pub fn parse_command(text: &str) -> Option<(Self, &str)> {
        let trimmed = text.trim();
        for mode in Self::ALL {
            let Some(rest) = trimmed.strip_prefix(mode.command()) else {
                continue;
            };
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                return Some((*mode, rest.trim_start()));
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentTodoStatus {
    Pending,
    InProgress,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTodo {
    pub text: String,
    pub status: AgentTodoStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentQuestion {
    pub id: String,
    pub tool_call_id: String,
    pub prompt: String,
    pub options: Vec<AgentOption>,
    #[serde(default = "default_true")]
    pub allow_free_text: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAnswer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_text: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentJobState {
    Running,
    AwaitingInput {
        question: AgentQuestion,
    },
    Done {
        commits: Vec<String>,
    },
    Paused {
        reason: String,
        commits: Vec<String>,
    },
    Cancelled {
        commits: Vec<String>,
    },
    Failed {
        error: String,
    },
}

impl AgentJobState {
    /// Wire/session state name (`running`, `paused`, ...). `AwaitingInput`
    /// maps to its own wire state; `Failed` maps to the existing `error`.
    pub fn as_wire(&self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::AwaitingInput { .. } => "awaiting_input",
            Self::Done { .. } => "done",
            Self::Paused { .. } => "paused",
            Self::Cancelled { .. } => "cancelled",
            Self::Failed { .. } => "error",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentTurnRole {
    User,
    Assistant,
    Question,
    Answer,
}

/// One human-readable turn in an agent session's conversation. The raw model
/// requests and outputs stay in the prompt journal; this is the transcript the
/// session tab renders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTurn {
    pub role: AgentTurnRole,
    pub text: String,
    /// Model step for assistant turns; the current step for user prompts.
    #[serde(default)]
    pub step: u32,
    #[serde(default)]
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentJob {
    pub id: String,
    /// Short human title for the session: the first non-empty line of the
    /// task. Kept on the job so restored sessions show a useful tab title.
    #[serde(default)]
    pub title: String,
    pub mode: AgentTaskMode,
    pub state: AgentJobState,
    #[serde(default)]
    pub todos: Vec<AgentTodo>,
    #[serde(default)]
    pub commits: Vec<String>,
    pub resumable: bool,
    #[serde(default)]
    pub prompt_count: u32,
    /// Number of transcript turns (user prompts plus assistant replies).
    #[serde(default)]
    pub history_count: u32,
    /// Accumulated model time across every prompt, matching the review job's
    /// `llm_duration_ms` so both session kinds show a comparable Time value.
    #[serde(default)]
    pub llm_duration_ms: u64,
    #[serde(default)]
    pub trace: Vec<crate::agent::reviewer::ReviewTraceStep>,
    pub diff_bytes: u64,
    pub diff_preview: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_usage: Option<crate::agent::ContextUsage>,
}

/// Mirrors `ReviewPromptStep` so the existing prompt journal and model-log
/// widget can be reused for agent sessions.
pub type AgentPromptStep = crate::agent::reviewer::ReviewPromptStep;

/// Complete coding-agent model log exported for outside diagnosis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentLogExport {
    pub job: AgentJob,
    #[serde(default)]
    pub prompts: Vec<AgentPromptStep>,
    #[serde(default)]
    pub history: Vec<AgentTurn>,
    /// Effective sandbox shell timeout when the job started.
    #[serde(default)]
    pub exec_timeout_ms: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_states_cover_every_variant() {
        assert_eq!(AgentJobState::Running.as_wire(), "running");
        assert_eq!(
            AgentJobState::AwaitingInput {
                question: AgentQuestion {
                    id: "q".to_owned(),
                    tool_call_id: "call".to_owned(),
                    prompt: "?".to_owned(),
                    options: Vec::new(),
                    allow_free_text: true,
                }
            }
            .as_wire(),
            "awaiting_input"
        );
        assert_eq!(
            AgentJobState::Failed {
                error: "boom".to_owned()
            }
            .as_wire(),
            "error"
        );
    }

    #[test]
    fn mode_commands_round_trip_and_reject_near_misses() {
        assert_eq!(AgentTaskMode::Plan.command(), "/plan");
        assert_eq!(AgentTaskMode::Ask.command(), "/ask");
        assert_eq!(AgentTaskMode::Build.command(), "/build");
        for mode in AgentTaskMode::ALL {
            assert_eq!(
                AgentTaskMode::parse_command(&format!("  {}  do it  ", mode.command())),
                Some((*mode, "do it"))
            );
            assert_eq!(
                AgentTaskMode::parse_command(mode.command()),
                Some((*mode, ""))
            );
        }
        assert_eq!(
            AgentTaskMode::parse_command("  /build\nnext line "),
            Some((AgentTaskMode::Build, "next line"))
        );
        assert_eq!(AgentTaskMode::parse_command("/planning the work"), None);
        assert_eq!(AgentTaskMode::parse_command("/builder"), None);
        assert_eq!(AgentTaskMode::parse_command("please /plan this"), None);
        assert_eq!(AgentTaskMode::parse_command(""), None);
    }

    #[test]
    fn question_defaults_allow_free_text() {
        let question: AgentQuestion = serde_json::from_value(serde_json::json!({
            "id": "q",
            "toolCallId": "call",
            "prompt": "pick",
            "options": [{ "label": "a" }]
        }))
        .expect("deserialize");
        assert!(question.allow_free_text);
    }
}

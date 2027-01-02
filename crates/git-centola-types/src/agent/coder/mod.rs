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

/// Slash command that enables "Merge on finish" from anywhere in a coder
/// prompt. Only a standalone `/merge` token counts; text such as `/merging`
/// is ordinary prompt text.
pub const MERGE_ON_FINISH_COMMAND: &str = "/merge";

/// Remove every standalone `/merge` token from `text` and report whether at
/// least one was found. The token may appear at the start, middle, or end of
/// the prompt, and the remaining text keeps its line breaks and wording.
pub fn strip_merge_command(text: &str) -> (String, bool) {
    let mut found = false;
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let mut kept: Vec<&str> = Vec::new();
        for token in line.split(' ') {
            if token == MERGE_ON_FINISH_COMMAND {
                found = true;
            } else {
                kept.push(token);
            }
        }
        lines.push(kept.join(" "));
    }
    let mut cleaned = lines.join("\n");
    if found {
        // Collapse the extra spaces left behind by removing the token, while
        // preserving intentional line breaks.
        cleaned = cleaned
            .split('\n')
            .map(|line| {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    String::new()
                } else {
                    line.split_whitespace().collect::<Vec<_>>().join(" ")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        cleaned = cleaned.trim().to_owned();
    }
    (cleaned, found)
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
/// One image attached to a user prompt. `data` is base64 without the
/// `data:<media-type>;base64,` prefix so the same value can be sent to
/// OpenAI-compatible and Anthropic endpoints and persisted in sessions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentImage {
    pub media_type: String,
    pub data: String,
}

impl AgentImage {
    pub fn data_uri(&self) -> String {
        format!("data:{};base64,{}", self.media_type, self.data)
    }

    /// Parse a `data:<media-type>;base64,<data>` URL into an image.
    pub fn from_data_uri(uri: &str) -> Option<Self> {
        let rest = uri.trim().strip_prefix("data:")?;
        let (meta, data) = rest.split_once(',')?;
        let media_type = meta.strip_suffix(";base64")?;
        if media_type.is_empty() || data.is_empty() {
            return None;
        }
        Some(Self {
            media_type: media_type.to_owned(),
            data: data.to_owned(),
        })
    }
}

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
    /// Images attached to this user prompt, in attachment order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<AgentImage>,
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
    pub trace: Vec<crate::agent::reviewer::LeanTraceStep>,
    pub diff_bytes: u64,
    pub diff_preview: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_usage: Option<crate::agent::ContextUsage>,
    /// Set when this job's result was merged into the repository. The backend
    /// removes the saved session and worktree; the UI closes the tab when it
    /// observes this flag on a status update.
    #[serde(default)]
    pub merged: bool,
    /// Whether the run operates on the repository's own checkout instead of a
    /// scratch worktree (conflict-fix and main-worktree sessions). Such jobs
    /// cannot be rebased or merged.
    #[serde(default)]
    pub live: bool,
    /// Whether this session runs in the repository's main worktree with
    /// writable git access. Opt-in per session.
    #[serde(default)]
    pub main_worktree: bool,
    /// Whether the run automatically rebases and merges when it finishes.
    #[serde(default)]
    pub merge_on_finish: bool,
    /// True while the rebase/fix/merge loop is running, so the UI keeps polling
    /// between conflict-fix turns.
    #[serde(default)]
    pub merge_in_progress: bool,
    /// Host loopback port where this job's sandbox exposes its VNC server, when
    /// the VNC viewer is enabled for the sandbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vnc_port: Option<u16>,
}

impl AgentJob {
    /// Whether a paused or finished run still has changes waiting for a merge.
    /// Merged results, live checkouts, main-worktree sessions, a merge loop
    /// that is already running, and terminal states with neither commits nor a
    /// diff have nothing left to merge.
    pub fn has_changes_to_merge(&self) -> bool {
        if self.merged || self.live || self.main_worktree || self.merge_in_progress {
            return false;
        }
        match &self.state {
            AgentJobState::Running | AgentJobState::AwaitingInput { .. } => false,
            AgentJobState::Done { commits }
            | AgentJobState::Paused { commits, .. }
            | AgentJobState::Cancelled { commits } => {
                !commits.is_empty() || !self.commits.is_empty() || self.diff_bytes > 0
            }
            AgentJobState::Failed { .. } => !self.commits.is_empty() || self.diff_bytes > 0,
        }
    }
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
    /// Full tool-call trace with every input and output.
    #[serde(default)]
    pub trace: Vec<crate::agent::reviewer::ReviewTraceStep>,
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
    fn merge_command_is_removed_from_anywhere_in_a_prompt() {
        assert_eq!(
            strip_merge_command("/merge fix the test"),
            ("fix the test".to_owned(), true)
        );
        assert_eq!(
            strip_merge_command("fix the test /merge"),
            ("fix the test".to_owned(), true)
        );
        assert_eq!(
            strip_merge_command("fix\nthe /merge test"),
            ("fix\nthe test".to_owned(), true)
        );
        assert_eq!(strip_merge_command("/merge"), (String::new(), true));
        assert_eq!(
            strip_merge_command("fix /merge /merge test"),
            ("fix test".to_owned(), true)
        );
        assert_eq!(
            strip_merge_command("/merging the branch"),
            ("/merging the branch".to_owned(), false)
        );
        assert_eq!(
            strip_merge_command("please/merge this"),
            ("please/merge this".to_owned(), false)
        );
        assert_eq!(
            strip_merge_command("fix the test"),
            ("fix the test".to_owned(), false)
        );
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

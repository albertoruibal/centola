use super::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCheckpoint {
    pub version: u32,
    pub step: usize,
    /// Step and LLM time at the start of the current user prompt. The round and
    /// time limits apply to `step - turn_start_step` and
    /// `llm_ms - turn_start_llm_ms`, so a follow-up prompt starts fresh while
    /// prompt step ids stay monotonic.
    #[serde(default)]
    pub turn_start_step: usize,
    #[serde(default)]
    pub turn_start_llm_ms: u64,
    pub messages: Vec<ChatMessage>,
    pub llm_ms: u64,
    pub questions_asked: u32,
    pub capped_rounds: u32,
    pub pending_question: Option<AgentQuestion>,
    pub todos: Vec<AgentTodo>,
    pub last_commit: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn make_checkpoint(
    step: usize,
    turn_start_step: usize,
    messages: &[ChatMessage],
    llm_ms: u64,
    turn_start_llm_ms: u64,
    questions_asked: u32,
    capped_rounds: u32,
    pending_question: Option<AgentQuestion>,
    todos: &[AgentTodo],
    last_commit: Option<String>,
) -> AgentCheckpoint {
    AgentCheckpoint {
        version: CHECKPOINT_VERSION,
        step,
        turn_start_step,
        turn_start_llm_ms,
        messages: messages.to_vec(),
        llm_ms,
        questions_asked,
        capped_rounds,
        pending_question,
        todos: todos.to_vec(),
        last_commit,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn set_checkpoint(
    handle: &AgentHandle,
    step: usize,
    turn_start_step: usize,
    messages: &[ChatMessage],
    llm_ms: u64,
    turn_start_llm_ms: u64,
    questions_asked: u32,
    capped_rounds: u32,
    pending_question: Option<AgentQuestion>,
    todos: &[AgentTodo],
    last_commit: Option<String>,
) {
    handle.set_checkpoint(Some(make_checkpoint(
        step,
        turn_start_step,
        messages,
        llm_ms,
        turn_start_llm_ms,
        questions_asked,
        capped_rounds,
        pending_question,
        todos,
        last_commit,
    )));
    handle.persist();
}

pub(super) fn set_messages(handle: &AgentHandle, messages: &[ChatMessage]) {
    handle.set_messages(messages.to_vec());
}

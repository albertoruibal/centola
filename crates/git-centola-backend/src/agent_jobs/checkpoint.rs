use super::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCheckpoint {
    pub version: u32,
    pub step: usize,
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
    messages: &[ChatMessage],
    llm_ms: u64,
    questions_asked: u32,
    capped_rounds: u32,
    pending_question: Option<AgentQuestion>,
    todos: &[AgentTodo],
    last_commit: Option<String>,
) -> AgentCheckpoint {
    AgentCheckpoint {
        version: CHECKPOINT_VERSION,
        step,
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
    messages: &[ChatMessage],
    llm_ms: u64,
    questions_asked: u32,
    capped_rounds: u32,
    pending_question: Option<AgentQuestion>,
    todos: &[AgentTodo],
    last_commit: Option<String>,
) {
    handle.set_checkpoint(Some(make_checkpoint(
        step,
        messages,
        llm_ms,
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

use super::*;

pub(super) fn fresh_messages(config: &AgentRunConfig) -> Vec<ChatMessage> {
    vec![
        ChatMessage {
            role: "system".to_owned(),
            content: system_prompt(config),
            tool_call_id: None,
            tool_calls: Vec::new(),
        },
        ChatMessage {
            role: "user".to_owned(),
            content: config.task.clone(),
            tool_call_id: None,
            tool_calls: Vec::new(),
        },
    ]
}

pub(super) fn system_prompt(config: &AgentRunConfig) -> String {
    let mode = match config.mode {
        AgentTaskMode::Fix => {
            "Fix mode: diagnose the defect, make the smallest faithful repair, run the relevant check, and commit."
        }
        AgentTaskMode::Plan => {
            "Plan mode: this run is read-only. Do not modify, create, or delete files, run shell commands, or commit. Inspect the repository and call finish with a concrete implementation plan: the affected files and symbols, the intended approach, risks, and the checks that should be run."
        }
        AgentTaskMode::Feature => {
            "Feature mode: follow existing repo patterns, keep a todo_write plan, add or update tests, run the test command, and commit in logical steps."
        }
        AgentTaskMode::Tests => {
            "Tests mode: add or repair tests; prove them red/green where practical."
        }
        AgentTaskMode::Refactor => {
            "Refactor mode: preserve behavior, then run the existing test suite."
        }
        AgentTaskMode::Build => {
            "Build mode: treat this as one end-to-end change. Diagnose any defect, implement the feature following existing repo patterns, keep a todo_write plan, add or update tests, refactor where it reduces risk while preserving behavior, run the project check, and commit in logical steps."
        }
    };
    let test = if config.mode == AgentTaskMode::Plan {
        String::new()
    } else {
        config
            .test_command
            .as_deref()
            .filter(|command| !command.trim().is_empty())
            .map(|command| {
                format!(
                    "The project's test command is `{command}`; run it through bash when relevant. "
                )
            })
            .unwrap_or_default()
    };
    format!(
        "You are Centola's coding agent. Work only inside the scratch worktree. \
         Use the structured tools to read, search, write, edit, and commit. \
         bash runs inside a container where only /workspace (the repo) and /tmp exist; \
         git is unavailable by default (if this run enabled it, git is read-only — use scratch_commit, not git commit); \
         network is disabled unless the session enabled it. Do not install anything unless asked. \
         {mode} {test}\
         If you use todo_write, keep its statuses current and mark each item done as its work completes. \
         When the task is complete, call finish with a summary of what changed, which checks you ran and their result, and any remaining risk."
    )
}

pub(super) fn build_request(
    provider: &StoredProvider,
    messages: &[ChatMessage],
    limit_ask: bool,
    mode: AgentTaskMode,
) -> Value {
    let mut request = json!({
        "model": provider.model,
        "messages": messages.iter().map(to_wire).collect::<Vec<_>>(),
        "tools": native_tools(mode),
        "tool_choice": if limit_ask { "required" } else { "auto" },
    });
    if provider.max_tokens > 0 {
        request["max_tokens"] = json!(provider.max_tokens);
    }
    request
}

pub(super) fn native_tools(mode: AgentTaskMode) -> Vec<Value> {
    tool_definitions()
        .into_iter()
        .filter(|tool| tool_allowed_in_mode(mode, &tool.name))
        .map(|tool| {
            json!({
                "type": "function",
                "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                }
            })
        })
        .collect()
}

pub(super) fn message_budget(provider: &StoredProvider, mode: AgentTaskMode) -> usize {
    let tools = serde_json::to_string(&native_tools(mode)).unwrap_or_default();
    let reserve = estimate_tokens(&tools).saturating_add(1024);
    (provider.context_window as usize)
        .saturating_sub(reserve)
        .max(1024)
}

pub(super) fn tool_allowed_in_mode(mode: AgentTaskMode, name: &str) -> bool {
    match mode {
        AgentTaskMode::Plan => matches!(
            name,
            "list_files"
                | "read_file"
                | "search_code"
                | "git_log"
                | "show_commit"
                | "todo_write"
                | "ask_user"
                | "finish"
        ),
        _ => true,
    }
}

pub(super) fn chat_error(error: ChatError) -> String {
    match error {
        ChatError::Backend(error) => error.to_string(),
        ChatError::ContextOverflow { message, .. } => message,
    }
}

pub(super) fn assistant_message(
    content: String,
    tool_calls: Vec<crate::agent::tools::ToolCall>,
) -> ChatMessage {
    ChatMessage {
        role: "assistant".to_owned(),
        content,
        tool_call_id: None,
        tool_calls,
    }
}

pub(super) fn user_message(content: &str) -> ChatMessage {
    ChatMessage {
        role: "user".to_owned(),
        content: content.to_owned(),
        tool_call_id: None,
        tool_calls: Vec::new(),
    }
}

pub(super) fn tool_message(tool_call_id: String, content: String) -> ChatMessage {
    ChatMessage {
        role: "tool".to_owned(),
        content,
        tool_call_id: Some(tool_call_id),
        tool_calls: Vec::new(),
    }
}

pub(super) fn make_question(
    call: &crate::agent::tools::ToolCall,
    request: AskUserRequest,
    questions_asked: u32,
) -> AgentQuestion {
    AgentQuestion {
        id: format!("q{questions_asked}"),
        tool_call_id: call.id.clone(),
        prompt: request.prompt,
        options: request.options,
        allow_free_text: request.allow_free_text,
    }
}

pub(super) enum ParkOutcome {
    Answered(String),
    Paused,
    TimedOut,
    Cancelled,
}

pub(super) async fn ask_question(
    handle: &AgentHandle,
    question: &AgentQuestion,
    timeout_ms: u64,
) -> ParkOutcome {
    // Install the channel before publishing AwaitingInput so an answer can
    // never race the sender installation.
    let receiver = handle.install_answer_channel();
    handle.set_state(AgentJobState::AwaitingInput {
        question: question.clone(),
    });

    let cancel = handle.cancel_token();
    let outcome = tokio::select! {
        answer = receiver => match answer {
            Ok(answer) => ParkOutcome::Answered(answer_text(answer)),
            Err(_) => ParkOutcome::Paused,
        },
        _ = wait_paused(handle) => ParkOutcome::Paused,
        _ = cancel.cancelled() => ParkOutcome::Cancelled,
        _ = sleep_optional(timeout_ms) => ParkOutcome::TimedOut,
    };
    if matches!(outcome, ParkOutcome::Answered(_)) {
        handle.set_state(AgentJobState::Running);
    }
    outcome
}

pub(super) fn answer_text(answer: AgentAnswer) -> String {
    match answer.option {
        Some(label) => format!("selected: {label}"),
        None => answer.free_text.unwrap_or_default(),
    }
}

pub(super) async fn wait_paused(handle: &AgentHandle) {
    loop {
        if handle.is_paused() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub(super) async fn sleep_optional(ms: u64) {
    if ms == 0 {
        std::future::pending::<()>().await;
    } else {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }
}

pub(super) async fn snapshot_artifact(
    workspace: &AgentWorkspace,
    message: &str,
) -> (Vec<String>, String) {
    let _ = workspace.snapshot(message).await;
    let commits = workspace.commits().await.unwrap_or_default();
    let diff = workspace.diff().await.unwrap_or_default();
    (commits, diff)
}

/// A successful finish means the task is complete, so any items the model left
/// pending are no longer outstanding. This also covers capped rounds, where
/// todo_write is refused and only finish can run.
pub(super) fn mark_todos_done(todos: &mut [AgentTodo]) {
    for todo in todos {
        todo.status = AgentTodoStatus::Done;
    }
}

pub(super) async fn finish_state(
    handle: &AgentHandle,
    workspace: &AgentWorkspace,
    summary: &str,
) -> AgentJobState {
    let (commits, diff) = snapshot_artifact(workspace, "centola agent: final snapshot").await;
    handle.set_artifact(&diff);
    let state = AgentJobState::Done {
        summary: summary.to_owned(),
        commits,
    };
    handle.set_state(state.clone());
    state
}

pub(super) async fn paused_state(
    handle: &AgentHandle,
    workspace: &AgentWorkspace,
    reason: &str,
) -> AgentJobState {
    let (commits, diff) = snapshot_artifact(workspace, "centola agent: paused snapshot").await;
    handle.set_artifact(&diff);
    let state = AgentJobState::Paused {
        reason: reason.to_owned(),
        commits,
    };
    handle.set_state(state.clone());
    state
}

pub(super) async fn cancelled_state(
    handle: &AgentHandle,
    workspace: &AgentWorkspace,
) -> AgentJobState {
    let (commits, diff) = snapshot_artifact(workspace, "centola agent: cancelled snapshot").await;
    handle.set_artifact(&diff);
    handle.set_checkpoint(None);
    let state = AgentJobState::Cancelled { commits };
    handle.set_state(state.clone());
    state
}

pub(super) fn failed_state(handle: &AgentHandle, error: &str) -> AgentJobState {
    handle.set_checkpoint(None);
    let state = AgentJobState::Failed {
        error: error.to_owned(),
    };
    handle.set_state(state.clone());
    state
}

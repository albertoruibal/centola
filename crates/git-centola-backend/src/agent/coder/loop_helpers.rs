use super::*;
use crate::agent::plugins::FunctionPlugins;
use crate::agent::tools::ToolCatalogue;

pub(super) fn fresh_messages(config: &AgentRunConfig) -> Vec<ChatMessage> {
    vec![
        ChatMessage::system(system_prompt(config)),
        ChatMessage::user(config.task.clone()),
    ]
}

pub(super) fn system_prompt(config: &AgentRunConfig) -> String {
    let mode = match config.mode {
        AgentTaskMode::Plan => {
            "Plan mode: inspect the repository and produce an implementation plan. Do not modify the worktree or run builds, tests, installs, or dependency fetches; bash is for read-only inspection only and heavy commands are refused. Do not launch background commands or poll logs. The write_file, edit_file, and scratch_commit tools are unavailable, and finish does not commit. Call finish as soon as you have a concrete plan: the affected files and symbols, the intended approach, risks, and the checks that should be run later."
        }
        AgentTaskMode::Build => {
            "Build mode: diagnose the defect or implement the requested change following existing repo patterns. Keep the worktree clean, add or update tests when the change warrants it, run the relevant checks, and commit completed work with scratch_commit. Todo planning is optional; use todo_write only when it helps track multi-step work."
        }
    };
    let test = config
        .test_command
        .as_deref()
        .filter(|command| !command.trim().is_empty())
        .map(|command| match config.mode {
            AgentTaskMode::Plan => {
                format!("The project's test command is `{command}`; list it in the plan's checks, do not run it here. ")
            }
            AgentTaskMode::Build => {
                format!(
                    "The project's test command is `{command}`; run it through bash when relevant. "
                )
            }
        })
        .unwrap_or_default();
    let closing = match config.mode {
        AgentTaskMode::Plan => {
            "When the plan is ready, either call finish with the implementation plan, or reply with that plan directly."
        }
        AgentTaskMode::Build => {
            "When the task is complete, either call finish with a summary of what changed, which checks you ran and their result, and any remaining risk, or reply with that summary directly."
        }
    };
    format!(
        "You are Centola's coding agent. Work only inside the scratch worktree. \
         Use the structured tools to read, search, write, edit, and commit. \
         bash runs inside this repository's persistent sandbox container with the current worktree mounted; \
         every bash command starts at the repository root, so use relative paths without prefixing cd; \
         /tmp is scratch, and changes elsewhere in the container filesystem persist across runs; \
         git is available read-only (use scratch_commit, not git commit); \
         network is disabled unless the session enabled it. Do not install anything unless asked. \
         Keep the worktree free of temporary logs, build outputs, and scratch files; remove them before scratch_commit or finish. \
         {mode} {test}\
         {closing}"
    )
}

#[cfg(test)]
pub(super) fn build_request(
    provider: &StoredProvider,
    messages: &[ChatMessage],
    limit_ask: bool,
    mode: AgentTaskMode,
    streaming: bool,
    plugins: &FunctionPlugins,
) -> Value {
    let tools = tool_catalogue(mode, plugins);
    build_request_with_tools(provider, messages, limit_ask, streaming, &tools)
}

pub(super) fn build_request_with_tools(
    provider: &StoredProvider,
    messages: &[ChatMessage],
    limit_ask: bool,
    streaming: bool,
    tools: &ToolCatalogue,
) -> Value {
    crate::agent::engine::completion::chat_request(
        provider,
        messages,
        tools.native(),
        limit_ask,
        streaming,
    )
}

pub(super) fn tool_catalogue(mode: AgentTaskMode, plugins: &FunctionPlugins) -> ToolCatalogue {
    let mut tools: Vec<Value> = tool_definitions(mode)
        .into_iter()
        .filter(|tool| tool_allowed_in_mode(mode, &tool.name, plugins))
        .map(|tool| tool.native_json())
        .collect();
    tools.extend(plugins.native_tools());
    ToolCatalogue::from_native(tools)
}

#[cfg(test)]
pub(super) fn native_tools(mode: AgentTaskMode, plugins: &FunctionPlugins) -> Vec<Value> {
    tool_catalogue(mode, plugins).native().to_vec()
}

pub(super) fn tool_allowed_in_mode(
    mode: AgentTaskMode,
    name: &str,
    plugins: &FunctionPlugins,
) -> bool {
    match mode {
        AgentTaskMode::Plan => {
            matches!(
                name,
                "list_files"
                    | "read_file"
                    | "search_code"
                    | "git_log"
                    | "show_commit"
                    | "bash"
                    | "todo_write"
                    | "ask_user"
                    | "finish"
            ) || plugins.provides(name)
        }
        _ => true,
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
    let outcome = match outcome {
        ParkOutcome::Cancelled if handle.is_paused() && !handle.is_cancelled() => {
            ParkOutcome::Paused
        }
        other => other,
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
    base: &str,
    message: &str,
) -> (Vec<String>, String) {
    let _ = workspace.commit_all(message).await;
    let commits = workspace.commits_from(base).await.unwrap_or_default();
    let diff = workspace.diff_from(base).await.unwrap_or_default();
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

async fn terminal_artifact(
    handle: &AgentHandle,
    workspace: &AgentWorkspace,
    base: &str,
    message: &str,
) -> (Vec<String>, String) {
    if handle.mode() == AgentTaskMode::Plan {
        (Vec::new(), String::new())
    } else if workspace.rebase_in_progress().await.unwrap_or(false) {
        (handle.status().commits, String::new())
    } else {
        snapshot_artifact(workspace, base, message).await
    }
}

pub(super) async fn finish_state(
    handle: &AgentHandle,
    workspace: &AgentWorkspace,
    base: &str,
    summary: &str,
) -> AgentJobState {
    let (commits, diff) = terminal_artifact(handle, workspace, base, summary).await;
    if !diff.is_empty() {
        handle.set_artifact(&diff);
    }
    let state = AgentJobState::Done { commits };
    handle.set_state(state.clone());
    state
}

/// Terminal state for an operation interrupted by the stop controls. A pause
/// keeps the checkpoint and worktree so the run can be resumed; only an
/// explicit cancel clears them.
pub(super) async fn stopped_state(
    handle: &AgentHandle,
    workspace: &AgentWorkspace,
    base: &str,
) -> AgentJobState {
    if handle.is_paused() && !handle.is_cancelled() {
        paused_state(handle, workspace, base, "paused by user").await
    } else {
        cancelled_state(handle, workspace, base).await
    }
}

pub(super) async fn paused_state(
    handle: &AgentHandle,
    workspace: &AgentWorkspace,
    base: &str,
    reason: &str,
) -> AgentJobState {
    let (commits, diff) =
        terminal_artifact(handle, workspace, base, "centola agent: paused snapshot").await;
    if !diff.is_empty() {
        handle.set_artifact(&diff);
    }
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
    base: &str,
) -> AgentJobState {
    let (commits, diff) =
        terminal_artifact(handle, workspace, base, "centola agent: cancelled snapshot").await;
    if !diff.is_empty() {
        handle.set_artifact(&diff);
    }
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

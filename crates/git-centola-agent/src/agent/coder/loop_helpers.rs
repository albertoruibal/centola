use super::*;
use crate::agent::plugins::FunctionPlugins;
use crate::agent::tools::ToolCatalogue;

pub(super) fn fresh_messages_with(
    config: &AgentRunConfig,
    plugins: &FunctionPlugins,
    instructions: Option<String>,
) -> Vec<ChatMessage> {
    vec![
        ChatMessage::system(system_prompt_with_instructions(
            config,
            plugins,
            instructions.as_deref(),
        )),
        ChatMessage::user(config.task.clone()).with_images(super::chat_images(&config.images)),
    ]
}

/// Collect the repository instruction files for the run's worktree when the
/// setting is enabled. Live sessions read the repository checkout; scratch
/// sessions read their worktree.
pub(super) fn repository_instructions(
    config: &AgentRunConfig,
    workspace: &AgentWorkspace,
) -> Option<String> {
    if !config.include_instructions || !workspace.root.is_dir() {
        return None;
    }
    let files = instructions::collect_instruction_files(&workspace.root);
    instructions::instruction_prompt_block(&files)
}

#[cfg(test)]
pub(super) fn system_prompt(config: &AgentRunConfig, plugins: &FunctionPlugins) -> String {
    system_prompt_with_instructions(config, plugins, None)
}

pub(super) fn system_prompt_with_instructions(
    config: &AgentRunConfig,
    plugins: &FunctionPlugins,
    instructions: Option<&str>,
) -> String {
    let mode = match config.mode {
        AgentTaskMode::Plan => {
            "Plan mode: inspect only and produce an implementation plan with affected files/symbols, approach, risks, and checks. No edits, builds, tests, installs, or fetches; heavy bash is refused; no background commands or log polling; finish does not commit."
        }
        AgentTaskMode::Ask => {
            "Ask mode: answer the question about the project from the repository source. Inspect with read_file/search_code/list_files (and read-only bash); cite the files and symbols you relied on. No edits, builds, tests, installs, or fetches; heavy bash is refused; no background commands or log polling; finish does not commit."
        }
        AgentTaskMode::Build => {
            if config.conflict_fix {
                "Build mode in the main worktree: resolve every conflict and continue the operation with continue_operation; do not commit, abort, or skip it yourself."
            } else if config.main_worktree {
                "Build mode in the main worktree: implement on the checked-out branch; diagnose or implement the change following repo patterns; add tests when useful and commit completed work with git."
            } else if config.live {
                "Build mode in the live checkout: resolve every conflict and continue the operation with continue_operation; do not commit, abort, or skip it yourself."
            } else {
                "Build mode: the scratch branch is rebased onto the current base before you start, so implement on top of it; diagnose or implement the change following repo patterns; add tests when useful and commit completed work with scratch_commit."
            }
        }
    };
    let test = config
        .test_command
        .as_deref()
        .filter(|command| !command.trim().is_empty())
        .map(|command| match config.mode {
            AgentTaskMode::Plan => {
                format!("Test command: `{command}` (list it in the plan, do not run it). ")
            }
            AgentTaskMode::Ask => {
                format!("Test command: `{command}` (do not run it). ")
            }
            AgentTaskMode::Build => {
                format!("Test command: `{command}` (run it when relevant). ")
            }
        })
        .unwrap_or_default();
    let asking = if plugins.provides("ask_user") {
        match config.mode {
            AgentTaskMode::Plan => {
                " If the plan depends on a decision you cannot make from the repository, call ask_user and wait for the answer instead of guessing."
            }
            AgentTaskMode::Ask => {
                " If the question cannot be answered without a decision the user has to make, call ask_user and wait for the answer."
            }
            AgentTaskMode::Build => {
                " If a requirement is genuinely ambiguous or a choice is irreversible, call ask_user and wait for the answer instead of guessing."
            }
        }
    } else {
        ""
    };
    let closing = match config.mode {
        AgentTaskMode::Plan => "Call finish with the implementation plan when ready.",
        AgentTaskMode::Ask => "Call finish with the answer when ready.",
        AgentTaskMode::Build => {
            "Call finish with what changed, checks run, and remaining risk when complete."
        }
    };
    let location = if config.conflict_fix {
        "You are working directly in the repository's main worktree because an operation stopped on conflicts; keep it clean and never abort the operation.\n"
    } else if config.main_worktree {
        "You are working directly in the repository's main worktree with git write access; edits, git operations, and commits affect the user's checkout and current branch. Preserve unrelated work.\n"
    } else if config.live {
        "You are working in the repository's own checkout because an operation stopped on conflicts; keep it clean and never abort the operation.\n"
    } else {
        "Work only in the scratch worktree and keep it clean.\n"
    };
    let git_access = if config.conflict_fix {
        "git is writable, but use continue_operation to finish the operation and do not commit, abort, or skip it yourself"
    } else if config.main_worktree {
        "git is writable (git add/commit/branch affect the main worktree; use it carefully)"
    } else {
        "git is read-only (use scratch_commit, not git commit)"
    };
    let instructions = instructions
        .map(|block| format!("\n\n{block}"))
        .unwrap_or_default();
    format!(
        "Centola coding agent. {location} \
         Workflow: inspect with read_file/search_code/list_files (batch independent calls); use bash for builds, tests, and git, not file reading; edit with edit_file/write_file, never bash or python; settle the design before editing (keep the plan brief and do not restate a settled design across steps) and edit each block once instead of repeatedly rewriting it; if edit_file reports old_string not found, re-read that exact block and copy the current bytes rather than retrying from memory or git history; edit once you understand the code and batch all edits before verifying; avoid re-reading unrelated files; run only the narrowest relevant test while iterating and run full suites, clippy, or fmt at most once at the end; do not add temporary debug prints or probe code—reason from the existing assertion output; make a substantive fix rather than rerunning the same test; remove temp files and finish. \
         Commands start at the repo root; /tmp is scratch; {git_access}; network is off unless enabled; do not install unless asked. \
         {mode} {test}{asking}{closing}{instructions}"
    )
}

/// Tools the round/time-limit guard still executes: `finish` always, and
/// `ask_user` when its plugin is enabled, so a plan or answer that is blocked on
/// a decision can still ask the user instead of guessing.
pub(super) fn allowed_at_round_limit(name: &str, plugins: &FunctionPlugins) -> bool {
    name == "finish" || (name == "ask_user" && plugins.provides("ask_user"))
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

#[cfg(test)]
pub(super) fn tool_catalogue(mode: AgentTaskMode, plugins: &FunctionPlugins) -> ToolCatalogue {
    tool_catalogue_with_git(mode, plugins, false)
}

pub(super) fn tool_catalogue_with_git(
    mode: AgentTaskMode,
    plugins: &FunctionPlugins,
    git_write: bool,
) -> ToolCatalogue {
    let mut tools: Vec<Value> = tool_definitions_with_git(mode, git_write)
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
        AgentTaskMode::Plan | AgentTaskMode::Ask => {
            matches!(
                name,
                "list_files"
                    | "read_file"
                    | "search_code"
                    | "git_log"
                    | "show_commit"
                    | "bash"
                    | "todo_write"
                    | "finish"
            ) || plugins.provides(name)
        }
        AgentTaskMode::Build => name != "ask_user" || plugins.provides(name),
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

/// Guard nudges are one-shot: they describe the current turn's budget. Left in
/// the checkpointed conversation they poison later turns — after a plan hits
/// its round limit, the next prompt resumes into history that still says
/// "only finish is executable", and the model concludes there is nothing left
/// to do instead of implementing.
const TURN_GUARD_NUDGES: &[&str] = &[
    ROUND_LIMIT_NUDGE,
    PLAN_ROUND_LIMIT_NUDGE,
    ASK_ROUND_LIMIT_NUDGE,
    BUILD_PROGRESS_NUDGE,
    BUILD_MUTATION_NUDGE,
    BUILD_POLL_GUARD_NUDGE,
    TEXT_NUDGE,
    REBASE_NUDGE,
    CONFLICT_NUDGE,
];

pub(super) fn is_turn_guard_nudge(content: &str) -> bool {
    TURN_GUARD_NUDGES.contains(&content)
}

const STALE_TOOL_REFUSALS: &[&str] = &[
    "(round limit: only finish",
    "(this run does not allow file writes or commits",
    "(search budget:",
    "(read budget:",
    "(mutation phase:",
    "(build guard:",
    "(question budget exhausted",
];

/// Drop per-turn guard nudges and neutralise the refusal results they caused,
/// so a follow-up prompt starts from a clean history while keeping every tool
/// call paired with its result.
pub(super) fn strip_stale_turn_guards(messages: &mut Vec<ChatMessage>) {
    for message in messages.iter_mut() {
        if message.role == "user" && is_turn_guard_nudge(&message.content) {
            message.content.clear();
        } else if message.role == "tool"
            && STALE_TOOL_REFUSALS
                .iter()
                .any(|prefix| message.content.starts_with(prefix))
        {
            message.content =
                "(not executed: an earlier turn's guard refused this call; retry it now.)"
                    .to_owned();
        }
    }
    // An emptied user turn would be an invalid wire message, so drop it. Tool
    // results are never dropped: they must stay paired with their call.
    messages.retain(|message| !(message.role == "user" && message.content.is_empty()));
}

pub(super) fn answer_text(answer: AgentAnswer) -> String {
    match answer.option {
        Some(label) => format!("selected: {label}"),
        None => answer.free_text.unwrap_or_default(),
    }
}

/// Resolve once a prompt has been queued for the session, so an in-flight
/// model request can be dropped and the loop can add the prompt and continue.
pub(super) async fn wait_for_prompt(handle: &AgentHandle) {
    loop {
        if handle.has_pending_prompts() {
            return;
        }
        let notified = handle.prompt_notify.notified();
        if handle.has_pending_prompts() {
            return;
        }
        notified.await;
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
    if handle.mode().is_read_only() {
        (Vec::new(), String::new())
    } else if workspace.rebase_in_progress().await.unwrap_or(false) {
        (handle.status().commits, String::new())
    } else if workspace.is_live() {
        // Never commit the user's checkout on a session's behalf: an
        // in-progress merge/cherry-pick must be continued by the human or the
        // tool, and a live conflict session must not add a snapshot commit.
        let commits = workspace.commits_from(base).await.unwrap_or_default();
        let diff = workspace.diff_from(base).await.unwrap_or_default();
        (commits, diff)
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
    // The caller publishes the state: a run that still has to rebase and merge
    // keeps reporting `Running` until the merge resolves, so polling clients
    // never observe a terminal `Done` with `merged == false` in between.
    AgentJobState::Done { commits }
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

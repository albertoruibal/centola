use super::*;
use crate::agent::engine::budget::{
    MAX_CONTEXT_RETRIES, MAX_STREAM_RETRIES, adjust_budget_for_overflow, effective_context_window,
};
use crate::agent::engine::completion::{CompletionFailure, complete_once, wait_transient_retry};
use crate::agent::engine::run::prompt_step;
use crate::agent::plugins::FunctionPlugins;
use crate::agent::tools::messages_tokens;

pub(super) const PROMPT_TOO_LARGE_REASON: &str =
    "agent prompt is too large for the model context; raise Context or use a smaller task";
const VERIFICATION_GUARD_INTERVAL: usize = 6;
const SLOW_BASH_NOTE_MS: u64 = 20_000;

pub(super) fn job_repo(config: &AgentRunConfig) -> PathBuf {
    config.repo.clone()
}

fn context_budget_fraction(percent: u32) -> f64 {
    f64::from(percent.clamp(1, 100)) / 100.0
}

fn context_budget_cap(window: usize, percent: u32) -> usize {
    ((window as f64) * context_budget_fraction(percent))
        .floor()
        .max(1024.0) as usize
}

pub(super) fn coder_prompt_budget(
    provider: &StoredProvider,
    tools_tokens: usize,
    context_budget_percent: u32,
) -> usize {
    let cap = context_budget_cap(effective_context_window(provider), context_budget_percent);
    prompt_budget(provider.context_window as usize, provider, tools_tokens).min(cap)
}

/// Effective coder context limit shown in the status meter: the provider
/// window capped to the same prompt budget the coder actually enforces, so a
/// large-window run cannot fail at 72k while the status still reads 72k/1M.
pub(super) fn coder_context_window(
    provider: &StoredProvider,
    tools_tokens: usize,
    context_budget_percent: u32,
) -> u32 {
    coder_prompt_budget(provider, tools_tokens, context_budget_percent)
        .min(effective_context_window(provider))
        .min(u32::MAX as usize) as u32
}

pub(super) fn build_progress_limits(provider: &StoredProvider) -> (usize, u64) {
    let window = effective_context_window(provider);
    if window <= 16 * 1024 {
        (12, 90_000)
    } else if window <= 32 * 1024 {
        (16, 120_000)
    } else {
        (BUILD_PROGRESS_ROUNDS, BUILD_PROGRESS_LLM_MS)
    }
}

fn record_failed_prompt(
    handle: &AgentHandle,
    step: u32,
    request: &serde_json::Value,
    nudges: u32,
    duration_ms: u64,
    started_at_ms: u64,
    failure: CompletionFailure,
) -> String {
    let error = chat_error(failure.error).to_string();
    let mut prompt = prompt_step(0, step, request, nudges);
    prompt.duration_ms = duration_ms;
    prompt.started_at_ms = started_at_ms;
    prompt.error = Some(error.clone());
    prompt.segments = failure.segments;
    handle.push_prompt(prompt);
    error
}

/// Public entry point: run one agent loop and stop its sandbox when done.
pub async fn run_agent_job(deps: AgentDeps) -> AgentJobState {
    let AgentDeps {
        mut config,
        provider,
        api_key,
        workspace,
        sandbox,
        checkpoint,
        handle,
        plugins,
    } = deps;
    let state = run_agent_loop(
        &handle,
        &workspace,
        sandbox.as_ref(),
        &mut config,
        &provider,
        &api_key,
        checkpoint,
        &plugins,
    )
    .await;
    if let Some(sandbox) = sandbox {
        sandbox.stop().await;
    }
    state
}

/// Mode-dependent loop parameters. Rebuilt whenever the session's task mode
/// changes so a live switch takes effect on the next model request.
struct ModeContext {
    mode: AgentTaskMode,
    max_rounds: u32,
    max_llm_ms: u64,
    round_limit_nudge: &'static str,
    tools: crate::agent::tools::ToolCatalogue,
}

impl ModeContext {
    fn new(
        mode: AgentTaskMode,
        limits: &AgentLimits,
        plugins: &FunctionPlugins,
        git_write: bool,
    ) -> Self {
        let max_rounds = match mode {
            AgentTaskMode::Plan => limits.max_rounds.min(PLAN_MAX_ROUNDS),
            AgentTaskMode::Ask => limits.max_rounds.min(ASK_MAX_ROUNDS),
            AgentTaskMode::Build => limits.max_rounds,
        };
        let max_llm_ms = match mode {
            AgentTaskMode::Plan => limits.max_llm_ms.min(PLAN_MAX_LLM_MS),
            AgentTaskMode::Ask => limits.max_llm_ms.min(ASK_MAX_LLM_MS),
            AgentTaskMode::Build => limits.max_llm_ms,
        };
        let round_limit_nudge = match mode {
            AgentTaskMode::Plan => PLAN_ROUND_LIMIT_NUDGE,
            AgentTaskMode::Ask => ASK_ROUND_LIMIT_NUDGE,
            AgentTaskMode::Build => ROUND_LIMIT_NUDGE,
        };
        Self {
            mode,
            max_rounds,
            max_llm_ms,
            round_limit_nudge,
            tools: tool_catalogue_with_git(mode, plugins, git_write),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_agent_loop(
    handle: &AgentHandle,
    workspace: &AgentWorkspace,
    sandbox: Option<&Sandbox>,
    config: &mut AgentRunConfig,
    provider: &StoredProvider,
    api_key: &str,
    checkpoint: Option<AgentCheckpoint>,
    plugins: &FunctionPlugins,
) -> AgentJobState {
    let limits = config.limits.clone();
    let mut current = ModeContext::new(config.mode, &limits, plugins, config.main_worktree);
    let instructions = repository_instructions(config, workspace);
    let mut messages = checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.messages.clone())
        .unwrap_or_else(|| fresh_messages_with(config, plugins, instructions.clone()));
    if let Some(system) = messages.first_mut()
        && system.role == "system"
    {
        system.content = system_prompt_with_instructions(config, plugins, instructions.as_deref());
    }
    let mut step = checkpoint.as_ref().map_or(0, |checkpoint| checkpoint.step);
    let mut llm_ms = checkpoint
        .as_ref()
        .map_or(0, |checkpoint| checkpoint.llm_ms);
    let mut turn_start_step = checkpoint
        .as_ref()
        .map_or(0, |checkpoint| checkpoint.turn_start_step);
    let mut turn_start_llm_ms = checkpoint
        .as_ref()
        .map_or(0, |checkpoint| checkpoint.turn_start_llm_ms);
    let mut questions_asked = checkpoint
        .as_ref()
        .map_or(0, |checkpoint| checkpoint.questions_asked);
    let mut capped_rounds = checkpoint
        .as_ref()
        .map_or(0, |checkpoint| checkpoint.capped_rounds);
    let mut todos = checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.todos.clone())
        .unwrap_or_default();
    let mut last_commit = checkpoint
        .as_ref()
        .and_then(|checkpoint| checkpoint.last_commit.clone());
    let mut pending_question = checkpoint
        .as_ref()
        .and_then(|checkpoint| checkpoint.pending_question.clone());

    // Respect a pause or cancel requested between spawning the loop and this
    // point instead of reporting the job as running again.
    if handle.is_cancelled() {
        return cancelled_state(handle, workspace, &config.base_ref).await;
    }
    if handle.is_paused() {
        return paused_state(handle, workspace, &config.base_ref, "paused by user").await;
    }
    handle.set_state(AgentJobState::Running);
    handle.set_todos(todos.clone());
    if checkpoint.is_none() && handle.history().is_empty() {
        handle.append_user_turn_with_images(
            config.task.clone(),
            config.images.clone(),
            step as u32,
        );
        handle.persist();
    }
    // Seed a checkpoint before the first model call so pausing immediately
    // after start is still resumable.
    if handle.checkpoint().is_none() {
        set_checkpoint(
            handle,
            step,
            turn_start_step,
            &messages,
            llm_ms,
            turn_start_llm_ms,
            questions_asked,
            capped_rounds,
            pending_question.clone(),
            &todos,
            last_commit.clone(),
        );
    }

    // A resumed run re-asks the question that was pending when it paused.
    if let Some(question) = pending_question.clone() {
        handle.set_checkpoint(Some(make_checkpoint(
            step,
            turn_start_step,
            &messages,
            llm_ms,
            turn_start_llm_ms,
            questions_asked,
            capped_rounds,
            Some(question.clone()),
            &todos,
            last_commit.clone(),
        )));
        match ask_question(handle, &question, config.question_timeout_ms).await {
            ParkOutcome::Answered(text) => {
                handle.append_answer_turn(text.clone(), step as u32);
                messages.push(ChatMessage::tool(question.tool_call_id.clone(), text));
                pending_question = None;
                handle.set_state(AgentJobState::Running);
            }
            ParkOutcome::Paused | ParkOutcome::TimedOut => {
                return paused_state(
                    handle,
                    workspace,
                    &config.base_ref,
                    "paused while waiting for an answer",
                )
                .await;
            }
            ParkOutcome::Cancelled => {
                return stopped_state(handle, workspace, &config.base_ref).await;
            }
        }
    }

    let mut loop_detector = LoopDetector::default();
    let mut seen_calls: HashSet<String> = HashSet::new();
    let mut empty_searches = 0usize;
    let mut typo_reads = 0usize;
    let mut nudges = 0u32;
    let mut last_round_limit_nudge = false;
    let mut forced_wrapup = false;
    let mut bash_timeouts = 0usize;
    let mut background_polls = 0usize;
    let mut verification_runs = 0usize;
    let mut build_poll_guard = false;
    let mut progress_step = step;
    let mut progress_llm_ms = llm_ms;
    let mut progress_nudged = false;
    let mut forced_mutation = false;
    let (progress_rounds, progress_llm_budget) = build_progress_limits(provider);
    let mut context_budget = coder_prompt_budget(
        provider,
        current.tools.tokens(),
        config.context_budget_percent,
    );
    let mut token_drift = 1.0f64;
    let mut overflow_retries = 0usize;
    let cancel = handle.cancel_token();

    'run: loop {
        if handle.is_cancelled() {
            return cancelled_state(handle, workspace, &config.base_ref).await;
        }
        if handle.is_paused() {
            return paused_state(handle, workspace, &config.base_ref, "paused by user").await;
        }

        // The mode can be switched at any time, including while the run is
        // live. Pick the change up before the next model request: refresh the
        // mode-dependent limits and tools, the system prompt, and the context
        // budget, and start a fresh turn so the new mode's limits apply from
        // here.
        let requested_mode = handle.mode();
        if requested_mode != config.mode {
            config.mode = requested_mode;
            current = ModeContext::new(requested_mode, &limits, plugins, config.main_worktree);
            if let Some(system) = messages.first_mut()
                && system.role == "system"
            {
                system.content =
                    system_prompt_with_instructions(config, plugins, instructions.as_deref());
            }
            context_budget = coder_prompt_budget(
                provider,
                current.tools.tokens(),
                config.context_budget_percent,
            );
            token_drift = 1.0;
            turn_start_step = step;
            turn_start_llm_ms = llm_ms;
            capped_rounds = 0;
            loop_detector.clear();
            seen_calls.clear();
            empty_searches = 0;
            typo_reads = 0;
            nudges = 0;
            last_round_limit_nudge = false;
            forced_wrapup = false;
            bash_timeouts = 0;
            background_polls = 0;
            verification_runs = 0;
            build_poll_guard = false;
            progress_step = step;
            progress_llm_ms = llm_ms;
            progress_nudged = false;
            forced_mutation = false;
        }

        let prompts = handle.drain_prompts();
        if !prompts.is_empty() {
            strip_stale_turn_guards(&mut messages);
            for prompt in prompts {
                messages
                    .push(ChatMessage::user(&prompt.text).with_images(chat_images(&prompt.images)));
            }
            turn_start_step = step;
            turn_start_llm_ms = llm_ms;
            capped_rounds = 0;
            loop_detector.clear();
            seen_calls.clear();
            empty_searches = 0;
            typo_reads = 0;
            nudges = 0;
            last_round_limit_nudge = false;
            forced_wrapup = false;
            bash_timeouts = 0;
            background_polls = 0;
            verification_runs = 0;
            build_poll_guard = false;
            progress_step = step;
            progress_llm_ms = llm_ms;
            progress_nudged = false;
            forced_mutation = false;
            set_checkpoint(
                handle,
                step,
                turn_start_step,
                &messages,
                llm_ms,
                turn_start_llm_ms,
                questions_asked,
                capped_rounds,
                pending_question.clone(),
                &todos,
                last_commit.clone(),
            );
        }

        let turn_step = step.saturating_sub(turn_start_step) as u32;
        let turn_llm_ms = llm_ms.saturating_sub(turn_start_llm_ms);
        let limit_ask =
            forced_wrapup || turn_step >= current.max_rounds || turn_llm_ms >= current.max_llm_ms;
        if limit_ask && capped_rounds >= limits.max_capped_rounds {
            return paused_state(handle, workspace, &config.base_ref, "round limit reached").await;
        }
        if limit_ask
            && !last_round_limit_nudge
            && messages.last().map(|message| message.content.as_str())
                != Some(current.round_limit_nudge)
        {
            messages.push(ChatMessage::user(current.round_limit_nudge));
            last_round_limit_nudge = true;
        }

        step += 1;
        let budget = ((context_budget as f64) / token_drift.max(1.0))
            .floor()
            .max(1024.0) as usize;
        if !prune_messages(&mut messages, budget, provider.context_window as usize) {
            return paused_state(handle, workspace, &config.base_ref, PROMPT_TOO_LARGE_REASON)
                .await;
        }
        handle.set_checkpoint(Some(make_checkpoint(
            step,
            turn_start_step,
            &messages,
            llm_ms,
            turn_start_llm_ms,
            questions_asked,
            capped_rounds,
            pending_question.clone(),
            &todos,
            last_commit.clone(),
        )));
        handle.persist();

        let mut streaming = true;
        let mut stream_retries = 0u32;
        let (request, result, segments, duration_ms, started_at_ms) = loop {
            // A prompt sent while the session is running pauses the current
            // turn: drop the request in flight and let the top of the loop add
            // the prompt and continue from a clean boundary.
            if handle.has_pending_prompts() {
                step = step.saturating_sub(1);
                continue 'run;
            }
            let request =
                build_request_with_tools(provider, &messages, limit_ask, streaming, &current.tools);
            let started_at_ms = crate::agent::sessions::now_ms();
            let started = Instant::now();
            let response = tokio::select! {
                response = complete_once(provider, api_key, &request, &cancel) => response,
                _ = wait_for_prompt(handle) => {
                    step = step.saturating_sub(1);
                    continue 'run;
                }
            };
            let duration_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
            llm_ms = llm_ms.saturating_add(duration_ms);
            match response {
                Ok(call) => {
                    break (
                        request,
                        call.result,
                        call.segments,
                        duration_ms,
                        started_at_ms,
                    );
                }
                Err(failure) => {
                    if matches!(&failure.error, ChatError::Backend(BackendError::Cancelled)) {
                        return stopped_state(handle, workspace, &config.base_ref).await;
                    }
                    if let Some(details) = failure.error.context_overflow().copied() {
                        if overflow_retries >= MAX_CONTEXT_RETRIES {
                            let error = record_failed_prompt(
                                handle,
                                step as u32,
                                &request,
                                nudges,
                                duration_ms,
                                started_at_ms,
                                failure,
                            );
                            return failed_state(handle, &error);
                        }
                        let estimate = messages_tokens(&messages);
                        let (budget, drift) = adjust_budget_for_overflow(
                            context_budget,
                            token_drift,
                            provider,
                            details,
                            estimate,
                            overflow_retries,
                            current.tools.tokens(),
                            0.7,
                        );
                        context_budget = budget;
                        token_drift = drift;
                        overflow_retries += 1;
                        step = step.saturating_sub(1);
                        continue 'run;
                    }
                    if failure.error.is_transient_transport()
                        && (stream_retries as usize) < MAX_STREAM_RETRIES
                    {
                        streaming = false;
                        if wait_transient_retry(&cancel, stream_retries as usize)
                            .await
                            .is_err()
                        {
                            return stopped_state(handle, workspace, &config.base_ref).await;
                        }
                        stream_retries += 1;
                        continue;
                    }
                    let error = record_failed_prompt(
                        handle,
                        step as u32,
                        &request,
                        nudges,
                        duration_ms,
                        started_at_ms,
                        failure,
                    );
                    return failed_state(handle, &error);
                }
            }
        };
        let mut prompt = prompt_step(0, step as u32, &request, nudges);
        prompt.duration_ms = duration_ms;
        prompt.started_at_ms = started_at_ms;
        prompt.prompt_tokens = result.usage.as_ref().map(|usage| usage.prompt_tokens);
        prompt.completion_tokens = result.usage.as_ref().map(|usage| usage.completion_tokens);
        prompt.segments = segments;
        handle.push_prompt(prompt);
        handle.append_assistant_turn(result.content.clone(), step as u32);

        let mut finish_summary: Option<String> = None;
        let calls = result.tool_calls.clone();
        if result.tool_calls.is_empty() {
            let truncated = result.finish_reason.as_deref() == Some("length");
            messages.push(ChatMessage::assistant(result.content.clone(), Vec::new()));
            set_messages(handle, &messages);
            if workspace.rebase_in_progress().await.unwrap_or(false) {
                messages.push(ChatMessage::user(REBASE_NUDGE));
                set_checkpoint(
                    handle,
                    step,
                    turn_start_step,
                    &messages,
                    llm_ms,
                    turn_start_llm_ms,
                    questions_asked,
                    capped_rounds,
                    pending_question.clone(),
                    &todos,
                    last_commit.clone(),
                );
                continue;
            }
            if workspace
                .operation_in_progress()
                .await
                .unwrap_or(None)
                .is_some()
            {
                messages.push(ChatMessage::user(CONFLICT_NUDGE));
                set_checkpoint(
                    handle,
                    step,
                    turn_start_step,
                    &messages,
                    llm_ms,
                    turn_start_llm_ms,
                    questions_asked,
                    capped_rounds,
                    pending_question.clone(),
                    &todos,
                    last_commit.clone(),
                );
                continue;
            }
            if !limit_ask && !truncated && !result.content.trim().is_empty() {
                // A plain-text reply ends the turn through the same finish path
                // as the `finish` tool, so merge-on-finish applies here too.
                finish_summary = Some(result.content.clone());
            } else {
                if limit_ask {
                    capped_rounds = capped_rounds.saturating_add(1);
                    if capped_rounds >= limits.max_capped_rounds {
                        return paused_state(
                            handle,
                            workspace,
                            &config.base_ref,
                            "round limit reached",
                        )
                        .await;
                    }
                }
                nudges = nudges.saturating_add(1);
                if nudges > 2 {
                    return paused_state(
                        handle,
                        workspace,
                        &config.base_ref,
                        "the model stopped calling tools",
                    )
                    .await;
                }
                messages.push(ChatMessage::user(TEXT_NUDGE));
                set_checkpoint(
                    handle,
                    step,
                    turn_start_step,
                    &messages,
                    llm_ms,
                    turn_start_llm_ms,
                    questions_asked,
                    capped_rounds,
                    pending_question.clone(),
                    &todos,
                    last_commit.clone(),
                );
                continue;
            }
        } else {
            messages.push(ChatMessage::assistant(
                result.content.clone(),
                result.tool_calls.clone(),
            ));

            let mut made_progress = false;
            let parallel_ready = !limit_ask
                && !forced_mutation
                && !calls.is_empty()
                && calls.iter().all(|call| {
                    is_parallel_read_tool(&call.name)
                        && tool_allowed_in_mode(current.mode, &call.name, plugins)
                })
                && empty_searches.saturating_add(
                    calls
                        .iter()
                        .filter(|call| call.name == "search_code")
                        .count(),
                ) <= limits.max_empty_searches as usize
                && typo_reads
                    .saturating_add(calls.iter().filter(|call| call.name == "read_file").count())
                    <= limits.max_typo_reads as usize;
            if parallel_ready {
                let context = AgentToolContext {
                    workspace,
                    sandbox,
                    plugins,
                    exec_timeout_ms: config.exec_timeout_ms,
                    tool_result_chars: config.tool_result_chars,
                    mode: Some(current.mode),
                };
                let duplicates: Vec<bool> = calls
                    .iter()
                    .map(|call| !seen_calls.insert(call_key(call)))
                    .collect();
                let futures = calls.iter().map(|call| async {
                    let started_at_ms = crate::agent::sessions::now_ms();
                    let started = Instant::now();
                    let outcome =
                        crate::agent::coder::tools::execute(&context, call, &cancel).await;
                    (
                        outcome,
                        started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
                        started_at_ms,
                    )
                });
                let outcomes = futures_util::future::join_all(futures).await;
                for (index, (call, (outcome, duration_ms, started_at_ms))) in
                    calls.iter().zip(outcomes).enumerate()
                {
                    let text = match outcome {
                        Ok(AgentToolOutcome::Result(mut text)) => {
                            if call.name == "search_code" && text.starts_with("(no matches for ") {
                                empty_searches = empty_searches.saturating_add(1);
                            }
                            if call.name == "read_file"
                                && (text.starts_with("error") || text.starts_with("fatal"))
                            {
                                typo_reads = typo_reads.saturating_add(1);
                            }
                            text = adjust_bash_result(
                                call,
                                text,
                                current.mode,
                                &mut bash_timeouts,
                                &mut background_polls,
                            );
                            text
                        }
                        Ok(_) => "(unknown tool: expected a read-only result)".to_owned(),
                        Err(BackendError::Cancelled) => {
                            return stopped_state(handle, workspace, &config.base_ref).await;
                        }
                        Err(error) => format!("error: {error}"),
                    };
                    let text = if duplicates[index] {
                        format!(
                            "{text}\n(hint: this exact tool call already ran. Do not repeat it; use the earlier result or call finish.)"
                        )
                    } else {
                        text
                    };
                    handle.push_trace(ReviewTraceStep {
                        batch_index: 0,
                        step: step as u32,
                        tool: call.name.clone(),
                        args: call.args.clone(),
                        result_summary: summarize_result(&text),
                        result: text.clone(),
                        duration_ms,
                        started_at_ms,
                    });
                    messages.push(ChatMessage::tool(call.id.clone(), text));
                }
            } else {
                for (index, call) in calls.iter().enumerate() {
                    let duplicate = !seen_calls.insert(call_key(call));
                    let started_at_ms = crate::agent::sessions::now_ms();
                    let tool_started = Instant::now();
                    // During an automatic merge conflict turn the model may give up
                    // with `finish` instead of resolving the rebase. Do not accept
                    // it as a completed turn: let the merge loop count the attempt,
                    // abort the stale rebase, and retry (or fail after the limit).
                    if call.name == "finish"
                        && handle.merge_in_progress()
                        && workspace.rebase_in_progress().await.unwrap_or(false)
                    {
                        let summary = call
                            .args
                            .get("summary")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .unwrap_or("")
                            .to_owned();
                        finish_summary = Some(summary.clone());
                        let text = format!(
                            "rebase conflicts remain; retrying merge after finish: {summary}"
                        );
                        handle.push_trace(ReviewTraceStep {
                            batch_index: 0,
                            step: step as u32,
                            tool: call.name.clone(),
                            args: call.args.clone(),
                            result_summary: summarize_result(&text),
                            result: text.clone(),
                            duration_ms: tool_started
                                .elapsed()
                                .as_millis()
                                .min(u128::from(u64::MAX))
                                as u64,
                            started_at_ms,
                        });
                        messages.push(ChatMessage::tool(call.id.clone(), text));
                        continue;
                    }
                    let text = if limit_ask && !allowed_at_round_limit(&call.name, plugins) {
                        match current.mode {
                        AgentTaskMode::Plan => {
                            "(round limit: only finish and ask_user are executable — call finish with the implementation plan, or ask_user if a decision blocks it.)"
                        }
                        AgentTaskMode::Ask => {
                            "(round limit: only finish and ask_user are executable — call finish with the answer, or ask_user if a decision blocks it.)"
                        }
                        AgentTaskMode::Build => {
                            "(round limit: only finish and ask_user are executable — call finish with a summary of the work, or ask_user if a decision blocks it.)"
                        }
                    }
                    .to_owned()
                    } else if !tool_allowed_in_mode(current.mode, &call.name, plugins) {
                        match current.mode {
                        AgentTaskMode::Ask => {
                            "(this run does not allow file writes or commits; inspect the repository and call finish with the answer.)"
                        }
                        AgentTaskMode::Plan | AgentTaskMode::Build => {
                            "(this run does not allow file writes or commits; inspect the repository, use bash or the structured tools, and call finish with a plan.)"
                        }
                    }
                    .to_owned()
                    } else if call.name == "search_code"
                        && (empty_searches as u32) >= limits.max_empty_searches
                    {
                        "(search budget: too many searches returned no matches; use what you have or call finish.)"
                    .to_owned()
                    } else if call.name == "read_file"
                        && (typo_reads as u32) >= limits.max_typo_reads
                    {
                        "(read budget: too many failed reads; run list_files to find the exact path or call finish.)"
                    .to_owned()
                    } else if forced_mutation && !is_mutation_phase_tool(&call.name) {
                        "(mutation phase: stop exploring; call edit_file or write_file to make the change, or finish.)"
                    .to_owned()
                    } else if build_poll_guard
                        && call.name == "bash"
                        && is_background_poll_command(bash_command(call))
                    {
                        "(build guard: background commands and log polling are blocked after repeated timeouts; run a bounded foreground command, make the change, or finish.)"
                    .to_owned()
                    } else {
                        let context = AgentToolContext {
                            workspace,
                            sandbox,
                            plugins,
                            exec_timeout_ms: config.exec_timeout_ms,
                            tool_result_chars: config.tool_result_chars,
                            mode: Some(current.mode),
                        };
                        match crate::agent::coder::tools::execute(&context, call, &cancel).await {
                            Ok(AgentToolOutcome::Result(mut text)) => {
                                if call.name == "search_code"
                                    && text.starts_with("(no matches for ")
                                {
                                    empty_searches = empty_searches.saturating_add(1);
                                }
                                if call.name == "read_file"
                                    && (text.starts_with("error") || text.starts_with("fatal"))
                                {
                                    typo_reads = typo_reads.saturating_add(1);
                                }
                                if call.name == "scratch_commit"
                                    && let Some(sha) = text.strip_prefix("committed ")
                                {
                                    last_commit = Some(sha.trim().to_owned());
                                }
                                text = adjust_bash_result(
                                    call,
                                    text,
                                    current.mode,
                                    &mut bash_timeouts,
                                    &mut background_polls,
                                );
                                if is_progress_tool(&call.name)
                                    && !text.starts_with("error")
                                    && !text.starts_with("fatal")
                                {
                                    made_progress = true;
                                }
                                text
                            }
                            Ok(AgentToolOutcome::RebaseFinished {
                                base,
                                commits,
                                diff,
                            }) => {
                                config.base_ref = base.clone();
                                handle.apply_rebased(&base, &commits, &diff);
                                last_commit = commits.last().cloned();
                                made_progress = true;
                                format!(
                                    "rebase completed onto {base}; {} commit(s) on the scratch branch",
                                    commits.len()
                                )
                            }
                            Ok(AgentToolOutcome::OperationFinished {
                                operation,
                                base,
                                commits,
                                diff,
                            }) => {
                                config.base_ref = base.clone();
                                handle.apply_rebased(&base, &commits, &diff);
                                last_commit = commits.last().cloned();
                                made_progress = true;
                                format!(
                                    "{} completed; {} new commit(s) since {base}",
                                    match operation {
                                        git_centola_types::OperationKind::Merge => "merge",
                                        git_centola_types::OperationKind::CherryPick =>
                                            "cherry-pick",
                                        git_centola_types::OperationKind::Revert => "revert",
                                        git_centola_types::OperationKind::Rebase => "rebase",
                                    },
                                    commits.len()
                                )
                            }
                            Ok(AgentToolOutcome::Finish { summary }) => {
                                handle.push_trace(ReviewTraceStep {
                                    batch_index: 0,
                                    step: step as u32,
                                    tool: call.name.clone(),
                                    args: call.args.clone(),
                                    result_summary: summarize_result(&summary),
                                    result: summary.clone(),
                                    duration_ms: tool_started
                                        .elapsed()
                                        .as_millis()
                                        .min(u128::from(u64::MAX))
                                        as u64,
                                    started_at_ms,
                                });
                                handle.append_finish_turn(summary.clone(), step as u32);
                                finish_summary = Some(summary);
                                messages.push(ChatMessage::tool(
                                    call.id.clone(),
                                    "finished".to_owned(),
                                ));
                                for remaining in &calls[index + 1..] {
                                    messages.push(ChatMessage::tool(
                                        remaining.id.clone(),
                                        "(not executed: the run finished.)".to_owned(),
                                    ));
                                }
                                break;
                            }
                            Ok(AgentToolOutcome::UpdateTodos(items)) => {
                                todos = items;
                                handle.set_todos(todos.clone());
                                format!("updated {} items", todos.len())
                            }
                            Ok(AgentToolOutcome::AskUser(request)) => {
                                if questions_asked >= limits.max_questions {
                                    "(question budget exhausted; decide with the information you have and call finish.)"
                                .to_owned()
                                } else {
                                    questions_asked = questions_asked.saturating_add(1);
                                    let question = make_question(call, request, questions_asked);
                                    handle.append_question_turn(&question, step as u32);
                                    // Give every remaining tool call a result so the
                                    // wire history stays valid while parked.
                                    for remaining in &calls[index + 1..] {
                                        messages.push(ChatMessage::tool(
                                        remaining.id.clone(),
                                        "(not executed: the run is waiting for the user's answer.)"
                                            .to_owned(),
                                    ));
                                    }
                                    handle.set_checkpoint(Some(make_checkpoint(
                                        step,
                                        turn_start_step,
                                        &messages,
                                        llm_ms,
                                        turn_start_llm_ms,
                                        questions_asked,
                                        capped_rounds,
                                        Some(question.clone()),
                                        &todos,
                                        last_commit.clone(),
                                    )));
                                    match ask_question(
                                        handle,
                                        &question,
                                        config.question_timeout_ms,
                                    )
                                    .await
                                    {
                                        ParkOutcome::Answered(text) => {
                                            handle.append_answer_turn(text.clone(), step as u32);
                                            handle.push_trace(ReviewTraceStep {
                                                batch_index: 0,
                                                step: step as u32,
                                                tool: call.name.clone(),
                                                args: call.args.clone(),
                                                result_summary: summarize_result(&text),
                                                result: text.clone(),
                                                duration_ms: tool_started
                                                    .elapsed()
                                                    .as_millis()
                                                    .min(u128::from(u64::MAX))
                                                    as u64,
                                                started_at_ms,
                                            });
                                            messages.push(ChatMessage::tool(call.id.clone(), text));
                                            pending_question = None;
                                            handle.set_state(AgentJobState::Running);
                                            break;
                                        }
                                        ParkOutcome::Paused | ParkOutcome::TimedOut => {
                                            return paused_state(
                                                handle,
                                                workspace,
                                                &config.base_ref,
                                                "paused while waiting for an answer",
                                            )
                                            .await;
                                        }
                                        ParkOutcome::Cancelled => {
                                            return stopped_state(
                                                handle,
                                                workspace,
                                                &config.base_ref,
                                            )
                                            .await;
                                        }
                                    }
                                }
                            }
                            Err(BackendError::Cancelled) => {
                                return stopped_state(handle, workspace, &config.base_ref).await;
                            }
                            Err(error) => format!("error: {error}"),
                        }
                    };

                    let mut text = if duplicate {
                        format!(
                            "{text}\n(hint: this exact tool call already ran. Do not repeat it; use the earlier result or call finish.)"
                        )
                    } else {
                        text
                    };
                    let duration_ms =
                        tool_started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
                    note_bash_result(call, &mut text, duration_ms, &mut verification_runs);
                    handle.push_trace(ReviewTraceStep {
                        batch_index: 0,
                        step: step as u32,
                        tool: call.name.clone(),
                        args: call.args.clone(),
                        result_summary: summarize_result(&text),
                        result: text.clone(),
                        duration_ms,
                        started_at_ms,
                    });
                    messages.push(ChatMessage::tool(call.id.clone(), text));
                }
            }

            if made_progress {
                bash_timeouts = 0;
                background_polls = 0;
                build_poll_guard = false;
                progress_nudged = false;
                forced_mutation = false;
            }
            if !forced_wrapup && (bash_timeouts >= 2 || background_polls >= 2) {
                if current.mode.is_read_only() {
                    forced_wrapup = true;
                } else if !build_poll_guard {
                    build_poll_guard = true;
                    messages.push(ChatMessage::user(BUILD_POLL_GUARD_NUDGE));
                }
            }
            if !current.mode.is_read_only()
                && !limit_ask
                && finish_summary.is_none()
                && !build_poll_guard
            {
                if made_progress {
                    progress_step = step;
                    progress_llm_ms = llm_ms;
                } else {
                    let threshold_rounds = if progress_nudged {
                        (progress_rounds / 2).max(1)
                    } else {
                        progress_rounds
                    };
                    let threshold_llm_ms = if progress_nudged {
                        progress_llm_budget / 2
                    } else {
                        progress_llm_budget
                    };
                    if step.saturating_sub(progress_step) >= threshold_rounds
                        || llm_ms.saturating_sub(progress_llm_ms) >= threshold_llm_ms
                    {
                        if progress_nudged {
                            forced_mutation = true;
                            messages.push(ChatMessage::user(BUILD_MUTATION_NUDGE));
                        } else {
                            progress_nudged = true;
                            messages.push(ChatMessage::user(BUILD_PROGRESS_NUDGE));
                        }
                        progress_step = step;
                        progress_llm_ms = llm_ms;
                    }
                }
            }

            set_messages(handle, &messages);
        }

        if let Some(summary) = finish_summary {
            mark_todos_done(&mut todos);
            handle.set_todos(todos.clone());
            set_checkpoint(
                handle,
                step,
                turn_start_step,
                &messages,
                llm_ms,
                turn_start_llm_ms,
                questions_asked,
                capped_rounds,
                pending_question.clone(),
                &todos,
                last_commit.clone(),
            );
            if handle.has_pending_prompts() {
                continue;
            }
            let state = finish_state(handle, workspace, &config.base_ref, &summary).await;
            if handle.has_pending_prompts() {
                handle.set_state(AgentJobState::Running);
                continue;
            }
            let should_merge = !handle.mode().is_read_only()
                && !workspace.is_live()
                && (handle.merge_in_progress()
                    || (handle.merge_on_finish() && !state_commits(&state).is_empty()));
            if !should_merge {
                handle.set_state(state.clone());
                return state;
            }
            let was_in_progress = handle.merge_in_progress();
            if !was_in_progress {
                handle.set_merge_attempts(0);
            }
            handle.set_merge_in_progress(true);
            let mut merged = false;
            while handle.merge_attempts() < MAX_REBASE_MERGE_ATTEMPTS {
                let next = handle.merge_attempts() + 1;
                handle.set_merge_attempts(next);
                match try_rebase_and_merge(handle, &cancel).await {
                    Ok(MergeAttempt::Merged { commits }) => {
                        cleanup_merged(handle).await;
                        handle.mark_merged(commits);
                        merged = true;
                        break;
                    }
                    Ok(MergeAttempt::Conflict { paths }) => {
                        let prompt = if paths.is_empty() {
                            REBASE_CONFLICT_PROMPT.to_owned()
                        } else {
                            format!(
                                "{REBASE_CONFLICT_PROMPT}\n\nConflicted paths: {}",
                                paths.join(", ")
                            )
                        };
                        handle.append_user_turn(prompt.clone(), step as u32 + 1);
                        turn_start_step = step;
                        turn_start_llm_ms = llm_ms;
                        capped_rounds = 0;
                        loop_detector.clear();
                        seen_calls.clear();
                        empty_searches = 0;
                        typo_reads = 0;
                        nudges = 0;
                        last_round_limit_nudge = false;
                        forced_wrapup = false;
                        bash_timeouts = 0;
                        background_polls = 0;
                        build_poll_guard = false;
                        progress_step = step;
                        progress_llm_ms = llm_ms;
                        progress_nudged = false;
                        forced_mutation = false;
                        messages.push(ChatMessage::user(&prompt));
                        set_checkpoint(
                            handle,
                            step,
                            turn_start_step,
                            &messages,
                            llm_ms,
                            turn_start_llm_ms,
                            questions_asked,
                            capped_rounds,
                            pending_question.clone(),
                            &todos,
                            last_commit.clone(),
                        );
                        handle.set_state(AgentJobState::Running);
                        continue 'run;
                    }
                    Ok(MergeAttempt::Retry { detail, .. }) => {
                        if let Some(detail) = detail {
                            handle.push_trace(ReviewTraceStep {
                                batch_index: 0,
                                step: step as u32,
                                tool: "rebase_and_merge".to_owned(),
                                args: Value::Null,
                                result_summary: detail.clone(),
                                result: detail,
                                duration_ms: 0,
                                started_at_ms: crate::agent::sessions::now_ms(),
                            });
                        }
                        continue;
                    }
                    Err(error) => {
                        let _ = handle.workspace().abort_rebase().await;
                        handle.set_merge_in_progress(false);
                        let message =
                            format!("could not rebase and merge the agent result: {error}");
                        handle.set_merge_error(&message);
                        return failed_state(handle, &message);
                    }
                }
            }
            if merged {
                return handle.status().state;
            }
            let _ = handle.workspace().abort_rebase().await;
            handle.set_merge_in_progress(false);
            let message = format!(
                "could not rebase and merge the agent result after {} attempt(s); the rebase was aborted and the worktree kept",
                MAX_REBASE_MERGE_ATTEMPTS
            );
            handle.set_merge_error(&message);
            return failed_state(handle, &message);
        }
        if limit_ask {
            capped_rounds = capped_rounds.saturating_add(1);
            if capped_rounds >= limits.max_capped_rounds {
                return paused_state(handle, workspace, &config.base_ref, "round limit reached")
                    .await;
            }
        }

        set_checkpoint(
            handle,
            step,
            turn_start_step,
            &messages,
            llm_ms,
            turn_start_llm_ms,
            questions_asked,
            capped_rounds,
            pending_question.clone(),
            &todos,
            last_commit.clone(),
        );

        if loop_detector.record(&calls) {
            return paused_state(
                handle,
                workspace,
                &config.base_ref,
                "loop detected: repeated tool calls",
            )
            .await;
        }
    }
}

fn state_commits(state: &AgentJobState) -> Vec<String> {
    match state {
        AgentJobState::Done { commits }
        | AgentJobState::Paused { commits, .. }
        | AgentJobState::Cancelled { commits } => commits.clone(),
        AgentJobState::Failed { .. }
        | AgentJobState::Running
        | AgentJobState::AwaitingInput { .. } => Vec::new(),
    }
}

pub(super) fn adjust_bash_result(
    call: &crate::agent::tools::ToolCall,
    mut text: String,
    mode: AgentTaskMode,
    bash_timeouts: &mut usize,
    background_polls: &mut usize,
) -> String {
    if call.name != "bash" {
        return text;
    }
    let command = bash_command(call);
    if text.contains("command timed out after") {
        *bash_timeouts = bash_timeouts.saturating_add(1);
        if mode.is_read_only() {
            text.push_str(match mode {
                AgentTaskMode::Ask => {
                    "\n(do not background commands or poll logs after a timeout; answer from what you have or call finish with the answer.)"
                }
                AgentTaskMode::Plan | AgentTaskMode::Build => {
                    "\n(do not background commands or poll logs after a timeout; use what you have or call finish with the plan.)"
                }
            });
        } else {
            text.push_str(
                "\n(hint: do not background commands or poll logs after a timeout; run a bounded foreground command or proceed with what you have.)",
            );
        }
    }
    if is_background_poll_command(command) {
        *background_polls = background_polls.saturating_add(1);
        if mode.is_read_only() {
            text.push_str(match mode {
                AgentTaskMode::Ask => {
                    "\n(Ask mode: do not background commands or poll logs; answer from what you have or call finish with the answer instead.)"
                }
                AgentTaskMode::Plan | AgentTaskMode::Build => {
                    "\n(Plan mode: do not background commands or poll logs; call finish with the plan instead.)"
                }
            });
        } else {
            text.push_str(
                "\n(Build mode: do not background commands or poll logs; run a bounded foreground command, make the change, or finish.)",
            );
        }
    } else if is_file_read_command(command) {
        text.push_str(
            "\n(hint: use read_file/search_code for repository files; reserve bash for builds, tests, and git.)",
        );
    }
    text
}

pub(super) fn note_bash_result(
    call: &crate::agent::tools::ToolCall,
    text: &mut String,
    duration_ms: u64,
    verification_runs: &mut usize,
) {
    if call.name != "bash" {
        return;
    }
    let command = bash_command(call);
    if is_verification_command(command) {
        *verification_runs = verification_runs.saturating_add(1);
        if *verification_runs >= VERIFICATION_GUARD_INTERVAL
            && (*verification_runs).is_multiple_of(VERIFICATION_GUARD_INTERVAL)
        {
            text.push_str(&format!(
                "\n(build guard: you have run {} build/test commands this turn. Stop ad-hoc probing: batch edits, make a substantive fix, run only the narrowest verification, or finish.)",
                *verification_runs
            ));
        }
    }
    if duration_ms >= SLOW_BASH_NOTE_MS {
        text.push_str(&format!(
            "\n(took {}; avoid rerunning this command unless repository files changed.)",
            format_elapsed_ms(duration_ms)
        ));
    }
}

fn format_elapsed_ms(duration_ms: u64) -> String {
    if duration_ms < 60_000 {
        format!("{:.1}s", duration_ms as f64 / 1000.0)
    } else {
        let seconds = duration_ms / 1000;
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    }
}

fn bash_command(call: &crate::agent::tools::ToolCall) -> &str {
    call.args
        .get("command")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
}

fn is_progress_tool(name: &str) -> bool {
    matches!(
        name,
        "write_file" | "edit_file" | "scratch_commit" | "rebase_continue" | "continue_operation"
    )
}

fn is_mutation_phase_tool(name: &str) -> bool {
    is_progress_tool(name) || matches!(name, "ask_user" | "finish")
}

fn is_parallel_read_tool(name: &str) -> bool {
    matches!(
        name,
        "list_files" | "read_file" | "search_code" | "git_log" | "show_commit"
    )
}

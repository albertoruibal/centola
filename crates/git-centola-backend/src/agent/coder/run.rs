use super::*;
use crate::LockExt;
use crate::agent::engine::budget::{
    MAX_CONTEXT_RETRIES, MAX_STREAM_RETRIES, STREAM_RETRY_BASE_DELAY,
};
use crate::agent::engine::run::{prompt_step, push_segment};
use crate::agent::plugins::FunctionPlugins;

pub(super) fn job_repo(config: &AgentRunConfig) -> PathBuf {
    config.repo.clone()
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
        sandbox.stop();
    }
    state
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
    let limits = &config.limits;
    let mut messages = checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.messages.clone())
        .unwrap_or_else(|| fresh_messages(config));
    if let Some(system) = messages.first_mut()
        && system.role == "system"
    {
        system.content = system_prompt(config);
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

    handle.set_state(AgentJobState::Running);
    handle.set_todos(todos.clone());
    if checkpoint.is_none() && handle.history().is_empty() {
        handle.append_user_turn(config.task.clone(), step as u32);
        handle.persist();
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
                messages.push(tool_message(question.tool_call_id.clone(), text));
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
                return cancelled_state(handle, workspace, &config.base_ref).await;
            }
        }
    }

    let mut recent_signatures: VecDeque<String> = VecDeque::new();
    let mut seen_calls: HashSet<String> = HashSet::new();
    let mut empty_searches = 0usize;
    let mut typo_reads = 0usize;
    let mut nudges = 0u32;
    let mut last_round_limit_nudge = false;
    let mut context_budget_scale = 1.0f64;
    let mut overflow_retries = 0usize;
    let cancel = handle.cancel_token();

    'run: loop {
        if handle.is_cancelled() {
            return cancelled_state(handle, workspace, &config.base_ref).await;
        }
        if handle.is_paused() {
            return paused_state(handle, workspace, &config.base_ref, "paused by user").await;
        }

        let prompts = handle.drain_prompts();
        if !prompts.is_empty() {
            for prompt in prompts {
                messages.push(user_message(&prompt));
            }
            turn_start_step = step;
            turn_start_llm_ms = llm_ms;
            capped_rounds = 0;
            recent_signatures.clear();
            seen_calls.clear();
            empty_searches = 0;
            typo_reads = 0;
            nudges = 0;
            last_round_limit_nudge = false;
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
        let limit_ask = turn_step >= limits.max_rounds || turn_llm_ms >= limits.max_llm_ms;
        if limit_ask && capped_rounds >= limits.max_capped_rounds {
            return paused_state(handle, workspace, &config.base_ref, "round limit reached").await;
        }
        if limit_ask
            && !last_round_limit_nudge
            && messages.last().map(|message| message.content.as_str()) != Some(ROUND_LIMIT_NUDGE)
        {
            messages.push(user_message(ROUND_LIMIT_NUDGE));
            last_round_limit_nudge = true;
        }

        step += 1;
        let budget = ((message_budget(provider, config.mode, plugins) as f64)
            * context_budget_scale)
            .floor()
            .max(1024.0) as usize;
        if !prune_messages(&mut messages, budget) {
            return failed_state(
                handle,
                "agent prompt is too large for the model context; raise Context or use a smaller task",
            );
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
        let (request, result, segments, duration_ms) = loop {
            let request = build_request(
                provider,
                &messages,
                limit_ask,
                config.mode,
                streaming,
                plugins,
            );
            let segments = Mutex::new(Vec::new());
            let started = Instant::now();
            let response = {
                let mut content = |chunk: &str| {
                    push_segment(
                        &mut segments.lock_or_recover(),
                        ReviewOutputKind::Content,
                        chunk,
                    );
                };
                let mut reasoning = |chunk: &str| {
                    push_segment(
                        &mut segments.lock_or_recover(),
                        ReviewOutputKind::Reasoning,
                        chunk,
                    );
                };
                chat_completion(
                    provider,
                    api_key,
                    &request,
                    &cancel,
                    &mut content,
                    &mut reasoning,
                )
                .await
            };
            let duration_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
            llm_ms = llm_ms.saturating_add(duration_ms);
            match response {
                Ok(result) => {
                    let segments = std::mem::take(&mut *segments.lock_or_recover());
                    break (request, result, segments, duration_ms);
                }
                Err(ChatError::Backend(BackendError::Cancelled)) => {
                    return cancelled_state(handle, workspace, &config.base_ref).await;
                }
                Err(error) if error.context_overflow().is_some() => {
                    if overflow_retries >= MAX_CONTEXT_RETRIES {
                        return failed_state(handle, &chat_error(error));
                    }
                    overflow_retries += 1;
                    context_budget_scale *= 0.7;
                    step = step.saturating_sub(1);
                    continue 'run;
                }
                Err(error)
                    if error.is_transient_transport()
                        && (stream_retries as usize) < MAX_STREAM_RETRIES =>
                {
                    streaming = false;
                    let delay = STREAM_RETRY_BASE_DELAY * (1u32 << stream_retries.min(4));
                    stream_retries += 1;
                    let interrupted = tokio::select! {
                        () = cancel.cancelled() => true,
                        () = tokio::time::sleep(delay) => false,
                    };
                    if interrupted {
                        return cancelled_state(handle, workspace, &config.base_ref).await;
                    }
                }
                Err(error) => return failed_state(handle, &chat_error(error)),
            }
        };
        let segments = if segments.is_empty() {
            let mut fallback = Vec::new();
            push_segment(
                &mut fallback,
                ReviewOutputKind::Reasoning,
                &result.reasoning,
            );
            push_segment(&mut fallback, ReviewOutputKind::Content, &result.content);
            fallback
        } else {
            segments
        };
        let mut prompt = prompt_step(0, step as u32, &request, nudges);
        prompt.duration_ms = duration_ms;
        prompt.prompt_tokens = result.usage.as_ref().map(|usage| usage.prompt_tokens);
        prompt.completion_tokens = result.usage.as_ref().map(|usage| usage.completion_tokens);
        prompt.segments = segments;
        handle.push_prompt(prompt);
        handle.append_assistant_turn(result.content.clone(), step as u32);

        if result.tool_calls.is_empty() {
            let truncated = result.finish_reason.as_deref() == Some("length");
            messages.push(assistant_message(result.content.clone(), Vec::new()));
            set_messages(handle, &messages);
            if workspace.rebase_in_progress().await.unwrap_or(false) {
                messages.push(user_message(REBASE_NUDGE));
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
                let summary = result.content.clone();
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
                return state;
            }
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
            messages.push(user_message(TEXT_NUDGE));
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

        messages.push(assistant_message(
            result.content.clone(),
            result.tool_calls.clone(),
        ));

        let mut finish_summary: Option<String> = None;
        let calls = result.tool_calls.clone();
        let parallel_ready = !limit_ask
            && !calls.is_empty()
            && calls.iter().all(|call| {
                is_parallel_read_tool(&call.name)
                    && tool_allowed_in_mode(config.mode, &call.name, plugins)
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
            };
            let duplicates: Vec<bool> = calls
                .iter()
                .map(|call| !seen_calls.insert(call_key(call)))
                .collect();
            let futures = calls.iter().map(|call| async {
                let started = Instant::now();
                let outcome = crate::agent::coder::tools::execute(&context, call, &cancel).await;
                (
                    outcome,
                    started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
                )
            });
            let outcomes = futures_util::future::join_all(futures).await;
            for (index, (call, (outcome, duration_ms))) in calls.iter().zip(outcomes).enumerate() {
                let text = match outcome {
                    Ok(AgentToolOutcome::Result(text)) => {
                        if call.name == "search_code" && text.starts_with("(no matches for ") {
                            empty_searches = empty_searches.saturating_add(1);
                        }
                        if call.name == "read_file"
                            && (text.starts_with("error") || text.starts_with("fatal"))
                        {
                            typo_reads = typo_reads.saturating_add(1);
                        }
                        text
                    }
                    Ok(_) => "(unknown tool: expected a read-only result)".to_owned(),
                    Err(BackendError::Cancelled) => {
                        return cancelled_state(handle, workspace, &config.base_ref).await;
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
                });
                messages.push(tool_message(call.id.clone(), text));
            }
        } else {
            for (index, call) in calls.iter().enumerate() {
                let duplicate = !seen_calls.insert(call_key(call));
                let tool_started = Instant::now();
                let text = if limit_ask && call.name != "finish" {
                    "(round limit: only finish is executable — call finish with a summary of the work.)"
                    .to_owned()
                } else if !tool_allowed_in_mode(config.mode, &call.name, plugins) {
                    "(this run does not allow file writes or commits; inspect the repository, use bash or the structured tools, and call finish with a plan.)"
                    .to_owned()
                } else if call.name == "search_code"
                    && (empty_searches as u32) >= limits.max_empty_searches
                {
                    "(search budget: too many searches returned no matches; use what you have or call finish.)"
                    .to_owned()
                } else if call.name == "read_file" && (typo_reads as u32) >= limits.max_typo_reads {
                    "(read budget: too many failed reads; run list_files to find the exact path or call finish.)"
                    .to_owned()
                } else {
                    let context = AgentToolContext {
                        workspace,
                        sandbox,
                        plugins,
                        exec_timeout_ms: config.exec_timeout_ms,
                        tool_result_chars: config.tool_result_chars,
                    };
                    match crate::agent::coder::tools::execute(&context, call, &cancel).await {
                        Ok(AgentToolOutcome::Result(text)) => {
                            if call.name == "search_code" && text.starts_with("(no matches for ") {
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
                            format!(
                                "rebase completed onto {base}; {} commit(s) on the scratch branch",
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
                            });
                            handle.append_finish_turn(summary.clone(), step as u32);
                            finish_summary = Some(summary);
                            messages.push(tool_message(call.id.clone(), "finished".to_owned()));
                            for remaining in &calls[index + 1..] {
                                messages.push(tool_message(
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
                                // Give every remaining tool call a result so the
                                // wire history stays valid while parked.
                                for remaining in &calls[index + 1..] {
                                    messages.push(tool_message(
                                        remaining.id.clone(),
                                        "(not executed: the run is waiting for the user's answer.)"
                                            .to_owned(),
                                    ));
                                }
                                match ask_question(handle, &question, config.question_timeout_ms)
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
                                        });
                                        messages.push(tool_message(call.id.clone(), text));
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
                                        return cancelled_state(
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
                            return cancelled_state(handle, workspace, &config.base_ref).await;
                        }
                        Err(error) => format!("error: {error}"),
                    }
                };

                let text = if duplicate {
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
                    duration_ms: tool_started.elapsed().as_millis().min(u128::from(u64::MAX))
                        as u64,
                });
                messages.push(tool_message(call.id.clone(), text));
            }
        }

        set_messages(handle, &messages);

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
            return state;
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

        recent_signatures.push_back(round_signature(&calls));
        while recent_signatures.len() > MAX_REPEAT_PERIOD * (MAX_REPEAT_ROUNDS + 1) {
            recent_signatures.pop_front();
        }
        if repeats_cycle(&recent_signatures)
            || signature_occurrences(&recent_signatures) > MAX_SIGNATURE_OCCURRENCES
        {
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

fn is_parallel_read_tool(name: &str) -> bool {
    matches!(
        name,
        "list_files" | "read_file" | "search_code" | "git_log" | "show_commit"
    )
}

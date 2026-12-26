use std::collections::HashSet;

use git_centola_types::{
    DEFAULT_EXEC_TIMEOUT_MS, ReviewOutputKind, ReviewOutputSegment, ReviewTraceStep,
};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::LockExt;
use crate::agent::engine::budget::{
    MAX_CONTEXT_RETRIES, MAX_NUDGES, MAX_STREAM_RETRIES, REQUEST_OVERHEAD_TOKENS,
    effective_context_window,
};
use crate::agent::engine::completion::{chat_request, complete_once, wait_transient_retry};
use crate::agent::engine::guards::{
    MAX_CAPPED_ROUNDS, MAX_EMPTY_SEARCHES, MAX_WRAPUP_NUDGES, batch_limits_hit,
    capped_round_refusal, empty_search_budget_output, is_close_path_typos, typo_read_blocked,
    typo_read_budget_output, was_suggested,
};
use crate::agent::engine::run::{
    BatchCheckpoint, RunHandle, RunSession, chat_error, now_duration_ms, prompt_step,
};
use crate::agent::harness::{self, HarnessToolContext};
use crate::agent::plugins::FunctionPlugins;
use crate::agent::sandbox::Sandbox;
use crate::agent::tools::{ChatMessage, estimate_tokens, messages_tokens, summarize_result};
use crate::ai::{CompletionResult, CompletionUsage, ContextOverflowDetails};
use crate::config::StoredProvider;
use crate::engine::loop_utils::{LoopDetector, call_key, looks_repeated, prune_messages};
use crate::error::BackendError;

/// Harness-specific pieces of one batch loop. Prompts, tools, reporting and
/// wording differ; budgets, retries, guards, checkpoints and tracing do not.
pub(crate) trait BatchHarness<S: RunSession> {
    type State: Default + Send;

    fn worktree(&self) -> &crate::agent::workspace::AgentWorkspace;
    fn tool_result_chars(&self, provider: &StoredProvider) -> usize;
    fn initial_messages(
        &self,
        handle: &RunHandle<S>,
        provider: &StoredProvider,
    ) -> Vec<ChatMessage>;
    fn refresh_system_prompt(
        &self,
        _handle: &RunHandle<S>,
        _messages: &mut [ChatMessage],
        _budget: usize,
    ) {
    }
    fn tools(&self) -> Vec<Value>;
    fn report_tool(&self) -> &'static str;
    fn report(&self, handle: &RunHandle<S>, args: &Value, state: &mut Self::State) -> String;
    fn allow_tool(&self, _name: &str) -> bool {
        true
    }
    fn tool_refusal(&self, _name: &str) -> String {
        String::new()
    }
    fn duplicate_hint(&self) -> &'static str;
    fn nudge_message(
        &self,
        repeated: bool,
        truncated: bool,
        state: &Self::State,
        handle: &RunHandle<S>,
        max_tokens: Option<u32>,
    ) -> String;
    fn round_limit_nudge(&self) -> &'static str;
    fn wrapup_nudge(&self) -> &'static str;
    fn prompt_budget(
        &self,
        handle: &RunHandle<S>,
        provider: &StoredProvider,
        plugins: &FunctionPlugins,
    ) -> usize;
    fn context_limit_error(
        &self,
        messages: &[ChatMessage],
        budget: usize,
        tools_tokens: usize,
        plugins: &FunctionPlugins,
    ) -> BackendError;
    #[allow(clippy::too_many_arguments)]
    fn adapt_context_budget(
        &self,
        _handle: &RunHandle<S>,
        _provider: &StoredProvider,
        _details: ContextOverflowDetails,
        _messages: &[ChatMessage],
        _attempt: usize,
        _tools_tokens: usize,
        _plugins: &FunctionPlugins,
    ) -> bool {
        false
    }
    fn resume_step(&self, step: usize) -> usize {
        step
    }
    fn has_output(&self, state: &Self::State, handle: &RunHandle<S>) -> bool;
}

pub(crate) async fn run_batch<S, H>(
    harness: &H,
    handle: &RunHandle<S>,
    provider: &StoredProvider,
    api_key: &str,
    cancel: &CancellationToken,
    sandbox: Option<&Sandbox>,
    plugins: &FunctionPlugins,
) -> Result<(H::State, bool), BackendError>
where
    S: RunSession,
    H: BatchHarness<S>,
{
    let session = handle.snapshot();
    let batch_index = handle.batch_index().saturating_sub(1) as usize;
    let resume = handle.with_record(|record| {
        record
            .checkpoint()
            .filter(|checkpoint| checkpoint.batch_index == batch_index)
            .cloned()
    });
    let exec_timeout_ms = session
        .sandbox_config()
        .map_or(DEFAULT_EXEC_TIMEOUT_MS, |config| config.exec_timeout_ms);
    let context = HarnessToolContext {
        workspace: harness.worktree(),
        sandbox,
        plugins,
        exec_timeout_ms,
        tool_result_chars: harness.tool_result_chars(provider),
        mode: None,
    };

    let mut messages = resume
        .as_ref()
        .map(|checkpoint| checkpoint.messages.clone())
        .unwrap_or_else(|| harness.initial_messages(handle, provider));
    let mut step = resume
        .as_ref()
        .map(|checkpoint| harness.resume_step(checkpoint.step))
        .unwrap_or(0);
    let mut state = H::State::default();
    let mut last_assistant_text = String::new();
    let mut seen_calls: HashSet<String> = HashSet::new();
    let mut loop_detector = LoopDetector::default();
    let mut nudges = 0u32;
    let mut wrapup_nudges = 0u32;
    let mut limit_ask = false;
    let mut capped_rounds = 0u32;
    let mut empty_searches = 0usize;
    let mut failed_reads: Vec<(String, String)> = Vec::new();
    let mut typo_read_failures = 0usize;
    let tools = {
        let mut tools = harness.tools();
        tools.extend(plugins.native_tools());
        tools
    };
    let tools_tokens = estimate_tokens(&serde_json::to_string(&tools).unwrap_or_default());

    loop {
        if handle.control.is_cancelled() || handle.control.is_paused() {
            return Ok((state, false));
        }
        if batch_limits_hit(step, record_llm_ms(handle)) {
            if matches!(
                messages.last(),
                Some(message) if message.role == "user" && message.content == harness.round_limit_nudge()
            ) {
                messages.pop();
            }
            messages.push(ChatMessage::user(harness.round_limit_nudge()));
            limit_ask = true;
        }
        step += 1;
        {
            let mut record = handle.record.lock_or_recover();
            record.set_batch_step(step as u32);
        }

        let result: CompletionResult;
        let mut context_attempts = 0usize;
        let mut stream_retries = 0usize;
        let mut streaming = true;
        loop {
            if handle.control.is_cancelled() || handle.control.is_paused() {
                return Ok((state, false));
            }
            let budget = harness.prompt_budget(handle, provider, plugins);
            harness.refresh_system_prompt(handle, &mut messages, budget);
            if !prune_messages(&mut messages, budget, effective_context_window(provider)) {
                return Err(harness.context_limit_error(&messages, budget, tools_tokens, plugins));
            }
            {
                let mut record = handle.record.lock_or_recover();
                record.set_checkpoint(Some(BatchCheckpoint::new(
                    batch_index,
                    messages.clone(),
                    step,
                )));
            }
            handle.persist();

            let request = chat_request(provider, &messages, &tools, limit_ask, streaming);
            let started = crate::agent::sessions::now_ms();
            let prompt_index = record_prompt(handle, step, &request, nudges, started);

            let response = complete_once(provider, api_key, &request, cancel).await;
            match response {
                Ok(call) => {
                    record_usage(
                        handle,
                        prompt_index,
                        started,
                        &call.result,
                        &messages,
                        tools_tokens,
                        call.segments,
                    );
                    handle.persist();
                    result = call.result;
                    break;
                }
                Err(failure) => {
                    let error = failure.error;
                    if let Some(details) = error.context_overflow().copied() {
                        if context_attempts >= MAX_CONTEXT_RETRIES
                            || !harness.adapt_context_budget(
                                handle,
                                provider,
                                details,
                                &messages,
                                context_attempts,
                                tools_tokens,
                                plugins,
                            )
                        {
                            let backend = chat_error(error);
                            record_failure(
                                handle,
                                prompt_index,
                                started,
                                &backend.to_string(),
                                failure.segments,
                            );
                            handle.persist();
                            return Err(backend);
                        }
                        remove_prompt(handle, prompt_index);
                        context_attempts += 1;
                        handle.persist();
                        continue;
                    }
                    if error.is_transient_transport() && stream_retries < MAX_STREAM_RETRIES {
                        remove_prompt(handle, prompt_index);
                        streaming = false;
                        wait_transient_retry(cancel, stream_retries).await?;
                        stream_retries += 1;
                        continue;
                    }
                    let backend = chat_error(error);
                    record_failure(
                        handle,
                        prompt_index,
                        started,
                        &backend.to_string(),
                        failure.segments,
                    );
                    handle.persist();
                    return Err(backend);
                }
            }
        }
        if limit_ask {
            capped_rounds += 1;
            if result.tool_calls.is_empty() {
                if capped_rounds >= MAX_CAPPED_ROUNDS {
                    let finished = harness.has_output(&state, handle);
                    return Ok((state, finished));
                }
                messages.push(ChatMessage::assistant(result.content, Vec::new()));
                continue;
            }
        }
        if result.tool_calls.is_empty() {
            if nudges >= MAX_NUDGES {
                return Ok((state, false));
            }
            nudges += 1;
            let truncated = result.finish_reason.as_deref() == Some("length");
            let repeated = !truncated && looks_repeated(&result.content, &last_assistant_text);
            let content = result.content;
            messages.push(ChatMessage::assistant(content.clone(), Vec::new()));
            let nudge = harness.nudge_message(
                repeated,
                truncated,
                &state,
                handle,
                (provider.max_tokens > 0).then_some(provider.max_tokens),
            );
            messages.push(ChatMessage::user(&nudge));
            last_assistant_text = content;
            continue;
        }

        messages.push(ChatMessage::assistant(
            result.content.clone(),
            result.tool_calls.clone(),
        ));
        if !result.content.is_empty() {
            last_assistant_text = result.content;
        }
        let mut finished = false;
        for call in &result.tool_calls {
            if handle.control.is_cancelled() || handle.control.is_paused() {
                return Ok((state, false));
            }
            let started = crate::agent::sessions::now_ms();
            let mut output = if call.name == "finish_batch" {
                finished = true;
                "batch finished".to_owned()
            } else if call.name == harness.report_tool() {
                harness.report(handle, &call.args, &mut state)
            } else if limit_ask {
                capped_round_refusal()
            } else if call.name == "search_code" && empty_searches >= MAX_EMPTY_SEARCHES {
                empty_search_budget_output()
            } else if call.name == "read_file"
                && call
                    .args
                    .get("path")
                    .and_then(Value::as_str)
                    .is_some_and(|path| typo_read_blocked(path, &failed_reads, typo_read_failures))
            {
                typo_read_budget_output(&failed_reads)
            } else if !harness.allow_tool(&call.name) {
                harness.tool_refusal(&call.name)
            } else {
                match harness::execute_common(&context, &call.name, &call.args, cancel).await {
                    Ok(Some(output)) => output,
                    Ok(None) => format!("(unknown tool: {})", call.name),
                    Err(BackendError::Cancelled) => return Err(BackendError::Cancelled),
                    Err(error) => format!("error: {error}"),
                }
            };
            if call.name == "search_code" && output.starts_with("(no matches for ") {
                empty_searches += 1;
            }
            if call.name == "read_file"
                && (output.starts_with("error") || output.starts_with("fatal"))
                && let Some(path) = call.args.get("path").and_then(Value::as_str)
            {
                if was_suggested(path, &failed_reads) {
                } else if failed_reads
                    .iter()
                    .any(|(failed, _)| is_close_path_typos(failed, path))
                {
                    typo_read_failures += 1;
                } else if !failed_reads.iter().any(|(failed, _)| failed == path) {
                    failed_reads.push((path.to_owned(), output.clone()));
                }
            }
            let key = call_key(call);
            if !seen_calls.insert(key) {
                output.push_str(harness.duplicate_hint());
            }
            let trace = ReviewTraceStep {
                batch_index: handle.batch_index(),
                step: step as u32,
                tool: call.name.clone(),
                args: call.args.clone(),
                result_summary: summarize_result(&output),
                result: output.clone(),
                duration_ms: now_duration_ms(started),
                started_at_ms: started,
            };
            {
                let mut record = handle.record.lock_or_recover();
                record.trace_mut().push(trace);
            }
            messages.push(ChatMessage::tool(call.id.clone(), output));
        }
        if finished {
            return Ok((state, true));
        }
        if limit_ask && capped_rounds >= MAX_CAPPED_ROUNDS {
            let finished = harness.has_output(&state, handle);
            return Ok((state, finished));
        }
        if loop_detector.record(&result.tool_calls) {
            if !harness.has_output(&state, handle) || wrapup_nudges >= MAX_WRAPUP_NUDGES {
                let finished = harness.has_output(&state, handle);
                return Ok((state, finished));
            }
            wrapup_nudges += 1;
            messages.push(ChatMessage::user(harness.wrapup_nudge()));
            continue;
        }
    }
}

pub(crate) trait BatchLoopSpec<S: RunSession> {
    type Harness: BatchHarness<S>;

    fn plan(
        &self,
        handle: &RunHandle<S>,
        provider: &StoredProvider,
        plugins: &FunctionPlugins,
    ) -> (usize, usize);
    fn prepare(&self, _handle: &RunHandle<S>, _index: usize) -> bool {
        false
    }
    fn harness(
        &self,
        handle: &RunHandle<S>,
        index: usize,
        total: usize,
    ) -> Result<Self::Harness, BackendError>;
    fn after_batch(
        &self,
        handle: &RunHandle<S>,
        state: <Self::Harness as BatchHarness<S>>::State,
    ) -> bool;
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_batches<S, L>(
    spec: &L,
    handle: &RunHandle<S>,
    provider: &StoredProvider,
    api_key: &str,
    cancel: &CancellationToken,
    sandbox: Option<&Sandbox>,
    plugins: &FunctionPlugins,
    generation: u64,
) -> Result<(), BackendError>
where
    S: RunSession,
    L: BatchLoopSpec<S>,
{
    let (start, total) = spec.plan(handle, provider, plugins);
    for index in start..total {
        if handle.generation() != generation
            || handle.control.is_cancelled()
            || handle.control.is_paused()
        {
            return Ok(());
        }
        {
            let mut record = handle.record.lock_or_recover();
            record.set_batch_index((index + 1) as u32);
            record.set_batch_step(0);
            record.set_batch_total(total as u32);
        }
        if spec.prepare(handle, index) {
            continue;
        }
        let harness = spec.harness(handle, index, total)?;
        let (state, finished) = run_batch(
            &harness, handle, provider, api_key, cancel, sandbox, plugins,
        )
        .await?;
        if handle.generation() != generation
            || handle.control.is_cancelled()
            || handle.control.is_paused()
        {
            return Ok(());
        }
        if !finished {
            let mut record = handle.record.lock_or_recover();
            record.set_job_state(git_centola_types::RunJobState::Paused);
            let index = record.batch_index();
            record.set_stalled_batch(Some(index));
            record.set_job_error(None);
            drop(record);
            handle.persist();
            return Ok(());
        }
        {
            let mut record = handle.record.lock_or_recover();
            record.set_checkpoint(None);
        }
        if spec.after_batch(handle, state) {
            break;
        }
    }
    if handle.generation() != generation
        || handle.control.is_cancelled()
        || handle.control.is_paused()
    {
        return Ok(());
    }
    {
        let mut record = handle.record.lock_or_recover();
        record.set_job_state(git_centola_types::RunJobState::Done);
        record.set_checkpoint(None);
    }
    handle.persist();
    Ok(())
}

pub(crate) fn record_prompt(
    handle: &RunHandle<impl RunSession>,
    step: usize,
    request: &Value,
    nudges: u32,
    started_at_ms: u64,
) -> usize {
    let mut record = handle.record.lock_or_recover();
    let batch_index = record.batch_index();
    let mut prompt = prompt_step(batch_index, step as u32, request, nudges);
    prompt.started_at_ms = started_at_ms;
    if let Some(index) = record
        .prompts()
        .iter()
        .rposition(|entry| entry.batch_index == batch_index && entry.step == step as u32)
    {
        record.prompts_mut()[index] = prompt;
        index
    } else {
        record.prompts_mut().push(prompt);
        record.prompts().len() - 1
    }
}

pub(crate) fn record_failure(
    handle: &RunHandle<impl RunSession>,
    index: usize,
    started: u64,
    error: &str,
    segments: Vec<ReviewOutputSegment>,
) {
    let duration = now_duration_ms(started);
    let mut record = handle.record.lock_or_recover();
    if let Some(entry) = record.prompts_mut().get_mut(index) {
        entry.duration_ms = duration;
        entry.error = Some(error.to_owned());
        entry.segments = segments;
    }
    let total = record.llm_duration_ms().saturating_add(duration);
    record.set_llm_duration_ms(total);
}

pub(crate) fn remove_prompt(handle: &RunHandle<impl RunSession>, index: usize) {
    let mut record = handle.record.lock_or_recover();
    if index < record.prompts().len() {
        record.prompts_mut().remove(index);
    }
}

pub(crate) fn record_llm_ms(handle: &RunHandle<impl RunSession>) -> u64 {
    let batch_index = handle.batch_index();
    handle.with_record(|record| {
        record
            .prompts()
            .iter()
            .filter(|prompt| prompt.batch_index == batch_index)
            .map(|prompt| prompt.duration_ms)
            .sum()
    })
}

pub(crate) fn record_usage(
    handle: &RunHandle<impl RunSession>,
    index: usize,
    started: u64,
    result: &CompletionResult,
    messages: &[ChatMessage],
    tools_tokens: usize,
    segments: Vec<ReviewOutputSegment>,
) {
    let duration = now_duration_ms(started);
    let (prompt_tokens, completion_tokens, usage_estimated) = match result.usage {
        Some(CompletionUsage {
            prompt_tokens,
            completion_tokens,
        }) => (prompt_tokens, completion_tokens, false),
        None => (
            messages_tokens(messages).min(u32::MAX as usize) as u32,
            estimate_tokens(&result.content).min(u32::MAX as usize) as u32,
            true,
        ),
    };
    let mut record = handle.record.lock_or_recover();
    if let Some(entry) = record.prompts_mut().get_mut(index) {
        entry.duration_ms = duration;
        entry.prompt_tokens = Some(prompt_tokens);
        entry.completion_tokens = Some(completion_tokens);
        entry.usage_estimated = usage_estimated;
        if segments.is_empty() {
            if !result.reasoning.is_empty() {
                entry.segments.push(ReviewOutputSegment {
                    kind: ReviewOutputKind::Reasoning,
                    text: result.reasoning.clone(),
                });
            }
            if !result.content.is_empty() {
                entry.segments.push(ReviewOutputSegment {
                    kind: ReviewOutputKind::Content,
                    text: result.content.clone(),
                });
            }
        } else {
            entry.segments = segments;
        }
    }
    let total = record.llm_duration_ms().saturating_add(duration);
    record.set_llm_duration_ms(total);
    if let Some(usage) = result.usage {
        let estimate = messages_tokens(messages)
            .saturating_add(tools_tokens)
            .saturating_add(REQUEST_OVERHEAD_TOKENS)
            .max(1) as f64;
        let drift = f64::from(usage.prompt_tokens) / estimate;
        if drift.is_finite() {
            record.record_token_drift(drift);
        }
    }
}

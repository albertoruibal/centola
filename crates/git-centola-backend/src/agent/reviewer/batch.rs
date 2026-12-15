use super::*;

use crate::agent::harness::{self, HarnessToolContext};

pub(super) async fn run_batch(
    handle: &JobHandle,
    provider: &StoredProvider,
    api_key: &str,
    cancel: &CancellationToken,
    indices: Vec<usize>,
    sandbox: Option<&Sandbox>,
) -> Result<(Vec<ReviewComment>, bool), BackendError> {
    let session = handle.snapshot();
    let changes = session.changes.clone();
    let rule = session.rule.clone();
    let batch: Vec<ReviewFile> = indices
        .iter()
        .filter_map(|index| changes.files.get(*index).cloned())
        .collect();
    let head_ref = changes.diff_refs.head_sha.trim().to_owned();
    let available = !head_ref.is_empty()
        && match crate::forge_client::has_commit(&session.repo_path, &head_ref, cancel).await {
            Ok(value) => value,
            Err(BackendError::Cancelled) => return Err(BackendError::Cancelled),
            Err(_) => false,
        };
    if !available {
        let target = if let Some(commit) = &changes.commit {
            format!("commit {}", commit.short_hash)
        } else if let Some(compare) = &changes.compare {
            format!("comparison head {}", compare.head_ref)
        } else {
            format!("{} head commit", crate::forge::forge_label(changes.forge).0)
        };
        let action = if changes.commit.is_some() {
            "start the review again from the commit."
        } else if changes.compare.is_some() {
            "run the comparison again after the ref is available locally."
        } else {
            "use \"Checkout branch\" to fetch it, then start the review again."
        };
        return Err(BackendError::InvalidInput(format!(
            "The {target} is not available locally — {action}"
        )));
    }

    let Some(worktree) = session.worktree.clone() else {
        return Err(BackendError::InvalidInput(
            "The review worktree is missing — resume the review to recreate it.".to_owned(),
        ));
    };
    let exec_timeout_ms = session
        .sandbox
        .as_ref()
        .map_or(120_000, |config| config.exec_timeout_ms);
    let context = HarnessToolContext {
        workspace: &worktree,
        sandbox,
        exec_timeout_ms,
        tool_result_chars: tool_result_limit(provider),
    };
    let batch_index = session.job.batch_index.saturating_sub(1) as usize;
    let fresh = vec![
        ChatMessage {
            role: "system".to_owned(),
            content: fit_system_prompt(
                &rule,
                &changes,
                &batch,
                session.job.batch_index as usize,
                session.job.batch_total as usize,
                effective_budget(&session),
            ),
            tool_call_id: None,
            tool_calls: Vec::new(),
        },
        ChatMessage {
            role: "user".to_owned(),
            content: format!(
                "Review the {} changes above. Report each issue by calling add_comment; only comment on the files listed above. When you are done, call finish_batch.",
                if changes.commit.is_some() {
                    "commit"
                } else if changes.compare.is_some() {
                    "branch comparison"
                } else {
                    "merge request"
                }
            ),
            tool_call_id: None,
            tool_calls: Vec::new(),
        },
    ];

    let resume = session
        .checkpoint
        .as_ref()
        .filter(|checkpoint| checkpoint.batch_index == batch_index)
        .cloned();
    let mut messages = resume
        .as_ref()
        .map(|checkpoint| checkpoint.messages.clone())
        .unwrap_or(fresh);
    let mut step = resume
        .as_ref()
        .map(|checkpoint| checkpoint.step.saturating_sub(1))
        .unwrap_or(0);
    let mut batch_comments: Vec<ReviewComment> = Vec::new();
    let mut last_assistant_text = String::new();
    let mut seen_calls: HashSet<String> = HashSet::new();
    let mut recent_signatures: VecDeque<String> = VecDeque::new();
    let mut nudges = 0u32;
    let mut wrapup_nudges = 0u32;
    // Set when the round or LLM-time cap has hit: further rounds are
    // report-or-finish rounds (tool_choice "required", read/search refused).
    let mut limit_ask = false;
    // Report attempts made since the cap hit (see MAX_CAPPED_ROUNDS).
    let mut capped_rounds = 0u32;
    // `search_code` calls that returned no matches in this batch. Past the
    // budget, further searches are refused without running git (see
    // MAX_EMPTY_SEARCHES). A paused batch that is manually resumed starts
    // counting again — deliberate, the operator asked for another try.
    let mut empty_searches = 0usize;
    // Paths whose read_file calls already failed (path, full error result with
    // the "did you mean" suggestions). Feeds the typo-read budget below.
    let mut failed_reads: Vec<(String, String)> = Vec::new();
    // Failed reads of typo variants of already-failed paths. Once this reaches
    // MAX_TYPO_READ_RETRIES, further typo-shaped read attempts are refused
    // without running git — the rev1a2618177971 attractor burned 31 fails on
    // 17 spellings of one file while ignoring the suggestions verbatim.
    let mut typo_read_failures = 0usize;

    loop {
        if handle.cancelled.load(Ordering::SeqCst) || handle.paused.load(Ordering::SeqCst) {
            return Ok((batch_comments, false));
        }
        if batch_limits_hit(step, record_llm_ms(handle)) {
            // The batch has spent its allowance: remaining rounds are
            // report-or-finish rounds. `tool_choice: "required"` forces a tool
            // call and read/search are refused in the loop below, so the only
            // executable calls left are add_comment and finish_batch — findings
            // reach the record instead of dying in a text summary. The ask is
            // pushed fresh each pass and rides the request: a checkpoint
            // resume replays messages without it, and this re-adds it. Pop
            // only a trailing ask (a capped round that ended with tool results
            // must keep them — deleting a tool result would strand its
            // assistant tool_calls message on the next request).
            if matches!(
                messages.last(),
                Some(message) if message.role == "user" && message.content == ROUND_LIMIT_NUDGE
            ) {
                messages.pop();
            }
            messages.push(ChatMessage {
                role: "user".to_owned(),
                content: ROUND_LIMIT_NUDGE.to_owned(),
                tool_call_id: None,
                tool_calls: Vec::new(),
            });
            limit_ask = true;
        }
        step += 1;
        {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record.job.batch_step = step as u32;
        }

        let result: Option<CompletionResult>;
        let mut prompt_index: usize;
        let mut context_attempts = 0usize;
        let mut stream_retries = 0usize;
        let mut streaming = true;
        loop {
            if handle.cancelled.load(Ordering::SeqCst) || handle.paused.load(Ordering::SeqCst) {
                return Ok((batch_comments, false));
            }
            let (budget, job_batch_index, job_batch_total) = handle.budget_context();
            let system_budget = system_prompt_budget(&messages, budget);
            if let Some(system) = messages.first_mut()
                && system.role == "system"
            {
                system.content = fit_system_prompt(
                    &rule,
                    &changes,
                    &batch,
                    job_batch_index as usize,
                    job_batch_total as usize,
                    system_budget,
                );
            }
            if !prune_messages(&mut messages, budget) {
                return Err(BackendError::InvalidInput(format!(
                    "review prompt is too large for the model context ({} estimated tokens including the tool schema; message budget {budget}); increase Context (K) or review a smaller change.",
                    request_tokens(&messages, rule.suggest_changes)
                )));
            }
            {
                let mut record = handle
                    .record
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                record.checkpoint = Some(BatchCheckpoint {
                    batch_index,
                    messages: messages.clone(),
                    step,
                });
            }
            handle.persist();

            let mut request = json!({
                "model": provider.model,
                "messages": messages.iter().map(to_wire).collect::<Vec<_>>(),
                "tools": native_tools(rule.suggest_changes),
                "tool_choice": "auto",
            });
            // Report-or-finish final rounds (opencode's max-steps pattern,
            // adapted: v1's plain max-steps prompt produced prose instead of
            // tool calls on this model family — rev1a2618177971's cap round
            // answered a text summary while its findings sat unreported; a
            // live replay of nudge-with-tools reproduced the prose, while
            // tool_choice:"required" made the same situation emit add_comment
            // immediately). At the round/time cap the round RUNS WITH TOOLS
            // but the model MUST call one: required (not "auto") forces a
            // tool call, and read/search are refused below, so the only
            // executable tools left are add_comment and finish_batch.
            if limit_ask {
                let object = request.as_object_mut().expect("request is an object");
                if let Some(choice) = object.get_mut("tool_choice") {
                    *choice = json!("required");
                }
            }
            if streaming {
                request["stream"] = json!(true);
                request["stream_options"] = json!({ "include_usage": true });
            }
            if provider.max_tokens > 0 {
                request["max_tokens"] = json!(provider.max_tokens);
            }
            let prompt = record_prompt(handle, step, &request, nudges);
            prompt_index = prompt;

            let segments = std::sync::Mutex::new(Vec::new());
            let started = now_ms();
            let response = {
                let mut content = |chunk: &str| {
                    push_segment(
                        &mut segments
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner),
                        ReviewOutputKind::Content,
                        chunk,
                    );
                };
                let mut reasoning = |chunk: &str| {
                    push_segment(
                        &mut segments
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner),
                        ReviewOutputKind::Reasoning,
                        chunk,
                    );
                };
                chat_completion(
                    provider,
                    api_key,
                    &request,
                    cancel,
                    &mut content,
                    &mut reasoning,
                )
                .await
            };

            match response {
                Ok(result_value) => {
                    record_usage(
                        handle,
                        prompt_index,
                        started,
                        &result_value,
                        &messages,
                        std::mem::take(
                            &mut *segments
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner),
                        ),
                    );
                    handle.persist();
                    result = Some(result_value);
                    break;
                }
                Err(error) => {
                    remove_prompt(handle, prompt_index);
                    if let Some(details) = error.context_overflow().copied() {
                        if context_attempts >= MAX_CONTEXT_RETRIES {
                            return Err(chat_error(error));
                        }
                        adapt_context_budget(
                            handle,
                            provider,
                            details,
                            &messages,
                            context_attempts,
                        );
                        context_attempts += 1;
                        handle.persist();
                        continue;
                    }
                    if error.is_transient_transport() && stream_retries < MAX_STREAM_RETRIES {
                        // Streaming tool-call deltas are the fragile part on
                        // some local servers; retry the same turn as a plain
                        // JSON response instead.
                        streaming = false;
                        let factor = 1u32 << stream_retries.min(4);
                        stream_retries += 1;
                        let delay = STREAM_RETRY_BASE_DELAY * factor;
                        let interrupted = tokio::select! {
                            () = cancel.cancelled() => true,
                            () = tokio::time::sleep(delay) => false,
                        };
                        if interrupted {
                            return Err(BackendError::Cancelled);
                        }
                        continue;
                    }
                    return Err(chat_error(error));
                }
            }
        }
        let Some(result) = result else {
            return Err(BackendError::Upstream(
                "AI request failed without a response".to_owned(),
            ));
        };
        if limit_ask {
            // Capped round: `tool_choice: "required"` forces a tool call.
            // A compliant round reaches the execution loop below, where the
            // guards refuse read/search — so only add_comment and finish_batch
            // can do anything. A prose answer (no calls, despite "required")
            // gets one retry per MAX_CAPPED_ROUNDS before the batch ends with
            // what is banked — findings are never silently discarded
            // (rev1a2618177971 regression).
            capped_rounds += 1;
            if result.tool_calls.is_empty() {
                if capped_rounds >= MAX_CAPPED_ROUNDS {
                    let finished = !batch_comments.is_empty();
                    return Ok((batch_comments, finished));
                }
                messages.push(ChatMessage {
                    role: "assistant".to_owned(),
                    content: result.content.clone(),
                    tool_call_id: None,
                    tool_calls: Vec::new(),
                });
                continue;
            }
            // With calls: fall through — the assistant message and the call
            // execution happen in the shared path below. When the model
            // still has not finished after MAX_CAPPED_ROUNDS report rounds,
            // the batch ends right after this round's calls execute.
        }

        if result.tool_calls.is_empty() {
            if nudges >= MAX_NUDGES {
                return Ok((batch_comments, false));
            }
            nudges += 1;
            let truncated = result.finish_reason.as_deref() == Some("length");
            let repeated = !truncated && looks_repeated(&result.content, &last_assistant_text);
            messages.push(ChatMessage {
                role: "assistant".to_owned(),
                content: result.content.clone(),
                tool_call_id: None,
                tool_calls: Vec::new(),
            });
            let nudge = if truncated {
                truncated_nudge_message((provider.max_tokens > 0).then_some(provider.max_tokens))
            } else {
                nudge_message(repeated, batch_comments.len())
            };
            messages.push(ChatMessage {
                role: "user".to_owned(),
                content: nudge,
                tool_call_id: None,
                tool_calls: Vec::new(),
            });
            last_assistant_text = result.content;
            continue;
        }

        messages.push(ChatMessage {
            role: "assistant".to_owned(),
            content: result.content.clone(),
            tool_call_id: None,
            tool_calls: result.tool_calls.clone(),
        });
        if !result.content.is_empty() {
            last_assistant_text = result.content;
        }
        let mut finished = false;
        for call in &result.tool_calls {
            if handle.cancelled.load(Ordering::SeqCst) || handle.paused.load(Ordering::SeqCst) {
                return Ok((batch_comments, false));
            }
            let started = now_ms();
            let mut output = if call.name == "finish_batch" {
                finished = true;
                "batch finished".to_owned()
            } else if call.name == "add_comment" {
                handle_add_comment(
                    handle,
                    &rule,
                    &changes.files,
                    &call.args,
                    &mut batch_comments,
                )
            } else if limit_ask {
                // Report-or-finish round: exploration is refused without
                // running git, so the forced tool call can only report or
                // finish. Deterministic, prune-survivable, nothing to argue
                // with.
                capped_round_refusal()
            } else if call.name == "search_code" && empty_searches >= MAX_EMPTY_SEARCHES {
                // Budget spent: refuse without running git. Deterministic
                // prevention — no prompt wording a settled loop can argue
                // with, and it lands in the newest tool message every
                // round, so it survives message pruning.
                empty_search_budget_output()
            } else if call.name == "read_file"
                && call
                    .args
                    .get("path")
                    .and_then(|value| value.as_str())
                    .is_some_and(|path| typo_read_blocked(path, &failed_reads, typo_read_failures))
            {
                // Typo-read budget spent: refuse without running git, restating
                // the exact paths the earlier suggestions carried (those
                // messages may already be pruned).
                typo_read_budget_output(&failed_reads)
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
            {
                // Feed the typo-read budget: a failure on a suggested path (the
                // model followed our advice) and a failure on a genuinely new
                // path are free; a failure on yet another spelling of an
                // already-failed path burns the budget.
                if let Some(path) = call.args.get("path").and_then(|value| value.as_str()) {
                    if was_suggested(path, &failed_reads) {
                        // followed the suggestion; harmless miss
                    } else if failed_reads
                        .iter()
                        .any(|(failed, _)| is_close_path_typos(failed, path))
                    {
                        typo_read_failures += 1;
                    } else if !failed_reads.iter().any(|(failed, _)| failed == path) {
                        failed_reads.push((path.to_owned(), output.clone()));
                    }
                }
            }
            let call_key = call_key(call);
            if !seen_calls.insert(call_key) {
                output.push_str(
                    "\n(hint: this exact tool call already ran and returned the result above. Do not repeat it, and do not call it again with different arguments for the same purpose the earlier call already covered. Use the results you already have, or — when you are done and have reported what you found — call finish_batch to end the batch.)",
                );
            }
            let trace = ReviewTraceStep {
                batch_index: handle.batch_index(),
                step: step as u32,
                tool: call.name.clone(),
                args: call.args.clone(),
                result_summary: summarize_result(&output),
                result: output.clone(),
                duration_ms: now_duration_ms(started),
            };
            {
                let mut record = handle
                    .record
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                record.job.trace.push(trace);
            }
            messages.push(ChatMessage {
                role: "tool".to_owned(),
                content: output,
                tool_call_id: Some(call.id.clone()),
                tool_calls: Vec::new(),
            });
        }
        if finished {
            return Ok((batch_comments, true));
        }
        // After the cap, only add_comment/finish_batch do anything; a model
        // that keeps "reporting" without finishing burns MAX_CAPPED_ROUNDS
        // and then the batch ends with the findings banked so far — never
        // paused-with-undo over exploratory rounds that were refused anyway.
        if limit_ask && capped_rounds >= MAX_CAPPED_ROUNDS {
            let has_findings = !batch_comments.is_empty();
            return Ok((batch_comments, has_findings));
        }
        recent_signatures.push_back(round_signature(&result.tool_calls));
        while recent_signatures.len() > MAX_REPEAT_PERIOD * (MAX_REPEAT_ROUNDS + 1) {
            recent_signatures.pop_front();
        }
        if repeats_cycle(&recent_signatures)
            || signature_occurrences(&recent_signatures) > MAX_SIGNATURE_OCCURRENCES
        {
            // The round contributed nothing the model has not already seen.
            // A plain loop pause works when nothing was reported yet, but a
            // review sitting on findings deserves one ask to wrap up first:
            // report what it found or call finish_batch. If it still loops
            // after that, end the batch as finished: the comments are in.
            if batch_comments.is_empty() || wrapup_nudges >= MAX_WRAPUP_NUDGES {
                let finished = !batch_comments.is_empty();
                return Ok((batch_comments, finished));
            }
            wrapup_nudges += 1;
            messages.push(ChatMessage {
                role: "user".to_owned(),
                content: WRAPUP_NUDGE.to_owned(),
                tool_call_id: None,
                tool_calls: Vec::new(),
            });
            continue;
        }
    }
}

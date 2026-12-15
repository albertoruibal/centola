use super::*;

pub(super) fn chat_error(error: ChatError) -> BackendError {
    match error {
        ChatError::Backend(error) => error,
        ChatError::ContextOverflow { message, .. } => BackendError::Upstream(message),
    }
}

pub(super) fn handle_add_comment(
    handle: &JobHandle,
    rule: &ReviewRule,
    files: &[ReviewFile],
    args: &Value,
    batch_comments: &mut Vec<ReviewComment>,
) -> String {
    if rule.max_comments > 0 && handle.comments_len() >= rule.max_comments as usize {
        return format!(
            "comment limit reached ({}); stop adding comments and call finish_batch",
            rule.max_comments
        );
    }
    // The session snapshots its rule when the review starts, but the comment
    // prefix is a live setting: pick up changes made in Settings while the
    // review is running or after it was paused.
    let mut rule = rule.clone();
    rule.comment_prefix = handle.with_record(|record| record.rule.comment_prefix.clone());
    let result = comment_from_tool(args, &rule, files, "");
    let Some(mut comment) = result.comment else {
        return format!(
            "comment rejected: {}",
            result.hint.as_deref().unwrap_or("invalid arguments")
        );
    };
    let seq = handle.comment_seq.fetch_add(1, Ordering::SeqCst) + 1;
    comment.id = format!("c{seq}");
    batch_comments.push(comment.clone());
    sync_comments(handle, vec![comment.clone()], ReviewCommentStage::Parsed);
    let anchor = comment
        .new_line
        .map(|line| format!(":{line}"))
        .unwrap_or_default();
    match result.hint {
        Some(hint) => format!("comment added for {}{anchor} ({hint})", comment.file_path),
        None => format!("comment added for {}{anchor}", comment.file_path),
    }
}

pub(super) fn push_segment(
    segments: &mut Vec<ReviewOutputSegment>,
    kind: ReviewOutputKind,
    text: &str,
) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = segments.last_mut()
        && last.kind == kind
    {
        last.text.push_str(text);
        return;
    }
    segments.push(ReviewOutputSegment {
        kind,
        text: text.to_owned(),
    });
}

pub(super) fn record_prompt(
    handle: &JobHandle,
    step: usize,
    request: &Value,
    nudges: u32,
) -> usize {
    let text = serde_json::to_string_pretty(request).unwrap_or_default();
    let chars = text.chars().count();
    let entry = ReviewPromptStep {
        batch_index: handle.batch_index(),
        step: step as u32,
        text,
        chars: chars as u32,
        truncated: false,
        duration_ms: 0,
        prompt_tokens: None,
        completion_tokens: None,
        usage_estimated: false,
        nudges,
        segments: Vec::new(),
    };
    let mut record = handle
        .record
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    record.job.prompts.push(entry);
    record.job.prompts.len() - 1
}

pub(super) fn remove_prompt(handle: &JobHandle, index: usize) {
    let mut record = handle
        .record
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if index < record.job.prompts.len() {
        record.job.prompts.remove(index);
    }
}

/// LLM busy time already spent in the current batch, derived from the prompt
/// journal rather than a loop counter so a resumed batch keeps its spent time.
pub(super) fn record_llm_ms(handle: &JobHandle) -> u64 {
    let batch_index = handle.batch_index();
    handle.with_record(|record| {
        record
            .job
            .prompts
            .iter()
            .filter(|prompt| prompt.batch_index == batch_index)
            .map(|prompt| prompt.duration_ms)
            .sum()
    })
}

pub(super) fn record_usage(
    handle: &JobHandle,
    index: usize,
    started: u64,
    result: &CompletionResult,
    messages: &[ChatMessage],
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
    let mut record = handle
        .record
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(entry) = record.job.prompts.get_mut(index) {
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
    record.job.llm_duration_ms = record.job.llm_duration_ms.saturating_add(duration);
    if let Some(usage) = result.usage {
        let estimate = messages_tokens(messages).max(1) as f64;
        let drift = f64::from(usage.prompt_tokens) / estimate;
        if drift.is_finite() && drift > record.token_drift {
            record.token_drift = drift.min(MAX_TOKEN_DRIFT);
        }
    }
}

pub(super) fn adapt_context_budget(
    handle: &JobHandle,
    provider: &StoredProvider,
    details: crate::ai::ContextOverflowDetails,
    messages: &[ChatMessage],
    attempt: usize,
) {
    let estimate = messages_tokens(messages).max(1) as f64;
    let mut record = handle
        .record
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(prompt_tokens) = details.prompt_tokens
        && prompt_tokens > 0
    {
        let drift = f64::from(prompt_tokens) / estimate;
        if drift.is_finite() && drift > record.token_drift {
            record.token_drift = drift.clamp(1.0, MAX_TOKEN_DRIFT);
        }
    }
    if let Some(context_size) = details.context_size
        && context_size > 0
    {
        let context_size = context_size as usize;
        let output_reserve = output_reserve_for(context_size, provider);
        let next = context_size
            .saturating_sub(output_reserve)
            .saturating_sub(tools_tokens(record.rule.suggest_changes))
            .saturating_sub(SAFETY_MARGIN_TOKENS)
            .max(1024);
        record.budget = record.budget.min(next);
        if let Some(prompt_tokens) = details.prompt_tokens
            && prompt_tokens > 0
        {
            let target = context_size
                .saturating_sub(output_reserve)
                .saturating_sub(SAFETY_MARGIN_TOKENS)
                .max(1024);
            let scale = (target as f64 / f64::from(prompt_tokens)).clamp(0.05, 0.95);
            record.budget = ((record.budget as f64) * scale).floor().max(1024.0) as usize;
        }
    } else {
        record.budget = (record.budget / 2).max(1024);
    }
    if attempt > 0 {
        record.budget = ((record.budget as f64) * 0.85).floor() as usize;
        record.budget = record.budget.max(1024);
    }
}

pub(super) fn nudge_message(repeated: bool, comment_count: usize) -> String {
    let prefix = if repeated {
        "You are repeating yourself instead of reviewing. "
    } else if comment_count == 0 {
        "You have not reported anything via add_comment in this batch. "
    } else {
        "You ended this batch without calling finish_batch. "
    };
    format!(
        "{prefix}Either call add_comment now, once for each issue you can substantiate in the files listed above, or — if there is nothing more to report — call finish_batch to end this batch. Never write the review as prose."
    )
}

/// Nudge for a reply the provider cut off at the output token limit: the model
/// never reached a tool call because it was truncated, not because it refused.
pub(super) fn truncated_nudge_message(max_tokens: Option<u32>) -> String {
    let limit = match max_tokens {
        Some(tokens) if tokens > 0 => format!(" after {tokens} output tokens"),
        _ => String::new(),
    };
    format!(
        "Your previous reply was cut off by the output token limit{limit}. Skip any leftover thinking: call add_comment now, once for each issue you can substantiate in the files listed above, or — if there is nothing more to report — call finish_batch to end this batch. Keep replies short."
    )
}

pub(super) fn native_tools(suggest_changes: bool) -> Vec<Value> {
    tool_definitions(suggest_changes)
        .into_iter()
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

pub(super) fn tools_tokens(suggest_changes: bool) -> usize {
    static TOOLS_TOKENS: OnceLock<[usize; 2]> = OnceLock::new();
    let tokens = TOOLS_TOKENS.get_or_init(|| {
        let mut out = [0usize; 2];
        for (index, enabled) in [false, true].into_iter().enumerate() {
            let tools = serde_json::to_string(&native_tools(enabled)).unwrap_or_default();
            out[index] = estimate_tokens(&tools);
        }
        out
    });
    tokens[usize::from(suggest_changes)]
}

pub(super) fn request_tokens(messages: &[ChatMessage], suggest_changes: bool) -> usize {
    messages_tokens(messages)
        .saturating_add(tools_tokens(suggest_changes))
        .saturating_add(REQUEST_OVERHEAD_TOKENS)
}

pub(super) fn system_prompt_budget(messages: &[ChatMessage], budget: usize) -> usize {
    let non_system = messages
        .iter()
        .filter(|message| message.role != "system")
        .map(message_tokens)
        .sum::<usize>();
    budget.saturating_sub(non_system).max(512)
}

pub(super) const DIFF_TRUNCATED_SUFFIX: &str = "\n… [diff truncated to fit the model context; use read_file or search_code to inspect the rest]";

pub(super) fn truncate_diff(diff: &str, max_chars: usize) -> String {
    if diff.chars().count() <= max_chars {
        return diff.to_owned();
    }
    if max_chars <= DIFF_TRUNCATED_SUFFIX.chars().count() {
        return DIFF_TRUNCATED_SUFFIX.chars().take(max_chars).collect();
    }
    let head: String = diff
        .chars()
        .take(max_chars - DIFF_TRUNCATED_SUFFIX.chars().count())
        .collect();
    format!("{head}{DIFF_TRUNCATED_SUFFIX}")
}

pub(super) fn fit_system_prompt(
    rule: &ReviewRule,
    changes: &ReviewChanges,
    batch: &[ReviewFile],
    batch_index: usize,
    batch_total: usize,
    budget: usize,
) -> String {
    let full = build_system_prompt(rule, changes, batch, batch_index, batch_total);
    if estimate_tokens(&full) <= budget {
        return full;
    }
    let header = build_system_prompt(
        rule,
        changes,
        &batch
            .iter()
            .map(|file| ReviewFile {
                diff: String::new(),
                ..file.clone()
            })
            .collect::<Vec<_>>(),
        batch_index,
        batch_total,
    );
    let available =
        ((budget.saturating_sub(estimate_tokens(&header))) as f64 * 3.5).floor() as usize;
    if available == 0 {
        return header;
    }
    let mut caps: HashMap<usize, usize> = HashMap::new();
    let mut remaining = available;
    let mut pending: Vec<usize> = batch
        .iter()
        .enumerate()
        .filter(|(_, file)| !file.diff.is_empty())
        .map(|(index, _)| index)
        .collect();
    while !pending.is_empty() {
        let share = remaining / pending.len();
        let fits: Vec<usize> = pending
            .iter()
            .copied()
            .filter(|index| batch[*index].diff.chars().count() <= share)
            .collect();
        if fits.is_empty() {
            for index in pending {
                caps.insert(index, share);
            }
            break;
        }
        for index in &fits {
            let length = batch[*index].diff.chars().count();
            caps.insert(*index, length);
            remaining = remaining.saturating_sub(length);
        }
        pending.retain(|index| !fits.contains(index));
    }
    let fitted: Vec<ReviewFile> = batch
        .iter()
        .enumerate()
        .map(|(index, file)| ReviewFile {
            diff: truncate_diff(
                &file.diff,
                caps.get(&index)
                    .copied()
                    .unwrap_or_else(|| file.diff.chars().count()),
            ),
            ..file.clone()
        })
        .collect();
    build_system_prompt(rule, changes, &fitted, batch_index, batch_total)
}

pub(super) fn build_system_prompt(
    rule: &ReviewRule,
    changes: &ReviewChanges,
    batch: &[ReviewFile],
    batch_index: usize,
    batch_total: usize,
) -> String {
    let batching = batch_total > 1;
    let files = batch
        .iter()
        .map(|file| {
            format!(
                "- {}{}{}",
                file.new_path,
                if file.new_file { " (new)" } else { "" },
                if file.deleted_file { " (deleted)" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let diffs = batch
        .iter()
        .map(|file| {
            format!(
                "### {}\n{}",
                file.new_path,
                if file.diff.is_empty() {
                    "(binary or empty diff)"
                } else {
                    &file.diff
                }
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let target = if changes.commit.is_some() {
        "commit"
    } else if changes.compare.is_some() {
        "branch comparison"
    } else {
        crate::forge::forge_label(changes.forge).0
    };
    let head_label = if changes.commit.is_some() {
        "the commit"
    } else if changes.compare.is_some() {
        "the comparison head"
    } else {
        "the merge request head"
    };
    let mut lines = vec![
        format!(
            "You are reviewing a {}.",
            if changes.commit.is_some() {
                "single commit"
            } else if changes.compare.is_some() {
                "branch comparison"
            } else {
                target
            }
        ),
        rule.instructions.clone(),
        String::new(),
    ];

    if let Some(commit) = &changes.commit {
        lines.push(format!("Commit {}: {}", commit.short_hash, commit.subject));
        lines.push(format!("Author: {}", commit.author));
        lines.push(match &commit.base_hash {
            Some(base) => format!(
                "Base: {} (first parent)",
                base.chars().take(8).collect::<String>()
            ),
            None => "Root commit: every file is new.".to_owned(),
        });
    } else if let Some(compare) = &changes.compare {
        lines.push(format!(
            "Comparison: {} → {}",
            compare.head_ref, compare.base_ref
        ));
        lines.push(match compare.mode {
            git_centola_types::CompareMode::MergeBase => format!(
                "Comparing {}...{} from merge base {}",
                compare.base_ref,
                compare.head_ref,
                compare
                    .merge_base_sha
                    .as_deref()
                    .unwrap_or(&compare.base_sha)
                    .chars()
                    .take(8)
                    .collect::<String>()
            ),
            git_centola_types::CompareMode::Direct => format!(
                "Comparing {}..{} directly (tip to tip)",
                compare.base_ref, compare.head_ref
            ),
        });
        if compare.ahead > 0 || compare.behind > 0 {
            lines.push(format!(
                "Commits: head is {} ahead and {} behind the base.",
                compare.ahead, compare.behind
            ));
        }
    } else {
        lines.push(format!(
            "{} #{}: {}",
            if changes.forge == git_centola_types::ForgeKind::GitHub {
                "Pull request"
            } else {
                "Merge request"
            },
            changes.mr.iid,
            changes.mr.title
        ));
        lines.push(format!(
            "Branches: {} → {}",
            changes.mr.source_branch, changes.mr.target_branch
        ));
    }

    lines.push(String::new());
    if batching {
        lines.push(format!(
            "This is batch {} of {} of this {}; only the files listed below are under review here. The remaining changed files are covered by the other batches — do not search for them, read their diffs, or comment on them.",
            batch_index,
            batch_total,
            if changes.commit.is_some() {
                "commit"
            } else if changes.compare.is_some() {
                "branch comparison"
            } else {
                "merge request"
            }
        ));
        lines.push(String::new());
    }
    lines.push(if batching {
        "Changed files in this batch:".to_owned()
    } else {
        "Changed files:".to_owned()
    });
    lines.push(files);
    lines.push(String::new());
    lines.push(
        if changes
            .commit
            .as_ref()
            .is_some_and(|commit| commit.base_hash.is_some())
        {
            format!(
                "Diff against {}:",
                changes
                    .commit
                    .as_ref()
                    .and_then(|commit| commit.base_hash.as_deref())
                    .unwrap_or_default()
                    .chars()
                    .take(8)
                    .collect::<String>()
            )
        } else {
            "Diff:".to_owned()
        },
    );
    lines.push(diffs);
    lines.push(String::new());
    lines.push(format!(
        "A scratch worktree at {head_label} is checked out for your tools: the file, search, and git tools plus bash operate on that worktree. You may write or edit files and run commands there to verify behavior or reproduce an issue, but those changes are disposable and are not part of the review — never base a comment on your own edits, and never touch the user's checkout."
    ));
    lines.push(String::new());
    lines.push(format!(
        "Before writing a comment, verify the fact against the repository at {head_label} — read the file and search related code, including files that are not part of the diff (callers, interfaces, tests, config). Only report an issue you can substantiate with a concrete file and line; if the code already handles the case, do not comment."
    ));
    lines.push(String::new());
    lines.push(
        "You have a limited search budget per batch. If several searches on a topic return no matches, the code you are looking for is almost certainly not in this repository: STOP searching for it — do not re-run the search rephrased or in parts — and move on to the next topic. When nothing worth inspecting or reporting remains, call finish_batch."
            .to_owned(),
    );
    if batching {
        lines.push(String::new());
        lines.push(
            "Reading unchanged repository files to confirm a finding is fine, but a changed file handled by another batch is out of scope: do not inspect or comment on a changed file that is not listed above."
                .to_owned(),
        );
    }
    lines.push(String::new());
    lines.push(format!(
        "Report every issue by calling add_comment as soon as you can substantiate it — never wait until the end, and never write comments in a final message. Use the provided tools to read the rest of the repository at {head_label} before commenting. Give a line that is present in the diff, or omit the anchor for a comment about the file as a whole rather than guessing a line."
    ));
    if rule.suggest_changes {
        lines.push(String::new());
        lines.push(
            "When a concrete replacement fixes the issue, set the suggestion argument to the exact replacement code and keep the body as the explanation. Set suggestionStartLine to the first replaced line and newLine to the last; for a single line set both to the same line. Only suggest changes for new-side lines, do not wrap the suggestion in a code fence, and do not combine unrelated edits."
                .to_owned(),
        );
    }
    lines.push(String::new());
    lines.push(
        "When you have covered the diff and have nothing further to report or inspect, call finish_batch to end this batch. Never write the review as a final message."
            .to_owned(),
    );
    lines.join("\n")
}

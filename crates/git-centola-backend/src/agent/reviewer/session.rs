use super::*;

pub(super) fn lean_job(job: ReviewJob) -> ReviewJob {
    lean_job_ref(&job)
}

pub(super) fn lean_job_ref(job: &ReviewJob) -> ReviewJob {
    let last = job.prompts.len().saturating_sub(1);
    ReviewJob {
        id: job.id.clone(),
        state: job.state,
        batch_index: job.batch_index,
        batch_total: job.batch_total,
        batch_step: job.batch_step,
        trace: job.trace.clone(),
        prompts: job
            .prompts
            .iter()
            .enumerate()
            .map(|(index, prompt)| ReviewPromptStep {
                batch_index: prompt.batch_index,
                step: prompt.step,
                text: String::new(),
                chars: prompt.chars,
                truncated: prompt.truncated,
                duration_ms: prompt.duration_ms,
                prompt_tokens: prompt.prompt_tokens,
                completion_tokens: prompt.completion_tokens,
                usage_estimated: prompt.usage_estimated,
                nudges: prompt.nudges,
                // The renderer only needs to know whether a step produced any
                // output before fetching it on demand. Keep a text-free copy of
                // the segments as that marker instead of the full response.
                segments: if index == last {
                    prompt.segments.clone()
                } else {
                    prompt
                        .segments
                        .iter()
                        .map(|segment| ReviewOutputSegment {
                            kind: segment.kind,
                            text: String::new(),
                        })
                        .collect()
                },
            })
            .collect(),
        llm_duration_ms: job.llm_duration_ms,
        comments: job.comments.clone(),
        error: job.error.clone(),
        stalled_batch: job.stalled_batch,
    }
}

pub(super) fn public_session(session: &StoredReviewSession) -> ReviewSession {
    ReviewSession {
        id: session.id.clone(),
        iid: session.changes.mr.iid,
        title: session.changes.mr.title.clone(),
        state: session.job.state,
        updated_at: session.updated_at,
        provider_id: session.provider_id.clone(),
        comment_count: session.job.comments.len() as u32,
        batch_index: session.job.batch_index,
        batch_total: session.job.batch_total,
        llm_duration_ms: session.job.llm_duration_ms,
        forge: session.changes.forge,
        commit: session
            .changes
            .commit
            .as_ref()
            .map(|commit| commit.short_hash.clone()),
        compare: session.changes.compare.as_ref().map(|compare| {
            format!(
                "{}{}{}",
                compare.base_ref,
                if compare.mode == git_centola_types::CompareMode::MergeBase {
                    "..."
                } else {
                    ".."
                },
                compare.head_ref
            )
        }),
    }
}

pub(super) fn next_comment_seq(comments: &[ReviewComment]) -> u64 {
    let mut seq = comments.len() as u64;
    for comment in comments {
        let digits: String = comment
            .id
            .chars()
            .rev()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if let Ok(value) = digits.parse::<u64>() {
            seq = seq.max(value);
        }
    }
    seq
}

pub(super) fn merge_comment(target: &mut ReviewComment, next: &ReviewComment) {
    target.body = next.body.clone();
    target.suggestion = next.suggestion.clone();
    target.suggestion_start_line = next.suggestion_start_line;
    target.status = next.status;
    target.hidden = next.hidden;
    target.discussion_id = next.discussion_id.clone();
    target.error = next.error.clone();
}

pub(super) fn comment_key(comment: &ReviewComment) -> String {
    let body = if comment.old_line.is_none() && comment.new_line.is_none() {
        comment.body.as_str()
    } else {
        ""
    };
    format!(
        "{}\u{0}{}\u{0}{}\u{0}{}",
        comment.file_path,
        comment
            .old_line
            .map(|line| line.to_string())
            .unwrap_or_default(),
        comment
            .new_line
            .map(|line| line.to_string())
            .unwrap_or_default(),
        body
    )
}

pub(super) fn sync_comments(
    handle: &JobHandle,
    incoming: Vec<ReviewComment>,
    stage: ReviewCommentStage,
) -> Vec<ReviewComment> {
    let mut record = handle
        .record
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let existing = record.job.comments.clone();
    let mut next = existing.clone();
    let mut by_key: HashMap<String, usize> = existing
        .iter()
        .enumerate()
        .map(|(index, comment)| (comment_key(comment), index))
        .collect();
    let mut seen = HashSet::new();
    for mut comment in incoming {
        let key = comment_key(&comment);
        if !seen.insert(key.clone()) {
            continue;
        }
        if let Some(index) = by_key.get(&key).copied() {
            if next[index].status == ReviewCommentStatus::Pending {
                next[index].file_path = comment.file_path;
                next[index].old_line = comment.old_line;
                next[index].new_line = comment.new_line;
                next[index].severity = comment.severity;
                next[index].body = comment.body;
                next[index].suggestion = comment.suggestion;
                next[index].suggestion_start_line = comment.suggestion_start_line;
                next[index].stage = stage;
            }
        } else {
            let seq = handle.comment_seq.fetch_add(1, Ordering::SeqCst) + 1;
            comment.id = format!("c{seq}");
            comment.stage = stage;
            by_key.insert(key, next.len());
            next.push(comment);
        }
    }
    record.job.comments = next.clone();
    next
}

pub(super) fn finish_with_error(handle: &JobHandle, error: BackendError, generation: u64) {
    if handle.generation() != generation {
        return;
    }
    let paused = handle.paused.load(Ordering::SeqCst);
    let cancelled = handle.cancelled.load(Ordering::SeqCst);
    {
        let mut record = handle
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if paused {
            record.job.state = ReviewJobState::Paused;
        } else if cancelled || matches!(error, BackendError::Cancelled) {
            record.job.state = ReviewJobState::Cancelled;
        } else {
            record.job.state = ReviewJobState::Error;
            record.job.error = Some(error.to_string());
        }
    }
    handle.persist();
}

pub(super) fn now_duration_ms(started: u64) -> u64 {
    now_ms().saturating_sub(started)
}

use super::*;
use crate::LockExt;

pub(super) fn lean_job(session: &StoredReviewSession) -> ReviewJob {
    lean_job_with(session, &session.trace)
}

fn lean_job_with(session: &StoredReviewSession, trace: &[ReviewTraceStep]) -> ReviewJob {
    let job = &session.job;
    ReviewJob {
        id: job.id.clone(),
        instructions: job.instructions.clone(),
        state: job.state,
        batch_index: job.batch_index,
        batch_total: job.batch_total,
        batch_step: job.batch_step,
        trace: crate::agent::engine::run::lean_trace_tail(trace),
        prompts: lean_prompt_steps(&job.prompts),
        llm_duration_ms: job.llm_duration_ms,
        comments: job.comments.clone(),
        error: job.error.clone(),
        stalled_batch: job.stalled_batch,
        context_usage: crate::agent::engine::run::refreshed_context_usage(
            job.context_usage,
            &job.prompts,
        ),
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
    target.old_line = next.old_line;
    target.new_line = next.new_line;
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
    let mut record = handle.record.lock_or_recover();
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
            let seq = next_comment_seq(&next) + 1;
            comment.id = format!("c{seq}");
            comment.stage = stage;
            by_key.insert(key, next.len());
            next.push(comment);
        }
    }
    record.job.comments = next.clone();
    next
}

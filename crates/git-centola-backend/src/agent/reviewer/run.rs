use super::*;
use crate::LockExt;

pub(super) async fn run_review(
    handle: Arc<JobHandle>,
    provider: StoredProvider,
    api_key: String,
    cancel: CancellationToken,
    generation: u64,
    sandbox: Option<Sandbox>,
) -> Result<(), BackendError> {
    let result = run_review_loop(
        handle,
        provider,
        api_key,
        cancel,
        generation,
        sandbox.as_ref(),
    )
    .await;
    if let Some(sandbox) = sandbox {
        sandbox.stop();
    }
    result
}

struct ReviewLoop;

impl crate::agent::engine::batch::BatchLoopSpec<StoredReviewSession> for ReviewLoop {
    type Harness = ReviewBatchHarness;

    fn plan(&self, handle: &JobHandle, provider: &StoredProvider) -> (usize, usize) {
        plan_review(handle, provider);
        handle.batch_plan()
    }

    fn prepare(&self, handle: &JobHandle, index: usize) -> bool {
        prepare_batch_checkpoint(handle, index)
    }

    fn harness(
        &self,
        handle: &JobHandle,
        batch_index: usize,
        batch_total: usize,
    ) -> Result<ReviewBatchHarness, BackendError> {
        let session = handle.snapshot();
        let indices = handle
            .with_record(|record| record.batches.get(batch_index).cloned().unwrap_or_default());
        let batch = indices
            .iter()
            .filter_map(|index| session.changes.files.get(*index).cloned())
            .collect();
        let Some(worktree) = session.worktree.clone() else {
            return Err(BackendError::InvalidInput(
                "The review worktree is missing — resume the review to recreate it.".to_owned(),
            ));
        };
        Ok(ReviewBatchHarness {
            changes: session.changes,
            rule: session.rule,
            batch,
            worktree,
            batch_index,
            batch_total,
        })
    }

    fn after_batch(&self, handle: &JobHandle, comments: Vec<ReviewComment>) -> bool {
        sync_comments(handle, comments, ReviewCommentStage::Parsed);
        handle.persist();
        let max_comments = handle.max_comments();
        max_comments > 0 && handle.comments_len() >= max_comments
    }
}

async fn run_review_loop(
    handle: Arc<JobHandle>,
    provider: StoredProvider,
    api_key: String,
    cancel: CancellationToken,
    generation: u64,
    sandbox: Option<&Sandbox>,
) -> Result<(), BackendError> {
    if handle.generation() != generation {
        return Ok(());
    }
    let changes = handle.with_record(|record| record.changes.clone());
    let head_ref = changes.diff_refs.head_sha.trim().to_owned();
    let available = !head_ref.is_empty()
        && match crate::forge_client::has_commit(
            handle
                .with_record(|record| record.repo_path.clone())
                .as_path(),
            &head_ref,
            &cancel,
        )
        .await
        {
            Ok(value) => value,
            Err(BackendError::Cancelled) => return Err(BackendError::Cancelled),
            Err(_) => false,
        };
    if !available {
        return Err(super::missing_head_error(&changes));
    }
    crate::agent::engine::batch::run_batches(
        &ReviewLoop,
        &handle,
        &provider,
        &api_key,
        &cancel,
        sandbox,
        generation,
    )
    .await
}

pub(super) fn prepare_batch_checkpoint(handle: &JobHandle, index: usize) -> bool {
    let current = {
        let record = handle.record.lock_or_recover();
        record.checkpoint.clone()
    };
    if current.as_ref().is_some_and(|cp| cp.batch_index == index) {
        return false;
    }
    let finished = {
        let record = handle.record.lock_or_recover();
        batch_has_finished(&record.job, index + 1)
    };
    if finished {
        let mut record = handle.record.lock_or_recover();
        record.checkpoint = None;
        drop(record);
        handle.persist();
        return true;
    }
    let checkpoint = {
        let mut record = handle.record.lock_or_recover();
        let checkpoint = checkpoint_from_logged_batch(&record.job, index + 1);
        if let Some(cp) = &checkpoint {
            record.job.prompts.retain(|prompt| {
                !(prompt.batch_index as usize == index + 1 && prompt.step as usize >= cp.step)
            });
            record.job.trace.retain(|trace| {
                !(trace.batch_index as usize == index + 1 && trace.step as usize >= cp.step)
            });
        }
        record.checkpoint = checkpoint.clone();
        checkpoint
    };
    if checkpoint.is_some() {
        handle.persist();
    }
    false
}

pub(super) fn batch_has_finished(job: &ReviewJob, batch_index: usize) -> bool {
    job.trace
        .iter()
        .any(|trace| trace.batch_index as usize == batch_index && trace.tool == "finish_batch")
}

pub(super) fn checkpoint_from_logged_batch(
    job: &ReviewJob,
    batch_index: usize,
) -> Option<BatchCheckpoint> {
    let last = job
        .prompts
        .iter()
        .filter(|prompt| prompt.batch_index as usize == batch_index)
        .max_by_key(|prompt| prompt.step)?;
    let messages = messages_from_prompt(&last.text)?;
    Some(BatchCheckpoint::new(
        batch_index.saturating_sub(1),
        messages,
        last.step as usize,
    ))
}

pub(super) fn plan_review(handle: &JobHandle, provider: &StoredProvider) {
    let output_reserve = output_reserve_for(provider.context_window as usize, provider);
    let suggest_changes = handle.with_record(|record| record.rule.suggest_changes);
    let configured_budget = (provider.context_window as usize)
        .saturating_sub(output_reserve)
        .saturating_sub(tools_tokens(suggest_changes))
        .saturating_sub(SAFETY_MARGIN_TOKENS)
        .max(1024);
    let mut record = handle.record.lock_or_recover();
    record.budget = if record.batches.is_empty() {
        configured_budget
    } else {
        record.budget.min(configured_budget)
    };
    if record.batches.is_empty() {
        let relevant: Vec<(usize, ReviewFile)> = record
            .changes
            .files
            .iter()
            .enumerate()
            .filter(|(_, file)| {
                let path = if file.new_path.is_empty() {
                    &file.old_path
                } else {
                    &file.new_path
                };
                !path.is_empty() && !matches_any_glob(path, &record.rule.ignore_globs)
            })
            .map(|(index, file)| (index, file.clone()))
            .collect();
        let source = if relevant.is_empty() {
            record
                .changes
                .files
                .iter()
                .enumerate()
                .map(|(index, file)| (index, file.clone()))
                .collect()
        } else {
            relevant
        };
        let budget = ((record.budget as f64) * BATCH_BUDGET_FRACTION).floor() as usize;
        let source_files: Vec<ReviewFile> = source.iter().map(|(_, file)| file.clone()).collect();
        let source_indices: Vec<usize> = source.iter().map(|(index, _)| *index).collect();
        record.batches = batch_file_indices(&source_files, budget, record.rule.batch_by_file)
            .into_iter()
            .map(|batch| {
                batch
                    .into_iter()
                    .filter_map(|index| source_indices.get(index).copied())
                    .collect()
            })
            .collect();
    }
    record.job.batch_total = record.batches.len().max(1) as u32;
    drop(record);
    handle.persist();
}

pub(super) fn batch_file_indices(
    files: &[ReviewFile],
    budget_tokens: usize,
    enabled: bool,
) -> Vec<Vec<usize>> {
    if !enabled || files.is_empty() {
        return vec![(0..files.len()).collect()];
    }
    let mut batches = Vec::new();
    let mut current = Vec::new();
    let mut size = 0usize;
    for (index, file) in files.iter().enumerate() {
        let cost = ((file.diff.len() + file.new_path.len()) as f64 / 3.5).ceil() as usize + 16;
        if !current.is_empty() && size + cost > budget_tokens {
            batches.push(std::mem::take(&mut current));
            size = 0;
        }
        current.push(index);
        size += cost;
    }
    if !current.is_empty() {
        batches.push(current);
    }
    if batches.is_empty() {
        vec![(0..files.len()).collect()]
    } else {
        batches
    }
}

pub(super) fn tool_result_limit(provider: &StoredProvider) -> usize {
    let configured = provider.tool_result_chars as usize;
    if configured > 0 {
        return configured;
    }
    ((provider.context_window as f64 * TOOL_RESULT_CONTEXT_FRACTION) * CHARS_PER_TOKEN)
        .floor()
        .max(1024.0) as usize
}

pub(super) fn effective_budget(session: &StoredReviewSession) -> usize {
    ((session.budget as f64) / session.token_drift.max(1.0))
        .floor()
        .max(1024.0) as usize
}

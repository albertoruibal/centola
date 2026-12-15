use super::*;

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
    plan_review(&handle, &provider);

    let (start, total) = handle.batch_plan();

    for index in start..total {
        if handle.generation() != generation
            || handle.cancelled.load(Ordering::SeqCst)
            || handle.paused.load(Ordering::SeqCst)
        {
            return Ok(());
        }
        let indices = {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record.job.batch_index = (index + 1) as u32;
            record.job.batch_step = 0;
            record.batches.get(index).cloned().unwrap_or_default()
        };

        if prepare_batch_checkpoint(&handle, index) {
            continue;
        }
        let outcome = run_batch(&handle, &provider, &api_key, &cancel, indices, sandbox).await?;
        if handle.generation() != generation
            || handle.cancelled.load(Ordering::SeqCst)
            || handle.paused.load(Ordering::SeqCst)
        {
            return Ok(());
        }
        if !outcome.1 {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record.job.state = ReviewJobState::Paused;
            record.job.stalled_batch = Some(record.job.batch_index);
            record.job.error = None;
            drop(record);
            handle.persist();
            return Ok(());
        }
        {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record.checkpoint = None;
        }
        sync_comments(&handle, outcome.0, ReviewCommentStage::Parsed);
        handle.persist();
        let max_comments = handle.max_comments();
        if max_comments > 0 && handle.comments_len() >= max_comments {
            break;
        }
    }

    if handle.generation() != generation
        || handle.cancelled.load(Ordering::SeqCst)
        || handle.paused.load(Ordering::SeqCst)
    {
        return Ok(());
    }
    {
        let mut record = handle
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        record.job.state = ReviewJobState::Done;
        record.checkpoint = None;
    }
    handle.persist();
    Ok(())
}

pub(super) fn prepare_batch_checkpoint(handle: &JobHandle, index: usize) -> bool {
    let current = {
        let record = handle
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        record.checkpoint.clone()
    };
    if current.as_ref().is_some_and(|cp| cp.batch_index == index) {
        return false;
    }
    let finished = {
        let record = handle
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        batch_has_finished(&record.job, index + 1)
    };
    if finished {
        let mut record = handle
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        record.checkpoint = None;
        drop(record);
        handle.persist();
        return true;
    }
    let checkpoint = {
        let mut record = handle
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
    Some(BatchCheckpoint {
        batch_index: batch_index.saturating_sub(1),
        messages,
        step: last.step as usize,
    })
}

pub(super) fn plan_review(handle: &JobHandle, provider: &StoredProvider) {
    let output_reserve = output_reserve_for(provider.context_window as usize, provider);
    let suggest_changes = handle.with_record(|record| record.rule.suggest_changes);
    let configured_budget = (provider.context_window as usize)
        .saturating_sub(output_reserve)
        .saturating_sub(tools_tokens(suggest_changes))
        .saturating_sub(SAFETY_MARGIN_TOKENS)
        .max(1024);
    let mut record = handle
        .record
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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

pub(super) fn output_reserve_for(window: usize, provider: &StoredProvider) -> usize {
    if provider.max_tokens > 0 {
        provider.max_tokens as usize
    } else {
        ((window as f64) * OUTPUT_RESERVE_FRACTION).floor() as usize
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

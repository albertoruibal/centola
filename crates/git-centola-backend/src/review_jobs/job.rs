use super::*;

pub(super) type SummaryCache = Arc<Mutex<HashMap<String, (PathBuf, ReviewSession)>>>;

pub(super) struct JobHandle {
    pub(super) record: Mutex<StoredReviewSession>,
    pub(super) paused: AtomicBool,
    pub(super) cancelled: AtomicBool,
    pub(super) cancel: Mutex<CancellationToken>,
    pub(super) comment_seq: AtomicU64,
    pub(super) generation: AtomicU64,
    pub(super) sessions_dir: PathBuf,
    pub(super) journaled: Mutex<Vec<ReviewPromptStep>>,
    pub(super) journal_lines: AtomicU64,
    pub(super) summaries: SummaryCache,
}

impl JobHandle {
    pub(super) fn new(
        mut session: StoredReviewSession,
        sessions_dir: PathBuf,
        summaries: SummaryCache,
        journal: Option<(Vec<ReviewPromptStep>, u64)>,
    ) -> Self {
        let comment_seq = next_comment_seq(&session.job.comments);
        let (journaled, journal_lines) = match journal {
            Some((prompts, lines)) => {
                session.job.prompts = prompts.clone();
                (prompts, lines)
            }
            None => (Vec::new(), 0),
        };
        Self {
            record: Mutex::new(session),
            paused: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            cancel: Mutex::new(CancellationToken::new()),
            comment_seq: AtomicU64::new(comment_seq),
            generation: AtomicU64::new(0),
            sessions_dir,
            journaled: Mutex::new(journaled),
            journal_lines: AtomicU64::new(journal_lines),
            summaries,
        }
    }

    pub(super) fn snapshot(&self) -> StoredReviewSession {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Read one field without cloning the full session. Reviews grow large, so
    /// the hot paths must not copy every prompt and tool result just to inspect
    /// a counter or a batch index.
    pub(super) fn with_record<T>(&self, read: impl FnOnce(&StoredReviewSession) -> T) -> T {
        let record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        read(&record)
    }

    pub(super) fn batch_index(&self) -> u32 {
        self.with_record(|record| record.job.batch_index)
    }

    pub(super) fn prompt(&self, index: usize) -> Option<ReviewPromptStep> {
        self.with_record(|record| record.job.prompts.get(index).cloned())
    }

    pub(super) fn budget_context(&self) -> (usize, u32, u32) {
        self.with_record(|record| {
            (
                effective_budget(record),
                record.job.batch_index,
                record.job.batch_total,
            )
        })
    }

    pub(super) fn batch_plan(&self) -> (usize, usize) {
        self.with_record(|record| {
            (
                record.job.batch_index.saturating_sub(1) as usize,
                record.batches.len(),
            )
        })
    }

    pub(super) fn max_comments(&self) -> usize {
        self.with_record(|record| record.rule.max_comments as usize)
    }

    pub(super) fn comments_len(&self) -> usize {
        self.with_record(|record| record.job.comments.len())
    }

    pub(super) fn summary(&self) -> (PathBuf, ReviewSession) {
        let record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (record.repo_path.clone(), public_session(&record))
    }

    pub(super) fn persist(&self) {
        let (stored, prompts, summary) = {
            let mut record = self
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record.updated_at = now_ms();
            let summary = (record.repo_path.clone(), public_session(&record));
            // Prompt texts live in the journal, not the session file. Move them
            // out while serializing so a long review does not serialize every
            // request (which grows with the whole conversation) just to drop it.
            let prompts = std::mem::take(&mut record.job.prompts);
            let mut stored = to_stored_session(&record);
            record.job.prompts = prompts;
            if let Some(stored) = stored.as_mut() {
                drop_prompts(stored);
            }
            let prompts = record.job.prompts.clone();
            (stored, prompts, summary)
        };
        let ops = {
            let mut journaled = self
                .journaled
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut ops = Vec::new();
            if *journaled != prompts {
                for (index, prompt) in prompts.iter().enumerate() {
                    if journaled.get(index) != Some(prompt) {
                        ops.push(PromptOp::Set {
                            index,
                            prompt: prompt.clone(),
                        });
                    }
                }
                if prompts.len() < journaled.len() {
                    ops.push(PromptOp::Truncate { len: prompts.len() });
                }
                *journaled = prompts.clone();
            }
            ops
        };
        let id = summary.1.id.clone();
        let sessions_dir = self.sessions_dir.clone();
        let summaries = Arc::clone(&self.summaries);
        let prompt_count = prompts.len() as u64;
        let line_count = self.journal_lines.load(Ordering::Relaxed) + ops.len() as u64;
        let rewrite = line_count > (prompt_count.max(1) * 8).max(512);
        let write_all = move || {
            if let Some(stored) = &stored {
                let _ = write(&sessions_dir, stored);
            }
            if rewrite {
                let _ = rewrite_prompt_journal(&sessions_dir, &id, &prompts);
            } else if !ops.is_empty() {
                let _ = append_prompt_ops(&sessions_dir, &id, &ops);
            }
            summaries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(id, summary);
        };
        run_blocking(write_all);
        self.journal_lines.store(
            if rewrite { prompt_count } else { line_count },
            Ordering::Relaxed,
        );
    }

    pub(super) fn token(&self) -> CancellationToken {
        self.cancel
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(super) fn replace_token(&self) -> CancellationToken {
        let token = CancellationToken::new();
        *self
            .cancel
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = token.clone();
        token
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub(super) fn bump_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub(super) fn stop(&self, cancelled: bool) {
        if cancelled {
            self.cancelled.store(true, Ordering::SeqCst);
        } else {
            self.paused.store(true, Ordering::SeqCst);
        }
        self.token().cancel();
    }

    pub(super) fn running(&self) -> bool {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .job
            .state
            == ReviewJobState::Running
    }
}

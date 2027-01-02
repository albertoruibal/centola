use super::*;
use crate::LockExt;

#[derive(Debug)]
pub(super) struct AgentRecord {
    job: AgentJob,
    /// Full tool-call trace with every input and output. The job itself only
    /// carries lean rows so the UI never holds them.
    trace: Vec<ReviewTraceStep>,
    config: AgentRunConfig,
    checkpoint: Option<AgentCheckpoint>,
    prompts: Vec<AgentPromptStep>,
    messages: Vec<ChatMessage>,
    history: Vec<AgentTurn>,
    pending_prompts: VecDeque<AgentPrompt>,
    /// Attempts spent by the current rebase -> fix conflicts -> merge loop.
    merge_attempts: u32,
    /// Prompt-journal cache, shared with review sessions.
    journal: crate::agent::engine::run::JournalCache,
}

/// Shared live state for one agent job. The loop updates it; the manager and
/// UI read it.
#[derive(Debug)]
pub struct AgentHandle {
    pub(super) job_id: String,
    pub(super) repo: PathBuf,
    pub(super) created_at: u64,
    pub(super) sessions_dir: PathBuf,
    pub(super) workspace: AgentWorkspace,
    pub(super) record: Mutex<AgentRecord>,
    pub(super) control: crate::agent::engine::RunControl,
    pub(super) answer: Mutex<Option<oneshot::Sender<AgentAnswer>>>,
    /// Woken whenever a prompt is queued, so an in-flight model request can be
    /// dropped and the loop can add the prompt and continue.
    pub(super) prompt_notify: tokio::sync::Notify,
}

impl AgentHandle {
    pub fn new(
        job: AgentJob,
        config: AgentRunConfig,
        workspace: AgentWorkspace,
        sessions_dir: PathBuf,
    ) -> Self {
        Self {
            job_id: job.id.clone(),
            repo: job_repo(&config),
            created_at: sessions::now_ms(),
            sessions_dir,
            workspace,
            record: Mutex::new(AgentRecord {
                job,
                trace: Vec::new(),
                config,
                checkpoint: None,
                prompts: Vec::new(),
                messages: Vec::new(),
                history: Vec::new(),
                pending_prompts: VecDeque::new(),
                merge_attempts: 0,
                journal: crate::agent::engine::run::JournalCache::default(),
            }),
            control: crate::agent::engine::RunControl::new(),
            answer: Mutex::new(None),
            prompt_notify: tokio::sync::Notify::new(),
        }
    }

    fn lock_record(&self) -> std::sync::MutexGuard<'_, AgentRecord> {
        self.record.lock_or_recover()
    }

    pub(super) fn set_context_window(&self, window: u32) {
        let mut record = self.lock_record();
        match record.job.context_usage.as_mut() {
            Some(usage) => usage.window = window,
            None => record.job.context_usage = Some(git_centola_types::ContextUsage::new(window)),
        }
    }

    pub fn status(&self) -> AgentJob {
        let record = self.lock_record();
        let mut job = record.job.clone();
        job.prompt_count = record.prompts.len() as u32;
        job.history_count = record.history.len() as u32;
        job.trace = crate::agent::engine::run::lean_trace_tail(&record.trace);
        job.context_usage =
            crate::agent::engine::run::refreshed_context_usage(job.context_usage, &record.prompts);
        job
    }

    pub fn checkpoint(&self) -> Option<AgentCheckpoint> {
        self.lock_record().checkpoint.clone()
    }

    pub fn log(&self, index: usize) -> Option<AgentPromptStep> {
        self.lock_record().prompts.get(index).cloned()
    }

    pub fn prompts(&self) -> Vec<AgentPromptStep> {
        self.lock_record().prompts.clone()
    }

    /// Full model log for export, including prompts, the conversation
    /// transcript, and every tool-call input and output kept out of lean status
    /// updates.
    pub(super) fn export(&self) -> AgentLogExport {
        let record = self.lock_record();
        let mut job = record.job.clone();
        job.prompt_count = record.prompts.len() as u32;
        job.history_count = record.history.len() as u32;
        job.trace = crate::agent::engine::run::lean_trace_tail(&record.trace);
        job.context_usage =
            crate::agent::engine::run::refreshed_context_usage(job.context_usage, &record.prompts);
        AgentLogExport {
            job,
            prompts: record.prompts.clone(),
            history: record.history.clone(),
            trace: record.trace.clone(),
            exec_timeout_ms: record.config.exec_timeout_ms,
        }
    }

    /// The full input and output of one tool call, by its position in the
    /// trace.
    pub fn trace_step(&self, index: usize) -> Option<ReviewTraceStep> {
        self.lock_record().trace.get(index).cloned()
    }

    pub(super) fn set_trace(&self, trace: Vec<ReviewTraceStep>) {
        self.lock_record().trace = trace;
    }

    pub fn history(&self) -> Vec<AgentTurn> {
        self.lock_record().history.clone()
    }

    pub fn set_history(&self, history: Vec<AgentTurn>) {
        self.lock_record().history = history;
    }

    pub fn append_user_turn(&self, text: String, step: u32) {
        self.append_user_turn_with_images(text, Vec::new(), step);
    }

    pub fn append_user_turn_with_images(&self, text: String, images: Vec<AgentImage>, step: u32) {
        let mut record = self.lock_record();
        record.history.push(AgentTurn {
            role: AgentTurnRole::User,
            text,
            step,
            at: sessions::now_ms(),
            images,
        });
    }

    pub fn append_assistant_turn(&self, text: String, step: u32) {
        if text.trim().is_empty() {
            return;
        }
        self.push_turn(AgentTurnRole::Assistant, text, step);
    }

    pub fn append_finish_turn(&self, text: String, step: u32) {
        if text.trim().is_empty() {
            return;
        }
        let mut record = self.lock_record();
        if matches!(
            record.history.last(),
            Some(last)
                if last.role == AgentTurnRole::Assistant
                    && last.text.trim() == text.trim()
        ) {
            return;
        }
        record.history.push(AgentTurn {
            role: AgentTurnRole::Assistant,
            text,
            step,
            at: sessions::now_ms(),
            images: Vec::new(),
        });
    }

    pub fn append_question_turn(&self, question: &AgentQuestion, step: u32) {
        let mut text = question.prompt.clone();
        if !question.options.is_empty() {
            text.push_str("\n\nOptions:");
            for option in &question.options {
                text.push_str("\n- ");
                text.push_str(&option.label);
                if let Some(description) = &option.description {
                    text.push_str(": ");
                    text.push_str(description);
                }
            }
        }
        self.push_turn(AgentTurnRole::Question, text, step);
    }

    pub fn append_answer_turn(&self, text: String, step: u32) {
        if text.trim().is_empty() {
            return;
        }
        self.push_turn(AgentTurnRole::Answer, text, step);
    }

    fn push_turn(&self, role: AgentTurnRole, text: String, step: u32) {
        self.lock_record().history.push(AgentTurn {
            role,
            text,
            step,
            at: sessions::now_ms(),
            images: Vec::new(),
        });
    }

    pub fn enqueue_prompt(&self, prompt: AgentPrompt) {
        self.lock_record().pending_prompts.push_back(prompt);
        self.prompt_notify.notify_waiters();
    }

    /// Prefix every queued prompt's text with `prefix`, so a prompt queued for a
    /// resuming session picks up a rebase-conflict note before the loop runs.
    pub fn prepend_pending_prompt(&self, prefix: &str) {
        let mut record = self.lock_record();
        for prompt in &mut record.pending_prompts {
            if prompt.text.is_empty() {
                prompt.text = prefix.to_owned();
            } else {
                prompt.text = format!("{prefix}\n\n{}", prompt.text);
            }
        }
    }

    pub fn drain_prompts(&self) -> Vec<AgentPrompt> {
        let mut record = self.lock_record();
        record.pending_prompts.drain(..).collect()
    }

    pub fn has_pending_prompts(&self) -> bool {
        !self.lock_record().pending_prompts.is_empty()
    }

    pub fn set_mode(&self, mode: AgentTaskMode) {
        {
            let mut record = self.lock_record();
            record.config.mode = mode;
            record.job.mode = mode;
        }
        self.persist();
    }

    pub fn set_merge_on_finish(&self, enabled: bool) {
        {
            let mut record = self.lock_record();
            record.config.merge_on_finish = enabled;
            record.job.merge_on_finish = enabled;
        }
        self.persist();
    }

    pub(super) fn set_merge_in_progress(&self, in_progress: bool) {
        self.lock_record().job.merge_in_progress = in_progress;
    }

    /// Record the host port publishing this job's sandbox VNC server.
    pub(crate) fn set_vnc_port(&self, port: Option<u16>) {
        {
            let mut record = self.lock_record();
            if record.job.vnc_port != port {
                record.job.vnc_port = port;
            } else {
                return;
            }
        }
        self.persist();
    }

    pub(super) fn set_merge_error(&self, message: &str) {
        let mut record = self.lock_record();
        record.job.merge_in_progress = false;
        record.job.error = Some(message.to_owned());
    }

    pub(super) fn merge_attempts(&self) -> u32 {
        self.lock_record().merge_attempts
    }

    pub(super) fn set_merge_attempts(&self, attempts: u32) {
        self.lock_record().merge_attempts = attempts;
    }

    pub(super) fn merge_in_progress(&self) -> bool {
        self.lock_record().job.merge_in_progress
    }

    pub(super) fn merge_on_finish(&self) -> bool {
        self.lock_record().config.merge_on_finish
    }

    /// Mark the job as merged, keep its saved session and conversation, and
    /// record the merge in the chat transcript.
    pub(super) fn mark_merged(&self, commits: Vec<String>) {
        {
            let mut record = self.lock_record();
            let step = record.history.last().map_or(0, |turn| turn.step);
            record.job.merge_in_progress = false;
            record.job.merged = true;
            record.job.resumable = false;
            record.job.error = None;
            record.job.commits = commits.clone();
            record.job.state = AgentJobState::Done { commits };
            record.history.push(AgentTurn {
                role: AgentTurnRole::Assistant,
                text: MERGED_MESSAGE.to_owned(),
                step,
                at: sessions::now_ms(),
                images: Vec::new(),
            });
        }
        self.persist();
    }

    /// Prepare the session for a new prompt after its result was merged: the
    /// scratch worktree starts clean from the new base commit and is no longer
    /// marked as merged.
    pub(super) fn reset_after_merged(&self, base: &str) {
        {
            let mut record = self.lock_record();
            record.config.base_ref = base.to_owned();
            record.job.merged = false;
            record.job.merge_in_progress = false;
            record.job.error = None;
            record.job.commits.clear();
            record.job.diff_bytes = 0;
            record.job.diff_preview.clear();
            if let Some(checkpoint) = record.checkpoint.as_mut() {
                checkpoint.last_commit = None;
            }
            if let AgentJobState::Done { commits } = &mut record.job.state {
                commits.clear();
            }
        }
        self.persist();
    }

    pub fn set_pending_prompts(&self, prompts: Vec<AgentPrompt>) {
        self.lock_record().pending_prompts = prompts.into();
    }

    pub fn messages(&self) -> Vec<ChatMessage> {
        self.lock_record().messages.clone()
    }

    pub fn config(&self) -> AgentRunConfig {
        self.lock_record().config.clone()
    }

    /// Snapshot the whole mutable record so a recreated handle keeps the job,
    /// conversation, checkpoint and prompt journal.
    pub(super) fn snapshot_record(&self) -> AgentRecord {
        let mut record = self.lock_record();
        let prompts = std::mem::take(&mut record.prompts);
        let snapshot = AgentRecord {
            job: record.job.clone(),
            trace: record.trace.clone(),
            config: record.config.clone(),
            checkpoint: record.checkpoint.clone(),
            prompts: prompts.clone(),
            messages: record.messages.clone(),
            history: record.history.clone(),
            pending_prompts: record.pending_prompts.clone(),
            merge_attempts: record.merge_attempts,
            journal: record.journal.clone(),
        };
        record.prompts = prompts;
        snapshot
    }

    pub fn mode(&self) -> AgentTaskMode {
        self.lock_record().config.mode
    }

    pub fn workspace(&self) -> &AgentWorkspace {
        &self.workspace
    }

    /// Ask the run to pause. The job is reported as paused straight away so
    /// status polls stop seeing it as running while the loop unwinds.
    pub fn pause(&self) -> bool {
        let mut record = self.lock_record();
        if !matches!(
            record.job.state,
            AgentJobState::Running | AgentJobState::AwaitingInput { .. }
        ) {
            return false;
        }
        self.control.stop(false);
        // Drop any answer in flight: a paused session re-asks the question from
        // its checkpoint when it resumes.
        self.answer.lock_or_recover().take();
        record.job.resumable = true;
        record.job.error = None;
        let commits = record.job.commits.clone();
        record.job.state = AgentJobState::Paused {
            reason: "paused by user".to_owned(),
            commits,
        };
        drop(record);
        self.persist();
        true
    }

    pub fn is_paused(&self) -> bool {
        self.control.is_paused()
    }

    pub fn cancel(&self) {
        self.control.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.control.is_cancelled()
    }

    pub fn cancel_token(&self) -> CancellationToken {
        self.control.token()
    }

    pub fn reset_for_resume(&self) {
        self.control.reset_for_resume();
        self.answer.lock_or_recover().take();
    }

    /// Deliver an answer to the pending question. Rejects options that are not
    /// in the question and empty/forbidden free text.
    pub fn answer(&self, answer: AgentAnswer) -> bool {
        let pending = self
            .lock_record()
            .checkpoint
            .as_ref()
            .and_then(|checkpoint| checkpoint.pending_question.clone());
        let Some(question) = pending else {
            return false;
        };
        match (&answer.option, &answer.free_text) {
            (Some(option), _) if !question.options.iter().any(|item| item.label == *option) => {
                return false;
            }
            (None, Some(text)) if !question.allow_free_text || text.trim().is_empty() => {
                return false;
            }
            (None, None) => return false,
            _ => {}
        }
        let Some(sender) = self.answer.lock_or_recover().take() else {
            return false;
        };
        sender.send(answer).is_ok()
    }

    pub(super) fn install_answer_channel(&self) -> oneshot::Receiver<AgentAnswer> {
        let (sender, receiver) = oneshot::channel();
        *self.answer.lock_or_recover() = Some(sender);
        receiver
    }

    pub(super) fn set_state(&self, state: AgentJobState) {
        {
            let mut record = self.lock_record();
            match &state {
                AgentJobState::Done { commits } => {
                    record.job.commits = commits.clone();
                    record.job.resumable = false;
                    record.job.error = None;
                }
                AgentJobState::Paused { commits, .. } => {
                    record.job.commits = commits.clone();
                    record.job.resumable = true;
                    record.job.error = None;
                }
                AgentJobState::AwaitingInput { .. } => {
                    record.job.resumable = true;
                    record.job.error = None;
                }
                AgentJobState::Cancelled { commits } => {
                    record.job.commits = commits.clone();
                    record.job.resumable = false;
                    record.job.error = None;
                }
                AgentJobState::Failed { error } => {
                    record.job.resumable = false;
                    record.job.error = Some(error.clone());
                }
                AgentJobState::Running => {}
            }
            record.job.state = state;
        }
        self.persist();
    }

    pub(super) fn set_todos(&self, todos: Vec<AgentTodo>) {
        self.lock_record().job.todos = todos;
    }

    pub(super) fn set_checkpoint(&self, checkpoint: Option<AgentCheckpoint>) {
        self.lock_record().checkpoint = checkpoint;
    }

    pub(super) fn set_messages(&self, messages: Vec<ChatMessage>) {
        self.lock_record().messages = messages;
    }

    pub(super) fn set_artifact(&self, diff: &str) {
        let mut record = self.lock_record();
        record.job.diff_bytes = diff.len() as u64;
        record.job.diff_preview = truncate_head_tail(diff, DIFF_PREVIEW_CHARS);
    }

    /// Update the coder base and all derived commit/diff metadata after the
    /// scratch branch was rebased onto a new commit.
    pub(super) fn apply_rebased(&self, base: &str, commits: &[String], diff: &str) {
        {
            let mut record = self.lock_record();
            record.config.base_ref = base.to_owned();
            if let Some(checkpoint) = record.checkpoint.as_mut() {
                checkpoint.last_commit = commits.last().cloned();
            }
            match &mut record.job.state {
                AgentJobState::Done {
                    commits: state_commits,
                }
                | AgentJobState::Paused {
                    commits: state_commits,
                    ..
                }
                | AgentJobState::Cancelled {
                    commits: state_commits,
                } => *state_commits = commits.to_vec(),
                _ => {}
            }
            record.job.commits = commits.to_vec();
            record.job.diff_bytes = diff.len() as u64;
            record.job.diff_preview = truncate_head_tail(diff, DIFF_PREVIEW_CHARS);
        }
        self.persist();
    }

    pub(super) fn push_prompt(&self, prompt: AgentPromptStep) {
        let mut record = self.lock_record();
        record.job.llm_duration_ms = record
            .job
            .llm_duration_ms
            .saturating_add(prompt.duration_ms);
        record.prompts.push(prompt);
    }

    /// Seed the prompt log from a journal (or from a legacy inline list) after
    /// a restart, so the next persist continues append-only.
    pub(super) fn set_journal(&self, prompts: Vec<AgentPromptStep>, journal_lines: u64) {
        let mut record = self.lock_record();
        record.journal =
            crate::agent::engine::run::JournalCache::new(prompts.clone(), journal_lines);
        record.job.llm_duration_ms = prompts
            .iter()
            .map(|prompt| prompt.duration_ms)
            .fold(0u64, u64::saturating_add);
        record.prompts = prompts;
    }

    pub(super) fn push_trace(&self, trace: ReviewTraceStep) {
        self.lock_record().trace.push(trace);
    }

    pub(super) fn persist(&self) {
        let mut record = self.lock_record();
        // Prompt texts live in the shared journal, not the session file.
        let prompts = std::mem::take(&mut record.prompts);
        let mut content = serde_json::Map::new();
        content.insert("kind".to_owned(), json!("agent"));
        content.insert("state".to_owned(), json!(record.job.state.as_wire()));
        content.insert(
            "job".to_owned(),
            serde_json::to_value(&record.job).unwrap_or_default(),
        );
        content.insert(
            "checkpoint".to_owned(),
            serde_json::to_value(&record.checkpoint).unwrap_or(Value::Null),
        );
        content.insert(
            "config".to_owned(),
            serde_json::to_value(&record.config).unwrap_or_default(),
        );
        content.insert(
            "history".to_owned(),
            serde_json::to_value(&record.history).unwrap_or_default(),
        );
        content.insert(
            "trace".to_owned(),
            serde_json::to_value(&record.trace).unwrap_or_default(),
        );
        content.insert(
            "pendingPrompts".to_owned(),
            serde_json::to_value(&record.pending_prompts).unwrap_or_default(),
        );
        let session = StoredSession {
            id: self.job_id.clone(),
            repo_path: self.repo.clone(),
            created_at: self.created_at,
            updated_at: sessions::now_ms(),
            content,
        };
        let _ = sessions::write(&self.sessions_dir, &session);
        record
            .journal
            .sync(&self.sessions_dir, &self.job_id, &prompts);
        record.prompts = prompts;
    }
}

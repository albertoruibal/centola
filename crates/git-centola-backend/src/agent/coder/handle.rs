use super::*;

#[derive(Debug)]
pub(super) struct AgentRecord {
    job: AgentJob,
    config: AgentRunConfig,
    checkpoint: Option<AgentCheckpoint>,
    prompts: Vec<AgentPromptStep>,
    messages: Vec<ChatMessage>,
    history: Vec<AgentTurn>,
    pending_prompts: VecDeque<String>,
    /// Prompt-journal cache, shared with review sessions.
    journaled: Vec<AgentPromptStep>,
    journal_lines: u64,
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
    pub(super) paused: AtomicBool,
    pub(super) cancelled: AtomicBool,
    pub(super) cancel: Mutex<CancellationToken>,
    pub(super) answer: Mutex<Option<oneshot::Sender<AgentAnswer>>>,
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
                config,
                checkpoint: None,
                prompts: Vec::new(),
                messages: Vec::new(),
                history: Vec::new(),
                pending_prompts: VecDeque::new(),
                journaled: Vec::new(),
                journal_lines: 0,
            }),
            paused: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            cancel: Mutex::new(CancellationToken::new()),
            answer: Mutex::new(None),
        }
    }

    pub fn status(&self) -> AgentJob {
        let record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut job = record.job.clone();
        job.prompt_count = record.prompts.len() as u32;
        job.history_count = record.history.len() as u32;
        job
    }

    pub fn checkpoint(&self) -> Option<AgentCheckpoint> {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .checkpoint
            .clone()
    }

    pub fn log(&self, index: usize) -> Option<AgentPromptStep> {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .prompts
            .get(index)
            .cloned()
    }

    pub fn prompts(&self) -> Vec<AgentPromptStep> {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .prompts
            .clone()
    }

    pub fn history(&self) -> Vec<AgentTurn> {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .history
            .clone()
    }

    pub fn set_history(&self, history: Vec<AgentTurn>) {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .history = history;
    }

    pub fn append_user_turn(&self, text: String, step: u32) {
        let mut record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        record.history.push(AgentTurn {
            role: AgentTurnRole::User,
            text,
            step,
            at: sessions::now_ms(),
        });
    }

    pub fn append_assistant_turn(&self, text: String, step: u32) {
        if text.trim().is_empty() {
            return;
        }
        let mut record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        record.history.push(AgentTurn {
            role: AgentTurnRole::Assistant,
            text,
            step,
            at: sessions::now_ms(),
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
        let mut record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        record.history.push(AgentTurn {
            role: AgentTurnRole::Question,
            text,
            step,
            at: sessions::now_ms(),
        });
    }

    pub fn append_answer_turn(&self, text: String, step: u32) {
        if text.trim().is_empty() {
            return;
        }
        let mut record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        record.history.push(AgentTurn {
            role: AgentTurnRole::Answer,
            text,
            step,
            at: sessions::now_ms(),
        });
    }

    pub fn enqueue_prompt(&self, prompt: String) {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_prompts
            .push_back(prompt);
    }

    pub fn drain_prompts(&self) -> Vec<String> {
        let mut record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        record.pending_prompts.drain(..).collect()
    }

    pub fn has_pending_prompts(&self) -> bool {
        !self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_prompts
            .is_empty()
    }

    pub fn set_mode(&self, mode: AgentTaskMode) {
        {
            let mut record = self
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record.config.mode = mode;
            record.job.mode = mode;
        }
        self.persist();
    }

    pub fn set_pending_prompts(&self, prompts: Vec<String>) {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_prompts = prompts.into();
    }

    pub fn messages(&self) -> Vec<ChatMessage> {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .messages
            .clone()
    }

    pub fn config(&self) -> AgentRunConfig {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .config
            .clone()
    }

    pub fn workspace(&self) -> &AgentWorkspace {
        &self.workspace
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.cancel
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn cancel_token(&self) -> CancellationToken {
        self.cancel
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn reset_for_resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        self.cancelled.store(false, Ordering::SeqCst);
        *self
            .cancel
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = CancellationToken::new();
        self.answer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
    }

    /// Deliver an answer to the pending question. Rejects options that are not
    /// in the question and empty/forbidden free text.
    pub fn answer(&self, answer: AgentAnswer) -> bool {
        let pending = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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
        let Some(sender) = self
            .answer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        else {
            return false;
        };
        sender.send(answer).is_ok()
    }

    pub(super) fn install_answer_channel(&self) -> oneshot::Receiver<AgentAnswer> {
        let (sender, receiver) = oneshot::channel();
        *self
            .answer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(sender);
        receiver
    }

    pub(super) fn set_state(&self, state: AgentJobState) {
        {
            let mut record = self
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match &state {
                AgentJobState::Done { summary, commits } => {
                    record.job.commits = commits.clone();
                    record.job.summary = Some(summary.clone());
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
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .job
            .todos = todos;
    }

    pub(super) fn set_checkpoint(&self, checkpoint: Option<AgentCheckpoint>) {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .checkpoint = checkpoint;
    }

    pub(super) fn set_messages(&self, messages: Vec<ChatMessage>) {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .messages = messages;
    }

    pub(super) fn set_artifact(&self, diff: &str) {
        let mut record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        record.job.diff_bytes = diff.len() as u64;
        record.job.diff_preview = truncate_head_tail(diff, DIFF_PREVIEW_CHARS);
    }

    pub(super) fn push_prompt(&self, prompt: AgentPromptStep) {
        let mut record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        record.job.llm_duration_ms = record
            .job
            .llm_duration_ms
            .saturating_add(prompt.duration_ms);
        record.prompts.push(prompt);
    }

    /// Seed the prompt log from a journal (or from a legacy inline list) after
    /// a restart, so the next persist continues append-only.
    pub(super) fn set_journal(&self, prompts: Vec<AgentPromptStep>, journal_lines: u64) {
        let mut record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        record.journaled = prompts.clone();
        record.journal_lines = journal_lines;
        record.job.llm_duration_ms = prompts
            .iter()
            .map(|prompt| prompt.duration_ms)
            .fold(0u64, u64::saturating_add);
        record.prompts = prompts;
    }

    pub(super) fn push_trace(&self, trace: ReviewTraceStep) {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .job
            .trace
            .push(trace);
    }

    pub(super) fn persist(&self) {
        let mut record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
        let mut journaled = std::mem::take(&mut record.journaled);
        let mut journal_lines = record.journal_lines;
        crate::agent::model_log::sync_prompt_journal(
            &self.sessions_dir,
            &self.job_id,
            &prompts,
            &mut journaled,
            &mut journal_lines,
        );
        record.journaled = journaled;
        record.journal_lines = journal_lines;
        record.prompts = prompts;
    }
}

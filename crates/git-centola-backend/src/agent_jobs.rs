use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use git_centola_types::{
    AgentAnswer, AgentJob, AgentJobState, AgentPromptStep, AgentQuestion, AgentTaskMode, AgentTodo,
    StoredSession,
};

use crate::agent_docker::DockerSandbox;
use crate::agent_tools::{AgentToolContext, AgentToolOutcome, AskUserRequest, tool_definitions};
use crate::agent_workspace::AgentWorkspace;
use crate::ai::{ChatError, chat_completion};
use crate::config::StoredProvider;
use crate::engine::loop_utils::{
    MAX_REPEAT_PERIOD, MAX_REPEAT_ROUNDS, MAX_SIGNATURE_OCCURRENCES, call_key, prune_messages,
    repeats_cycle, round_signature, signature_occurrences, to_wire,
};
use crate::error::BackendError;
use crate::review_tools::{ChatMessage, estimate_tokens, truncate_head_tail};
use crate::sessions;

const CHECKPOINT_VERSION: u32 = 1;
const DIFF_PREVIEW_CHARS: usize = 4_000;
const ROUND_LIMIT_NUDGE: &str = "The run reached its round or time limit. Exploration is over: only finish is executable now. Call finish with a summary of what changed, which checks ran, and any remaining risk.";
const TEXT_NUDGE: &str =
    "Continue by calling a tool (or finish when the task is complete). Do not answer in prose.";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCheckpoint {
    pub version: u32,
    pub step: usize,
    pub messages: Vec<ChatMessage>,
    pub llm_ms: u64,
    pub questions_asked: u32,
    pub capped_rounds: u32,
    pub pending_question: Option<AgentQuestion>,
    pub todos: Vec<AgentTodo>,
    pub last_commit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentLimits {
    pub max_rounds: u32,
    pub max_llm_ms: u64,
    pub max_capped_rounds: u32,
    pub max_empty_searches: u32,
    pub max_typo_reads: u32,
    pub max_questions: u32,
}

impl Default for AgentLimits {
    fn default() -> Self {
        Self {
            max_rounds: 40,
            max_llm_ms: 15 * 60 * 1000,
            max_capped_rounds: 3,
            max_empty_searches: 8,
            max_typo_reads: 4,
            max_questions: 12,
        }
    }
}

/// Everything frozen at job start (settings changes mid-run must not mutate an
/// in-flight run).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRunConfig {
    pub job_id: String,
    pub repo: PathBuf,
    pub base_ref: String,
    pub mode: AgentTaskMode,
    pub task: String,
    pub worktree_root: Option<PathBuf>,
    pub docker_image: String,
    pub network_allowed: bool,
    pub mount_git: bool,
    pub use_docker: bool,
    pub exec_timeout_ms: u64,
    pub tool_result_chars: usize,
    pub test_command: Option<String>,
    pub question_timeout_ms: u64,
    pub provider_id: Option<String>,
    pub limits: AgentLimits,
}

impl AgentRunConfig {
    fn worktree_git_dir(&self) -> PathBuf {
        self.repo.join(".git")
    }
}

pub struct AgentDeps {
    pub config: AgentRunConfig,
    pub provider: StoredProvider,
    pub api_key: String,
    pub workspace: AgentWorkspace,
    pub sandbox: Option<DockerSandbox>,
    pub checkpoint: Option<AgentCheckpoint>,
    pub handle: Arc<AgentHandle>,
}

#[derive(Debug)]
struct AgentRecord {
    job: AgentJob,
    config: AgentRunConfig,
    checkpoint: Option<AgentCheckpoint>,
    prompts: Vec<AgentPromptStep>,
    messages: Vec<ChatMessage>,
}

/// Shared live state for one agent job. The loop updates it; the manager and
/// UI read it.
#[derive(Debug)]
pub struct AgentHandle {
    job_id: String,
    repo: PathBuf,
    created_at: u64,
    sessions_dir: PathBuf,
    workspace: AgentWorkspace,
    record: Mutex<AgentRecord>,
    paused: AtomicBool,
    cancelled: AtomicBool,
    cancel: Mutex<CancellationToken>,
    answer: Mutex<Option<oneshot::Sender<AgentAnswer>>>,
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

    fn install_answer_channel(&self) -> oneshot::Receiver<AgentAnswer> {
        let (sender, receiver) = oneshot::channel();
        *self
            .answer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(sender);
        receiver
    }

    fn set_state(&self, state: AgentJobState) {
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

    fn set_todos(&self, todos: Vec<AgentTodo>) {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .job
            .todos = todos;
    }

    fn set_checkpoint(&self, checkpoint: Option<AgentCheckpoint>) {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .checkpoint = checkpoint;
    }

    fn set_messages(&self, messages: Vec<ChatMessage>) {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .messages = messages;
    }

    fn set_artifact(&self, diff: &str) {
        let mut record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        record.job.diff_bytes = diff.len() as u64;
        record.job.diff_preview = truncate_head_tail(diff, DIFF_PREVIEW_CHARS);
    }

    fn push_prompt(&self, prompt: AgentPromptStep) {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .prompts
            .push(prompt);
    }

    fn persist(&self) {
        let record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
            "prompts".to_owned(),
            serde_json::to_value(&record.prompts).unwrap_or_default(),
        );
        let session = StoredSession {
            id: self.job_id.clone(),
            repo_path: self.repo.clone(),
            created_at: self.created_at,
            updated_at: sessions::now_ms(),
            content,
        };
        let _ = sessions::write(&self.sessions_dir, &session);
    }
}

fn job_repo(config: &AgentRunConfig) -> PathBuf {
    config.repo.clone()
}

/// Public entry point: run one agent loop and stop its sandbox when done.
pub async fn run_agent_job(deps: AgentDeps) -> AgentJobState {
    let AgentDeps {
        config,
        provider,
        api_key,
        workspace,
        sandbox,
        checkpoint,
        handle,
    } = deps;
    let state = run_agent_loop(
        &handle,
        &workspace,
        sandbox.as_ref(),
        &config,
        &provider,
        &api_key,
        checkpoint,
    )
    .await;
    if let Some(sandbox) = sandbox {
        sandbox.stop();
    }
    state
}

async fn run_agent_loop(
    handle: &AgentHandle,
    workspace: &AgentWorkspace,
    sandbox: Option<&DockerSandbox>,
    config: &AgentRunConfig,
    provider: &StoredProvider,
    api_key: &str,
    checkpoint: Option<AgentCheckpoint>,
) -> AgentJobState {
    let limits = &config.limits;
    let mut messages = checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.messages.clone())
        .unwrap_or_else(|| fresh_messages(config));
    let mut step = checkpoint.as_ref().map_or(0, |checkpoint| checkpoint.step);
    let mut llm_ms = checkpoint
        .as_ref()
        .map_or(0, |checkpoint| checkpoint.llm_ms);
    let mut questions_asked = checkpoint
        .as_ref()
        .map_or(0, |checkpoint| checkpoint.questions_asked);
    let mut capped_rounds = checkpoint
        .as_ref()
        .map_or(0, |checkpoint| checkpoint.capped_rounds);
    let mut todos = checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.todos.clone())
        .unwrap_or_default();
    let mut last_commit = checkpoint
        .as_ref()
        .and_then(|checkpoint| checkpoint.last_commit.clone());
    let mut pending_question = checkpoint
        .as_ref()
        .and_then(|checkpoint| checkpoint.pending_question.clone());

    handle.set_state(AgentJobState::Running);
    handle.set_todos(todos.clone());

    // A resumed run re-asks the question that was pending when it paused.
    if let Some(question) = pending_question.clone() {
        handle.set_checkpoint(Some(make_checkpoint(
            step,
            &messages,
            llm_ms,
            questions_asked,
            capped_rounds,
            Some(question.clone()),
            &todos,
            last_commit.clone(),
        )));
        match ask_question(handle, &question, config.question_timeout_ms).await {
            ParkOutcome::Answered(text) => {
                messages.push(tool_message(question.tool_call_id.clone(), text));
                pending_question = None;
                handle.set_state(AgentJobState::Running);
            }
            ParkOutcome::Paused | ParkOutcome::TimedOut => {
                return paused_state(handle, workspace, "paused while waiting for an answer").await;
            }
            ParkOutcome::Cancelled => {
                return cancelled_state(handle, workspace).await;
            }
        }
    }

    let mut recent_signatures: VecDeque<String> = VecDeque::new();
    let mut seen_calls: HashSet<String> = HashSet::new();
    let mut empty_searches = 0usize;
    let mut typo_reads = 0usize;
    let mut nudges = 0u32;
    let mut last_round_limit_nudge = false;
    let cancel = handle.cancel_token();

    loop {
        if handle.is_cancelled() {
            return cancelled_state(handle, workspace).await;
        }
        if handle.is_paused() {
            return paused_state(handle, workspace, "paused by user").await;
        }

        let limit_ask = step as u32 >= limits.max_rounds || llm_ms >= limits.max_llm_ms;
        if limit_ask && capped_rounds >= limits.max_capped_rounds {
            return paused_state(handle, workspace, "round limit reached").await;
        }
        if limit_ask
            && !last_round_limit_nudge
            && messages.last().map(|message| message.content.as_str()) != Some(ROUND_LIMIT_NUDGE)
        {
            messages.push(user_message(ROUND_LIMIT_NUDGE));
            last_round_limit_nudge = true;
        }

        step += 1;
        let budget = message_budget(provider);
        if !prune_messages(&mut messages, budget) {
            return failed_state(
                handle,
                "agent prompt is too large for the model context; raise Context or use a smaller task",
            );
        }
        handle.set_checkpoint(Some(make_checkpoint(
            step,
            &messages,
            llm_ms,
            questions_asked,
            capped_rounds,
            pending_question.clone(),
            &todos,
            last_commit.clone(),
        )));
        handle.persist();

        let request = build_request(provider, &messages, limit_ask);
        let prompt_text = serde_json::to_string(&request).unwrap_or_default();
        let started = Instant::now();
        let result = chat_completion(
            provider,
            api_key,
            &request,
            &cancel,
            &mut |_| {},
            &mut |_| {},
        )
        .await;
        let duration_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        llm_ms = llm_ms.saturating_add(duration_ms);

        let result = match result {
            Ok(result) => result,
            Err(ChatError::Backend(BackendError::Cancelled)) => {
                return cancelled_state(handle, workspace).await;
            }
            Err(error) => return failed_state(handle, &chat_error(error)),
        };
        handle.push_prompt(AgentPromptStep {
            batch_index: 0,
            step: step as u32,
            text: prompt_text.clone(),
            chars: prompt_text.chars().count() as u32,
            truncated: false,
            duration_ms,
            prompt_tokens: result.usage.as_ref().map(|usage| usage.prompt_tokens),
            completion_tokens: result.usage.as_ref().map(|usage| usage.completion_tokens),
            usage_estimated: false,
            nudges,
            segments: Vec::new(),
        });

        if result.tool_calls.is_empty() {
            messages.push(assistant_message(result.content.clone(), Vec::new()));
            set_messages(handle, &messages);
            if limit_ask {
                capped_rounds = capped_rounds.saturating_add(1);
                if capped_rounds >= limits.max_capped_rounds {
                    return paused_state(handle, workspace, "round limit reached").await;
                }
            }
            nudges = nudges.saturating_add(1);
            if nudges > 2 {
                return paused_state(handle, workspace, "the model stopped calling tools").await;
            }
            messages.push(user_message(TEXT_NUDGE));
            set_checkpoint(
                handle,
                step,
                &messages,
                llm_ms,
                questions_asked,
                capped_rounds,
                pending_question.clone(),
                &todos,
                last_commit.clone(),
            );
            continue;
        }

        messages.push(assistant_message(
            result.content.clone(),
            result.tool_calls.clone(),
        ));

        let mut finish_summary: Option<String> = None;
        let calls = result.tool_calls.clone();
        for (index, call) in calls.iter().enumerate() {
            let duplicate = !seen_calls.insert(call_key(call));
            let text = if limit_ask && call.name != "finish" {
                "(round limit: only finish is executable — call finish with a summary of the work.)"
                    .to_owned()
            } else if call.name == "search_code"
                && (empty_searches as u32) >= limits.max_empty_searches
            {
                "(search budget: too many searches returned no matches; use what you have or call finish.)"
                    .to_owned()
            } else if call.name == "read_file" && (typo_reads as u32) >= limits.max_typo_reads {
                "(read budget: too many failed reads; run list_files to find the exact path or call finish.)"
                    .to_owned()
            } else {
                let context = AgentToolContext {
                    workspace,
                    sandbox,
                    exec_timeout_ms: config.exec_timeout_ms,
                    tool_result_chars: config.tool_result_chars,
                };
                match crate::agent_tools::execute(&context, call, &cancel).await {
                    Ok(AgentToolOutcome::Result(text)) => {
                        if call.name == "search_code" && text.starts_with("(no matches for ") {
                            empty_searches = empty_searches.saturating_add(1);
                        }
                        if call.name == "read_file"
                            && (text.starts_with("error") || text.starts_with("fatal"))
                        {
                            typo_reads = typo_reads.saturating_add(1);
                        }
                        if call.name == "scratch_commit"
                            && let Some(sha) = text.strip_prefix("committed ")
                        {
                            last_commit = Some(sha.trim().to_owned());
                        }
                        text
                    }
                    Ok(AgentToolOutcome::Finish { summary }) => {
                        finish_summary = Some(summary);
                        break;
                    }
                    Ok(AgentToolOutcome::UpdateTodos(items)) => {
                        todos = items;
                        handle.set_todos(todos.clone());
                        format!("updated {} items", todos.len())
                    }
                    Ok(AgentToolOutcome::AskUser(request)) => {
                        if questions_asked >= limits.max_questions {
                            "(question budget exhausted; decide with the information you have and call finish.)"
                                .to_owned()
                        } else {
                            questions_asked = questions_asked.saturating_add(1);
                            let question = make_question(call, request, questions_asked);
                            handle.set_checkpoint(Some(make_checkpoint(
                                step,
                                &messages,
                                llm_ms,
                                questions_asked,
                                capped_rounds,
                                Some(question.clone()),
                                &todos,
                                last_commit.clone(),
                            )));
                            // Give every remaining tool call a result so the
                            // wire history stays valid while parked.
                            for remaining in &calls[index + 1..] {
                                messages.push(tool_message(
                                    remaining.id.clone(),
                                    "(not executed: the run is waiting for the user's answer.)"
                                        .to_owned(),
                                ));
                            }
                            match ask_question(handle, &question, config.question_timeout_ms).await
                            {
                                ParkOutcome::Answered(text) => {
                                    messages.push(tool_message(call.id.clone(), text));
                                    pending_question = None;
                                    handle.set_state(AgentJobState::Running);
                                    break;
                                }
                                ParkOutcome::Paused | ParkOutcome::TimedOut => {
                                    return paused_state(
                                        handle,
                                        workspace,
                                        "paused while waiting for an answer",
                                    )
                                    .await;
                                }
                                ParkOutcome::Cancelled => {
                                    return cancelled_state(handle, workspace).await;
                                }
                            }
                        }
                    }
                    Err(BackendError::Cancelled) => {
                        return cancelled_state(handle, workspace).await;
                    }
                    Err(error) => format!("error: {error}"),
                }
            };

            let text = if duplicate {
                format!(
                    "{text}\n(hint: this exact tool call already ran. Do not repeat it; use the earlier result or call finish.)"
                )
            } else {
                text
            };
            messages.push(tool_message(call.id.clone(), text));
        }

        set_messages(handle, &messages);

        if let Some(summary) = finish_summary {
            return finish_state(handle, workspace, &summary).await;
        }
        if limit_ask {
            capped_rounds = capped_rounds.saturating_add(1);
            if capped_rounds >= limits.max_capped_rounds {
                return paused_state(handle, workspace, "round limit reached").await;
            }
        }

        set_checkpoint(
            handle,
            step,
            &messages,
            llm_ms,
            questions_asked,
            capped_rounds,
            pending_question.clone(),
            &todos,
            last_commit.clone(),
        );

        recent_signatures.push_back(round_signature(&calls));
        while recent_signatures.len() > MAX_REPEAT_PERIOD * (MAX_REPEAT_ROUNDS + 1) {
            recent_signatures.pop_front();
        }
        if repeats_cycle(&recent_signatures)
            || signature_occurrences(&recent_signatures) > MAX_SIGNATURE_OCCURRENCES
        {
            return paused_state(handle, workspace, "loop detected: repeated tool calls").await;
        }
    }
}

fn fresh_messages(config: &AgentRunConfig) -> Vec<ChatMessage> {
    vec![
        ChatMessage {
            role: "system".to_owned(),
            content: system_prompt(config),
            tool_call_id: None,
            tool_calls: Vec::new(),
        },
        ChatMessage {
            role: "user".to_owned(),
            content: config.task.clone(),
            tool_call_id: None,
            tool_calls: Vec::new(),
        },
    ]
}

fn system_prompt(config: &AgentRunConfig) -> String {
    let mode = match config.mode {
        AgentTaskMode::Fix => {
            "Fix mode: diagnose the defect, make the smallest faithful repair, run the relevant check, and commit."
        }
        AgentTaskMode::Feature => {
            "Feature mode: follow existing repo patterns, keep a todo_write plan, add or update tests, run the test command, and commit in logical steps."
        }
        AgentTaskMode::Tests => {
            "Tests mode: add or repair tests; prove them red/green where practical."
        }
        AgentTaskMode::Refactor => {
            "Refactor mode: preserve behavior, then run the existing test suite."
        }
    };
    let test = config
        .test_command
        .as_deref()
        .filter(|command| !command.trim().is_empty())
        .map(|command| {
            format!(
                "The project's test command is `{command}`; run it through bash when relevant. "
            )
        })
        .unwrap_or_default();
    format!(
        "You are Centola's coding agent. Work only inside the scratch worktree. \
         Use the structured tools to read, search, write, edit, and commit. \
         bash runs inside a container where only /workspace (the repo) and /tmp exist; \
         git is unavailable by default (if this run enabled it, git is read-only — use scratch_commit, not git commit); \
         network is disabled unless the session enabled it. Do not install anything unless asked. \
         {mode} {test}\
         When the task is complete, call finish with a summary of what changed, which checks you ran and their result, and any remaining risk."
    )
}

fn build_request(provider: &StoredProvider, messages: &[ChatMessage], limit_ask: bool) -> Value {
    let mut request = json!({
        "model": provider.model,
        "messages": messages.iter().map(to_wire).collect::<Vec<_>>(),
        "tools": native_tools(),
        "tool_choice": if limit_ask { "required" } else { "auto" },
    });
    if provider.max_tokens > 0 {
        request["max_tokens"] = json!(provider.max_tokens);
    }
    request
}

fn native_tools() -> Vec<Value> {
    tool_definitions()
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

fn message_budget(provider: &StoredProvider) -> usize {
    let tools = serde_json::to_string(&native_tools()).unwrap_or_default();
    let reserve = estimate_tokens(&tools).saturating_add(1024);
    (provider.context_window as usize)
        .saturating_sub(reserve)
        .max(1024)
}

fn chat_error(error: ChatError) -> String {
    match error {
        ChatError::Backend(error) => error.to_string(),
        ChatError::ContextOverflow { message, .. } => message,
    }
}

fn assistant_message(
    content: String,
    tool_calls: Vec<crate::review_tools::ToolCall>,
) -> ChatMessage {
    ChatMessage {
        role: "assistant".to_owned(),
        content,
        tool_call_id: None,
        tool_calls,
    }
}

fn user_message(content: &str) -> ChatMessage {
    ChatMessage {
        role: "user".to_owned(),
        content: content.to_owned(),
        tool_call_id: None,
        tool_calls: Vec::new(),
    }
}

fn tool_message(tool_call_id: String, content: String) -> ChatMessage {
    ChatMessage {
        role: "tool".to_owned(),
        content,
        tool_call_id: Some(tool_call_id),
        tool_calls: Vec::new(),
    }
}

fn make_question(
    call: &crate::review_tools::ToolCall,
    request: AskUserRequest,
    questions_asked: u32,
) -> AgentQuestion {
    AgentQuestion {
        id: format!("q{questions_asked}"),
        tool_call_id: call.id.clone(),
        prompt: request.prompt,
        options: request.options,
        allow_free_text: request.allow_free_text,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_checkpoint(
    step: usize,
    messages: &[ChatMessage],
    llm_ms: u64,
    questions_asked: u32,
    capped_rounds: u32,
    pending_question: Option<AgentQuestion>,
    todos: &[AgentTodo],
    last_commit: Option<String>,
) -> AgentCheckpoint {
    AgentCheckpoint {
        version: CHECKPOINT_VERSION,
        step,
        messages: messages.to_vec(),
        llm_ms,
        questions_asked,
        capped_rounds,
        pending_question,
        todos: todos.to_vec(),
        last_commit,
    }
}

#[allow(clippy::too_many_arguments)]
fn set_checkpoint(
    handle: &AgentHandle,
    step: usize,
    messages: &[ChatMessage],
    llm_ms: u64,
    questions_asked: u32,
    capped_rounds: u32,
    pending_question: Option<AgentQuestion>,
    todos: &[AgentTodo],
    last_commit: Option<String>,
) {
    handle.set_checkpoint(Some(make_checkpoint(
        step,
        messages,
        llm_ms,
        questions_asked,
        capped_rounds,
        pending_question,
        todos,
        last_commit,
    )));
    handle.persist();
}

fn set_messages(handle: &AgentHandle, messages: &[ChatMessage]) {
    handle.set_messages(messages.to_vec());
}

enum ParkOutcome {
    Answered(String),
    Paused,
    TimedOut,
    Cancelled,
}

async fn ask_question(
    handle: &AgentHandle,
    question: &AgentQuestion,
    timeout_ms: u64,
) -> ParkOutcome {
    // Install the channel before publishing AwaitingInput so an answer can
    // never race the sender installation.
    let receiver = handle.install_answer_channel();
    handle.set_state(AgentJobState::AwaitingInput {
        question: question.clone(),
    });

    let cancel = handle.cancel_token();
    let outcome = tokio::select! {
        answer = receiver => match answer {
            Ok(answer) => ParkOutcome::Answered(answer_text(answer)),
            Err(_) => ParkOutcome::Paused,
        },
        _ = wait_paused(handle) => ParkOutcome::Paused,
        _ = cancel.cancelled() => ParkOutcome::Cancelled,
        _ = sleep_optional(timeout_ms) => ParkOutcome::TimedOut,
    };
    if matches!(outcome, ParkOutcome::Answered(_)) {
        handle.set_state(AgentJobState::Running);
    }
    outcome
}

fn answer_text(answer: AgentAnswer) -> String {
    match answer.option {
        Some(label) => format!("selected: {label}"),
        None => answer.free_text.unwrap_or_default(),
    }
}

async fn wait_paused(handle: &AgentHandle) {
    loop {
        if handle.is_paused() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn sleep_optional(ms: u64) {
    if ms == 0 {
        std::future::pending::<()>().await;
    } else {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }
}

async fn snapshot_artifact(workspace: &AgentWorkspace, message: &str) -> (Vec<String>, String) {
    let _ = workspace.snapshot(message).await;
    let commits = workspace.commits().await.unwrap_or_default();
    let diff = workspace.diff().await.unwrap_or_default();
    (commits, diff)
}

async fn finish_state(
    handle: &AgentHandle,
    workspace: &AgentWorkspace,
    summary: &str,
) -> AgentJobState {
    let (commits, diff) = snapshot_artifact(workspace, "centola agent: final snapshot").await;
    handle.set_artifact(&diff);
    let state = AgentJobState::Done {
        summary: summary.to_owned(),
        commits,
    };
    handle.set_state(state.clone());
    state
}

async fn paused_state(
    handle: &AgentHandle,
    workspace: &AgentWorkspace,
    reason: &str,
) -> AgentJobState {
    let (commits, diff) = snapshot_artifact(workspace, "centola agent: paused snapshot").await;
    handle.set_artifact(&diff);
    let state = AgentJobState::Paused {
        reason: reason.to_owned(),
        commits,
    };
    handle.set_state(state.clone());
    state
}

async fn cancelled_state(handle: &AgentHandle, workspace: &AgentWorkspace) -> AgentJobState {
    let (commits, diff) = snapshot_artifact(workspace, "centola agent: cancelled snapshot").await;
    handle.set_artifact(&diff);
    handle.set_checkpoint(None);
    let state = AgentJobState::Cancelled { commits };
    handle.set_state(state.clone());
    state
}

fn failed_state(handle: &AgentHandle, error: &str) -> AgentJobState {
    handle.set_checkpoint(None);
    let state = AgentJobState::Failed {
        error: error.to_owned(),
    };
    handle.set_state(state.clone());
    state
}

/// In-memory job registry beside `ReviewManager`. Persistence/resume after a
/// backend restart is wired through `sessions.rs` in the next step.
#[derive(Debug, Default)]
pub struct AgentManager {
    sessions_dir: PathBuf,
    handles: Mutex<HashMap<String, Arc<AgentHandle>>>,
}

impl AgentManager {
    pub fn new(sessions_dir: PathBuf) -> Self {
        Self {
            sessions_dir,
            handles: Mutex::new(HashMap::new()),
        }
    }

    /// Reload persisted agent sessions after a backend restart. Sessions left
    /// `running`/`awaiting_input` become resumable `Paused` jobs with their
    /// checkpoints intact.
    pub fn restore(&self) -> Result<(), BackendError> {
        sessions::mark_interrupted(&self.sessions_dir);
        let Ok(entries) = std::fs::read_dir(&self.sessions_dir) else {
            return Ok(());
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(id) = name.strip_suffix(".json") else {
                continue;
            };
            let Some(session) = sessions::read(&self.sessions_dir, id) else {
                continue;
            };
            if session.content.get("kind").and_then(Value::as_str) != Some("agent") {
                continue;
            }
            let Some(config) = session
                .content
                .get("config")
                .and_then(|value| serde_json::from_value::<AgentRunConfig>(value.clone()).ok())
            else {
                continue;
            };
            let Some(mut job) = session
                .content
                .get("job")
                .and_then(|value| serde_json::from_value::<AgentJob>(value.clone()).ok())
            else {
                continue;
            };
            let checkpoint = session
                .content
                .get("checkpoint")
                .and_then(|value| serde_json::from_value::<AgentCheckpoint>(value.clone()).ok());
            let prompts = session
                .content
                .get("prompts")
                .and_then(|value| {
                    serde_json::from_value::<Vec<AgentPromptStep>>(value.clone()).ok()
                })
                .unwrap_or_default();
            if matches!(
                &job.state,
                AgentJobState::Running | AgentJobState::AwaitingInput { .. }
            ) {
                job.state = AgentJobState::Paused {
                    reason: "interrupted; resume to continue".to_owned(),
                    commits: job.commits.clone(),
                };
                job.resumable = true;
            }
            let root = crate::agent_workspace::worktree_root_for(
                &config.job_id,
                config.worktree_root.as_deref(),
            );
            let workspace = AgentWorkspace {
                root,
                repo: config.repo.clone(),
                base_ref: config.base_ref.clone(),
                branch: format!("centola/agent-{}", config.job_id),
                run_id: config.job_id.clone(),
            };
            let handle =
                AgentHandle::new(job, config.clone(), workspace, self.sessions_dir.clone());
            if let Some(checkpoint) = checkpoint {
                handle.set_checkpoint(Some(checkpoint));
            }
            for prompt in prompts {
                handle.push_prompt(prompt);
            }
            handle.persist();
            self.handles
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(config.job_id.clone(), Arc::new(handle));
        }
        Ok(())
    }

    pub async fn start(
        &self,
        mut config: AgentRunConfig,
        provider: StoredProvider,
        api_key: String,
    ) -> Result<AgentJob, BackendError> {
        let workspace = AgentWorkspace::provision(
            &config.repo,
            &config.base_ref,
            &config.job_id,
            config.worktree_root.as_deref(),
        )
        .await?;
        // Freeze the resolved base commit, not a moving ref.
        config.base_ref = workspace.base_ref.clone();
        let sandbox = if config.use_docker {
            match DockerSandbox::start(
                &config.job_id,
                &workspace.root,
                &config.worktree_git_dir(),
                &config.docker_image,
                config.mount_git,
                config.network_allowed,
            )
            .await
            {
                Ok(sandbox) => Some(sandbox),
                Err(error) => {
                    let _ = workspace.clone().discard().await;
                    return Err(error);
                }
            }
        } else {
            None
        };
        let job = AgentJob {
            id: config.job_id.clone(),
            mode: config.mode,
            state: AgentJobState::Running,
            todos: Vec::new(),
            commits: Vec::new(),
            resumable: false,
            prompt_count: 0,
            summary: None,
            diff_bytes: 0,
            diff_preview: String::new(),
            error: None,
        };
        let handle = Arc::new(AgentHandle::new(
            job.clone(),
            config,
            workspace,
            self.sessions_dir.clone(),
        ));
        handle.persist();
        self.handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(job.id.clone(), handle.clone());
        spawn_agent(handle, provider, api_key, sandbox, None);
        Ok(job)
    }

    pub async fn resume(
        &self,
        id: &str,
        provider: StoredProvider,
        api_key: String,
    ) -> Result<AgentJob, BackendError> {
        let handle = self
            .handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(id)
            .cloned()
            .ok_or_else(|| BackendError::InvalidInput(format!("unknown agent job {id}")))?;
        let checkpoint = handle.checkpoint().ok_or_else(|| {
            BackendError::InvalidInput("no resumable checkpoint for this agent job".to_owned())
        })?;
        let status = handle.status();
        if matches!(
            status.state,
            AgentJobState::Done { .. }
                | AgentJobState::Failed { .. }
                | AgentJobState::Cancelled { .. }
        ) {
            return Err(BackendError::InvalidInput(
                "this agent job is not resumable; start a new run".to_owned(),
            ));
        }
        if !handle.workspace().root.is_dir() {
            return Err(BackendError::InvalidInput(
                "the agent worktree is missing; start a new run".to_owned(),
            ));
        }
        let config = handle.config();
        let sandbox = if config.use_docker {
            Some(
                DockerSandbox::start(
                    &config.job_id,
                    &handle.workspace().root,
                    &config.worktree_git_dir(),
                    &config.docker_image,
                    config.mount_git,
                    config.network_allowed,
                )
                .await?,
            )
        } else {
            None
        };
        handle.reset_for_resume();
        spawn_agent(handle.clone(), provider, api_key, sandbox, Some(checkpoint));
        Ok(handle.status())
    }

    pub fn status(&self, id: &str) -> Option<AgentJob> {
        self.handle(id).map(|handle| handle.status())
    }

    pub fn log(&self, id: &str, index: usize) -> Option<AgentPromptStep> {
        self.handle(id).and_then(|handle| handle.log(index))
    }

    pub fn pause(&self, id: &str) -> bool {
        self.handle(id)
            .map(|handle| {
                handle.pause();
                true
            })
            .unwrap_or(false)
    }

    pub fn cancel(&self, id: &str) -> bool {
        self.handle(id)
            .map(|handle| {
                handle.cancel();
                true
            })
            .unwrap_or(false)
    }

    pub fn answer(&self, id: &str, answer: AgentAnswer) -> bool {
        self.handle(id)
            .map(|handle| handle.answer(answer))
            .unwrap_or(false)
    }

    pub async fn diff(&self, id: &str) -> Result<String, BackendError> {
        let handle = self
            .handle(id)
            .ok_or_else(|| BackendError::InvalidInput(format!("unknown agent job {id}")))?;
        handle.workspace().diff().await
    }

    pub async fn discard(&self, id: &str) -> Result<(), BackendError> {
        let handle = self
            .handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(id);
        let Some(handle) = handle else {
            return Err(BackendError::InvalidInput(format!(
                "unknown agent job {id}"
            )));
        };
        handle.workspace().clone().discard().await
    }

    pub fn ids(&self) -> Vec<String> {
        self.handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect()
    }

    pub fn repo_of(&self, id: &str) -> Option<PathBuf> {
        self.handle(id).map(|handle| handle.repo.clone())
    }

    pub fn provider_id(&self, id: &str) -> Option<String> {
        self.handle(id)
            .map(|handle| handle.config().provider_id)
            .unwrap_or_default()
    }

    pub fn branch(&self, id: &str) -> Option<String> {
        self.handle(id)
            .map(|handle| handle.workspace().branch.clone())
    }

    pub fn pending_question(&self, id: &str) -> Option<AgentQuestion> {
        self.handle(id).and_then(|handle| {
            handle
                .checkpoint()
                .and_then(|checkpoint| checkpoint.pending_question)
        })
    }

    pub fn list_for_repo(&self, repo: &std::path::Path) -> Vec<AgentJob> {
        let handles: Vec<Arc<AgentHandle>> = self
            .handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        handles
            .into_iter()
            .filter(|handle| handle.repo == repo)
            .map(|handle| handle.status())
            .collect()
    }

    fn handle(&self, id: &str) -> Option<Arc<AgentHandle>> {
        self.handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(id)
            .cloned()
    }
}

fn spawn_agent(
    handle: Arc<AgentHandle>,
    provider: StoredProvider,
    api_key: String,
    sandbox: Option<DockerSandbox>,
    checkpoint: Option<AgentCheckpoint>,
) {
    let deps = AgentDeps {
        config: handle.config(),
        provider,
        api_key,
        workspace: handle.workspace().clone(),
        sandbox,
        checkpoint,
        handle: handle.clone(),
    };
    tokio::spawn(async move {
        let _ = run_agent_job(deps).await;
    });
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::time::timeout;

    use super::*;

    struct Fixture {
        _repo: tempfile::TempDir,
        _parent: tempfile::TempDir,
        _sessions: tempfile::TempDir,
        workspace: AgentWorkspace,
        handle: Arc<AgentHandle>,
    }

    fn tool_response(calls: Vec<(&str, Value)>) -> Value {
        let calls: Vec<Value> = calls
            .into_iter()
            .enumerate()
            .map(|(index, (name, args))| {
                json!({
                    "id": format!("call_{index}"),
                    "type": "function",
                    "function": { "name": name, "arguments": args.to_string() }
                })
            })
            .collect();
        json!({
            "choices": [{
                "message": { "content": "", "tool_calls": calls },
                "finish_reason": "tool_calls"
            }],
            "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
        })
    }

    fn finish_response(summary: &str) -> Value {
        tool_response(vec![("finish", json!({ "summary": summary }))])
    }

    async fn scripted_server(responses: Vec<Value>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let mut index = 0usize;
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buffer = vec![0u8; 65536];
                let _ = socket.read(&mut buffer).await;
                let body = responses
                    .get(index)
                    .or_else(|| responses.last())
                    .cloned()
                    .unwrap_or_else(|| finish_response("done"))
                    .to_string();
                index += 1;
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });
        format!("http://{address}")
    }

    async fn git(repo: &std::path::Path, args: &[&str]) {
        let cancel = CancellationToken::new();
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        crate::exec::run_git_checked(repo, &args, &cancel)
            .await
            .expect("git command");
    }

    async fn setup(
        responses: Vec<Value>,
        task: &str,
        mode: AgentTaskMode,
        limits: AgentLimits,
    ) -> (Fixture, tokio::task::JoinHandle<AgentJobState>) {
        let repo = tempfile::tempdir().expect("repo");
        git(repo.path(), &["init", "-q"]).await;
        git(repo.path(), &["config", "user.email", "test@example.com"]).await;
        git(repo.path(), &["config", "user.name", "Test"]).await;
        fs::write(repo.path().join("tracked.txt"), "tracked\n").expect("fixture");
        git(repo.path(), &["add", "-A"]).await;
        git(repo.path(), &["commit", "-qm", "init"]).await;

        let parent = tempfile::tempdir().expect("parent");
        let workspace = AgentWorkspace::provision(repo.path(), "HEAD", "job", Some(parent.path()))
            .await
            .expect("workspace");

        let base_url = scripted_server(responses).await;
        let provider = StoredProvider {
            base_url,
            model: "test".to_owned(),
            context_window: 65_536,
            max_tokens: 1024,
            tool_result_chars: 4096,
            ..StoredProvider::default()
        };
        let config = AgentRunConfig {
            job_id: "job".to_owned(),
            repo: repo.path().to_path_buf(),
            base_ref: "HEAD".to_owned(),
            mode,
            task: task.to_owned(),
            worktree_root: Some(parent.path().to_path_buf()),
            docker_image: String::new(),
            network_allowed: false,
            mount_git: false,
            use_docker: false,
            exec_timeout_ms: 5_000,
            tool_result_chars: 4096,
            test_command: None,
            question_timeout_ms: 0,
            provider_id: None,
            limits,
        };
        let sessions = tempfile::tempdir().expect("sessions");
        let job = AgentJob {
            id: config.job_id.clone(),
            mode,
            state: AgentJobState::Running,
            todos: Vec::new(),
            commits: Vec::new(),
            resumable: false,
            prompt_count: 0,
            summary: None,
            diff_bytes: 0,
            diff_preview: String::new(),
            error: None,
        };
        let handle = Arc::new(AgentHandle::new(
            job,
            config.clone(),
            workspace.clone(),
            sessions.path().to_path_buf(),
        ));
        let deps = AgentDeps {
            config: config.clone(),
            provider: provider.clone(),
            api_key: String::new(),
            workspace: workspace.clone(),
            sandbox: None,
            checkpoint: None,
            handle: handle.clone(),
        };
        let task = tokio::spawn(run_agent_job(deps));
        (
            Fixture {
                _repo: repo,
                _parent: parent,
                _sessions: sessions,
                workspace,
                handle,
            },
            task,
        )
    }

    async fn wait_done(task: tokio::task::JoinHandle<AgentJobState>) -> AgentJobState {
        timeout(Duration::from_secs(10), task)
            .await
            .expect("agent job timed out")
            .expect("agent task panicked")
    }

    #[tokio::test]
    async fn writes_edit_and_finishes() {
        let responses = vec![
            tool_response(vec![(
                "write_file",
                json!({ "path": "src/a.rs", "content": "fn a() {}\n" }),
            )]),
            tool_response(vec![(
                "edit_file",
                json!({ "path": "src/a.rs", "old_string": "fn a", "new_string": "fn b" }),
            )]),
            tool_response(vec![("scratch_commit", json!({ "message": "edit" }))]),
            finish_response("implemented"),
        ];
        let (fixture, task) = setup(
            responses,
            "add src/a.rs",
            AgentTaskMode::Fix,
            AgentLimits::default(),
        )
        .await;

        let state = wait_done(task).await;
        assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
        assert_eq!(fixture.handle.status().commits.len(), 1);
        let diff = fixture.workspace.diff().await.expect("diff");
        assert!(diff.contains("src/a.rs"));
        assert!(diff.contains("fn b"));
        let status = fixture.handle.status();
        assert!(status.diff_bytes > 0);
        assert!(status.diff_preview.contains("src/a.rs"));
        assert!(status.diff_preview.chars().count() <= DIFF_PREVIEW_CHARS + 32);
        assert_eq!(fixture.handle.prompts().len(), 4);
    }

    #[tokio::test]
    async fn finish_snapshots_dirty_edits() {
        let responses = vec![
            tool_response(vec![(
                "write_file",
                json!({ "path": "dirty.txt", "content": "dirty\n" }),
            )]),
            finish_response("done"),
        ];
        let (fixture, task) = setup(
            responses,
            "write dirty.txt",
            AgentTaskMode::Fix,
            AgentLimits::default(),
        )
        .await;

        let state = wait_done(task).await;
        assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
        assert_eq!(fixture.handle.status().commits.len(), 1);
        let diff = fixture.workspace.diff().await.expect("diff");
        assert!(diff.contains("dirty.txt"));
        assert!(diff.contains("+dirty"));
    }

    #[tokio::test]
    async fn ask_user_pauses_and_resumes() {
        let responses = vec![
            tool_response(vec![(
                "ask_user",
                json!({
                    "question": "which option?",
                    "options": [{ "label": "a" }, { "label": "b" }]
                }),
            )]),
            finish_response("answered"),
        ];
        let (fixture, task) = setup(
            responses,
            "ambiguous task",
            AgentTaskMode::Fix,
            AgentLimits::default(),
        )
        .await;

        // Wait until the loop parks on the question.
        timeout(Duration::from_secs(5), async {
            loop {
                if matches!(
                    fixture.handle.status().state,
                    AgentJobState::AwaitingInput { .. }
                ) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("waiting for question");

        assert!(!fixture.handle.answer(AgentAnswer {
            option: Some("not-an-option".to_owned()),
            free_text: None,
        }));
        assert!(fixture.handle.answer(AgentAnswer {
            option: Some("b".to_owned()),
            free_text: None,
        }));

        let state = wait_done(task).await;
        assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
        assert_eq!(fixture.handle.prompts().len(), 2);
    }

    #[tokio::test]
    async fn cap_round_refuses_everything_but_finish() {
        let responses = vec![
            tool_response(vec![(
                "write_file",
                json!({ "path": "a.txt", "content": "a\n" }),
            )]),
            tool_response(vec![
                ("bash", json!({ "command": "echo hi" })),
                ("finish", json!({ "summary": "capped" })),
            ]),
        ];
        let limits = AgentLimits {
            max_rounds: 1,
            ..AgentLimits::default()
        };
        let (fixture, task) = setup(responses, "do work", AgentTaskMode::Fix, limits).await;

        let state = wait_done(task).await;
        assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
        let messages = fixture.handle.messages();
        assert!(
            messages
                .iter()
                .any(|message| message.content.contains("round limit: only finish")),
            "the bash call must be refused, not executed"
        );
        assert!(
            !messages
                .iter()
                .any(|message| message.content.contains("bash is unavailable")),
            "bash must never reach the tool layer during a capped round"
        );
    }

    #[tokio::test]
    async fn repeat_signature_pauses() {
        let responses = vec![tool_response(vec![(
            "read_file",
            json!({ "path": "tracked.txt" }),
        )])];
        let (fixture, task) = setup(
            responses,
            "keep reading",
            AgentTaskMode::Fix,
            AgentLimits::default(),
        )
        .await;

        let state = wait_done(task).await;
        match state {
            AgentJobState::Paused { reason, .. } => assert!(reason.contains("loop"), "{reason}"),
            other => panic!("expected Paused, got {other:?}"),
        }
        assert!(fixture.handle.checkpoint().is_some());
    }

    #[tokio::test]
    async fn feature_mode_plans_commits_and_finishes() {
        let responses = vec![
            tool_response(vec![(
                "todo_write",
                json!({ "items": [
                    { "text": "write a", "status": "in_progress" },
                    { "text": "write b", "status": "pending" },
                    { "text": "test", "status": "pending" }
                ] }),
            )]),
            tool_response(vec![(
                "write_file",
                json!({ "path": "a.txt", "content": "a\n" }),
            )]),
            tool_response(vec![("scratch_commit", json!({ "message": "add a" }))]),
            tool_response(vec![(
                "write_file",
                json!({ "path": "b.txt", "content": "b\n" }),
            )]),
            tool_response(vec![("scratch_commit", json!({ "message": "add b" }))]),
            tool_response(vec![(
                "todo_write",
                json!({ "items": [
                    { "text": "write a", "status": "done" },
                    { "text": "write b", "status": "done" },
                    { "text": "test", "status": "done" }
                ] }),
            )]),
            finish_response("feature done"),
        ];
        let (fixture, task) = setup(
            responses,
            "add a and b",
            AgentTaskMode::Feature,
            AgentLimits::default(),
        )
        .await;

        let state = wait_done(task).await;
        assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
        let status = fixture.handle.status();
        assert_eq!(status.commits.len(), 2);
        assert_eq!(status.todos.len(), 3);
        assert!(
            status
                .todos
                .iter()
                .all(|todo| todo.status == git_centola_types::AgentTodoStatus::Done)
        );
        let diff = fixture.workspace.diff().await.expect("diff");
        assert!(diff.contains("a.txt"));
        assert!(diff.contains("b.txt"));
    }
    #[tokio::test]
    async fn resume_after_restart_finishes() {
        let responses = vec![tool_response(vec![(
            "read_file",
            json!({ "path": "tracked.txt" }),
        )])];
        let (fixture, task) = setup(
            responses,
            "keep reading",
            AgentTaskMode::Fix,
            AgentLimits::default(),
        )
        .await;
        let state = wait_done(task).await;
        assert!(matches!(state, AgentJobState::Paused { .. }), "{state:?}");

        let manager = AgentManager::new(fixture._sessions.path().to_path_buf());
        manager.restore().expect("restore");
        let restored = manager.status("job").expect("restored job");
        assert!(matches!(restored.state, AgentJobState::Paused { .. }));
        assert!(restored.resumable);

        let base_url = scripted_server(vec![finish_response("resumed")]).await;
        let provider = StoredProvider {
            base_url,
            model: "test".to_owned(),
            context_window: 65_536,
            max_tokens: 1024,
            tool_result_chars: 4096,
            ..StoredProvider::default()
        };
        manager
            .resume("job", provider, String::new())
            .await
            .expect("resume");

        timeout(Duration::from_secs(10), async {
            loop {
                if let Some(job) = manager.status("job")
                    && matches!(job.state, AgentJobState::Done { .. })
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("resumed job timed out");
    }
    #[tokio::test]
    #[ignore = "requires a live local AI service and a docker-visible worktree root"]
    async fn live_agent_smoke() {
        let base_url = std::env::var("CENTOLA_LIVE_BASE_URL")
            .unwrap_or_else(|_| "http://centola-live-llama:11434/v1".to_owned());
        let shared_root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/live-worktrees");
        std::fs::create_dir_all(&shared_root).expect("shared root");

        let repo = tempfile::tempdir().expect("repo");
        git(repo.path(), &["init", "-q"]).await;
        git(repo.path(), &["config", "user.email", "test@example.com"]).await;
        git(repo.path(), &["config", "user.name", "Test"]).await;
        fs::create_dir_all(repo.path().join("src")).expect("src");
        fs::write(
            repo.path().join("Cargo.toml"),
            "[package]\nname = \"live-smoke\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        )
        .expect("cargo");
        fs::write(
            repo.path().join("src/lib.rs"),
            "pub fn add(a: i32, b: i32) -> i32 { a - b }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() { assert_eq!(super::add(2, 2), 4); }\n}\n",
        )
        .expect("lib");
        git(repo.path(), &["add", "-A"]).await;
        git(repo.path(), &["commit", "-qm", "init"]).await;

        let workspace = AgentWorkspace::provision(repo.path(), "HEAD", "live", Some(&shared_root))
            .await
            .expect("workspace");
        let sandbox = DockerSandbox::start(
            "live",
            &workspace.root,
            &repo.path().join(".git"),
            "rust:1-slim",
            false,
            false,
        )
        .await
        .expect("sandbox");
        let provider = StoredProvider {
            base_url,
            model: "local".to_owned(),
            context_window: 32_768,
            max_tokens: 8192,
            tool_result_chars: 8192,
            ..StoredProvider::default()
        };
        let config = AgentRunConfig {
            job_id: "live".to_owned(),
            repo: repo.path().to_path_buf(),
            base_ref: "HEAD".to_owned(),
            mode: AgentTaskMode::Fix,
            task: "The test in this repository fails. Find the bug, fix it so `cargo test` passes, commit the change with a clear message, and call finish.".to_owned(),
            worktree_root: Some(shared_root.clone()),
            docker_image: "rust:1-slim".to_owned(),
            network_allowed: false,
            mount_git: false,
            use_docker: true,
            exec_timeout_ms: 180_000,
            tool_result_chars: 8192,
            test_command: Some("cargo test".to_owned()),
            question_timeout_ms: 600_000,
            provider_id: None,
            limits: AgentLimits::default(),
        };
        let sessions = tempfile::tempdir().expect("sessions");
        let job = AgentJob {
            id: "live".to_owned(),
            mode: AgentTaskMode::Fix,
            state: AgentJobState::Running,
            todos: Vec::new(),
            commits: Vec::new(),
            resumable: false,
            prompt_count: 0,
            summary: None,
            diff_bytes: 0,
            diff_preview: String::new(),
            error: None,
        };
        let handle = Arc::new(AgentHandle::new(
            job,
            config.clone(),
            workspace.clone(),
            sessions.path().to_path_buf(),
        ));
        let deps = AgentDeps {
            config,
            provider,
            api_key: String::new(),
            workspace: workspace.clone(),
            sandbox: Some(sandbox),
            checkpoint: None,
            handle: handle.clone(),
        };
        let mut task = tokio::spawn(run_agent_job(deps));
        let state = timeout(Duration::from_secs(1800), async {
            loop {
                tokio::select! {
                    result = &mut task => break result.expect("join"),
                    _ = tokio::time::sleep(Duration::from_millis(500)) => {
                        if let AgentJobState::AwaitingInput { question } = handle.status().state {
                            let answer = if let Some(option) = question.options.first() {
                                AgentAnswer {
                                    option: Some(option.label.clone()),
                                    free_text: None,
                                }
                            } else {
                                AgentAnswer {
                                    option: None,
                                    free_text: Some("Proceed with the safest option.".to_owned()),
                                }
                            };
                            let _ = handle.answer(answer);
                        }
                    }
                }
            }
        })
        .await
        .expect("live agent timed out");
        eprintln!("live agent state: {state:?}");
        assert!(
            matches!(state, AgentJobState::Done { .. }),
            "live state: {state:?}\nlog: {:?}",
            handle.prompts()
        );
        let commits = workspace.commits().await.expect("commits");
        assert!(!commits.is_empty(), "the agent made no commits");
        let status = std::process::Command::new("git")
            .args([
                "-C",
                workspace.root.to_str().expect("utf8"),
                "status",
                "--porcelain",
            ])
            .output()
            .expect("git status");
        assert!(
            status.stdout.is_empty(),
            "worktree not clean: {}",
            String::from_utf8_lossy(&status.stdout)
        );
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
        let test = std::process::Command::new(cargo)
            .arg("test")
            .current_dir(&workspace.root)
            .status()
            .expect("cargo test");
        assert!(test.success(), "host-side cargo test failed");
        let ps = std::process::Command::new("docker")
            .args([
                "ps",
                "-a",
                "--filter",
                "name=centola-agent-live",
                "--format",
                "{{.Names}}",
            ])
            .output()
            .expect("docker ps");
        assert!(
            ps.stdout.is_empty(),
            "sandbox left running: {}",
            String::from_utf8_lossy(&ps.stdout)
        );
        workspace.discard().await.expect("discard");
    }
}

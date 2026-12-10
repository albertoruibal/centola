use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use git_centola_types::{
    ReviewChanges, ReviewComment, ReviewCommentStage, ReviewCommentStatus, ReviewFile, ReviewJob,
    ReviewJobState, ReviewOutputKind, ReviewOutputSegment, ReviewPromptStep, ReviewRule,
    ReviewSession, ReviewSessionView, ReviewTraceStep,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::ai::{ChatError, CompletionResult, CompletionUsage, chat_completion};
use crate::config::StoredProvider;
use crate::error::BackendError;
use crate::exec::run_git;
use crate::review_comments::comment_from_tool;
use crate::review_tools::{
    ChatMessage, MAX_TOKEN_DRIFT, ToolCall, ToolContext, estimate_tokens, execute_tool,
    matches_any_glob, message_tokens, messages_tokens, summarize_result, tool_definitions,
};
use crate::sessions::{now_ms, read, restrict_file, write};

const BATCH_BUDGET_FRACTION: f64 = 0.5;
const OUTPUT_RESERVE_FRACTION: f64 = 0.25;
const MAX_CONTEXT_RETRIES: usize = 3;
const MAX_STREAM_RETRIES: usize = 3;
const STREAM_RETRY_BASE_DELAY: Duration = Duration::from_millis(500);
const SAFETY_MARGIN_TOKENS: usize = 512;
const REQUEST_OVERHEAD_TOKENS: usize = 256;
const TOOL_RESULT_CONTEXT_FRACTION: f64 = 0.25;
const CHARS_PER_TOKEN: f64 = 3.5;
const MAX_NUDGES: u32 = 2;
const MAX_REPEAT_ROUNDS: usize = 3;
/// Longest repeating cycle of tool-call rounds treated as a loop. Models often
/// alternate between two (or a few) identical rounds instead of repeating one,
/// so checking only consecutive rounds misses those loops.
const MAX_REPEAT_PERIOD: usize = 3;
/// How many times a single round signature may appear anywhere inside the
/// recent-signatures window before it is treated as a loop. This catches
/// wandering cycles (A B C D A B E A B F…) whose period exceeds
/// `MAX_REPEAT_PERIOD` and would otherwise never match `repeats_cycle`.
const MAX_SIGNATURE_OCCURRENCES: usize = 3;
const REPEAT_OVERLAP: f64 = 0.6;
const REPEAT_WINDOW_CHARS: usize = 4000;
const MAX_LIVE_JOBS: usize = 20;
/// After a loop guard fires, the model gets this many chances to wrap the
/// batch up (report the findings it already has or call `finish_batch`)
/// before the batch is paused for manual resume.
const MAX_WRAPUP_NUDGES: u32 = 1;
/// Sent when the loop guard fires: the round contributed nothing the model
/// has not already seen, so re-searching is pointless.
const WRAPUP_NUDGE: &str = "The review is looping: the last rounds repeated tool calls that already ran. Wrap up now: if you found anything not yet reported, call add_comment for it; otherwise call finish_batch to end the batch.";
/// Tool rounds (LLM turns) a single batch may run before it is wrapped up.
/// Signature guards already cut repeating loops; this caps slowly morphing
/// loops whose rounds never repeat, bounding the worst case a batch can burn.
/// Generous on purpose: a healthy batch stays under ~15 rounds.
const MAX_BATCH_ROUNDS: usize = 40;
/// LLM busy time a single batch may accumulate before it is wrapped up. Round
/// counting alone cannot bound a batch whose rounds are slow (long generations,
/// slow tools); this mirrors what a stalled review actually costs on a local
/// server.
const MAX_BATCH_LLM_MS: u64 = 15 * 60 * 1000;
/// Report-or-finish rounds a batch may run after its round/time limits hit:
/// `tool_choice: "required"` forces a tool call and read/search are refused,
/// so the model must add_comment or finish_batch. Rounds that answer in prose
/// (or that keep re-reporting) burn one each; past this the batch ends with
/// whatever findings are banked.
const MAX_CAPPED_ROUNDS: u32 = 3;
/// Sent on every round after the batch limits hit: the model must report or
/// finish — read/search calls are refused by the engine, so prose answers can
/// no longer carry findings nowhere. Wording validated live: with
/// tool_choice "required" the model emits add_comment immediately.
const ROUND_LIMIT_NUDGE: &str = "The batch reached its round limit. Do not run more read_file, search_code, or list_files calls — they are refused now. Call add_comment now for each finding you have not reported yet (file, line, description), then call finish_batch to end the batch.";

/// Maximum number of `search_code` calls that return no matches before the
/// batch stops executing further searches. Code that exists matches within a
/// couple of searches (the changed files reference it); a string of zero-result
/// searches is the 224-round rev1a25f8b8a211 attractor — the model hunting a
/// method that is not in the repository at all. Refusing to run git at all is
/// the only prevention that survives `prune_messages` condensing the earlier
/// rounds and that a settled loop cannot argue with.
const MAX_EMPTY_SEARCHES: usize = 8;

/// Tool result for a `search_code` call refused by the no-match budget.
fn empty_search_budget_output() -> String {
    format!(
        "(search budget: {MAX_EMPTY_SEARCHES} searches in this batch already returned no matches. Searching again — this or any other pattern — will not help: the code you are looking for is not in this repository. Inspect the listed files with read_file, or call finish_batch to end the batch.)"
    )
}

/// Failed `read_file` calls per path family before typo-neighbours of already
/// failed paths are refused. A fresh failure is always allowed regardless of
/// the budget — only close spellings of paths that already failed get cut, so
/// a correct path can never be blocked by this.
const MAX_TYPO_READ_RETRIES: usize = 4;

/// True when `candidate` is a typo-shaped variant of `failed`: the same
/// normalisation `path_suggestions` uses (`review_tools::normalize_path`) plus
/// a bounded edit distance. `com/example/app` vs `com.example.app` compares
/// equal; `ReportExport.java` is `distance<=4` from its 17 incident
/// mangles; `ReportExportForm.tsx` (a real file) is much farther.
fn is_close_path_typos(target: &str, candidate: &str) -> bool {
    let (a, b) = (
        crate::review_tools::normalize_path(target),
        crate::review_tools::normalize_path(candidate),
    );
    if a == b {
        return true;
    }
    bounded_levenshtein(&a, &b, 4).is_some()
}

/// True when `candidate` was offered as a "did you mean" alternative for some
/// earlier failed path (the suggestion line embeds real repository paths:
/// `"(did you mean one of: a.java, b.java? Read an exact path …)"` per
/// `missing_path_result` in `review_tools`).
fn was_suggested(candidate: &str, failed_paths: &[(String, String)]) -> bool {
    failed_paths
        .iter()
        .any(|(_, result)| result.contains(candidate))
}

/// Bounded Levenshtein copy (shared with `path_suggestions`): `None` when the
/// distance provably exceeds `limit`.
fn bounded_levenshtein(a: &str, b: &str, limit: usize) -> Option<usize> {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > limit {
        return None;
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, a_char) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, b_char) in b.iter().enumerate() {
            let cost = usize::from(a_char != b_char);
            current.push(
                (previous[j] + cost)
                    .min(previous[j + 1] + 1)
                    .min(current[j] + 1),
            );
        }
        if *current.iter().min().unwrap_or(&usize::MAX) > limit {
            return None;
        }
        previous = current;
    }
    Some(*previous.last().unwrap_or(&usize::MAX))
}

/// Tool result for a `read_file` call refused by the typo-read budget:
/// restates the real paths from the earlier "did you mean" suggestions (the
/// messages carrying them may already be pruned by the time this fires).
fn typo_read_budget_output(failed_reads: &[(String, String)]) -> String {
    let mut real: Vec<&str> = Vec::new();
    for (_, result) in failed_reads {
        for line in result.lines() {
            if let Some(rest) = line.strip_prefix("(did you mean one of: ")
                && let Some(list) = rest
                    .strip_suffix("? Read an exact path from list_files or search_code results)")
            {
                for suggestion in list.split(", ") {
                    if !real.contains(&suggestion) {
                        real.push(suggestion);
                    }
                }
            }
        }
    }
    if real.is_empty() {
        format!(
            "(read budget: {MAX_TYPO_READ_RETRIES} reads of misspelled paths already failed. Stop guessing paths: run list_files to find the exact path, or call finish_batch to end the batch.)"
        )
    } else {
        format!(
            "(read budget: {MAX_TYPO_READ_RETRIES} reads of misspelled paths already failed. The exact paths are: {}. Stop guessing paths — or call finish_batch to end the batch.)",
            real.join(", ")
        )
    }
}

/// True when a `read_file` call must be refused by the typo-read budget: the
/// budget is spent and the requested path is a typo variant of an
/// already-failed path (and was not itself offered as a suggestion).
fn typo_read_blocked(
    path: &str,
    failed_reads: &[(String, String)],
    typo_read_failures: usize,
) -> bool {
    if typo_read_failures < MAX_TYPO_READ_RETRIES {
        return false;
    }
    if was_suggested(path, failed_reads) {
        return false;
    }
    failed_reads
        .iter()
        .any(|(failed, _)| is_close_path_typos(failed, path))
}

/// Tool result for exploration calls (`read_file`, `search_code`, `list_files`,
/// `git_log`, `show_commit`) during a report-or-finish round: refused without
/// running git.
fn capped_round_refusal() -> String {
    "(round limit: exploration is over — read_file, search_code, list_files, git_log and show_commit are refused for the rest of this batch. Call add_comment for each finding you have not reported (file, line, description), then call finish_batch.)".to_owned()
}

/// True when a batch has spent its round or LLM-time allowance and must move
/// to its report-or-finish rounds.
fn batch_limits_hit(round: usize, llm_ms: u64) -> bool {
    round >= MAX_BATCH_ROUNDS || llm_ms >= MAX_BATCH_LLM_MS
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchCheckpoint {
    pub batch_index: usize,
    pub messages: Vec<ChatMessage>,
    pub step: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredReviewSession {
    pub id: String,
    pub repo_path: PathBuf,
    pub created_at: u64,
    pub updated_at: u64,
    pub changes: ReviewChanges,
    pub rule: ReviewRule,
    pub provider_id: Option<String>,
    #[serde(default = "default_budget")]
    pub budget: usize,
    #[serde(default = "default_drift")]
    pub token_drift: f64,
    #[serde(default)]
    pub batches: Vec<Vec<usize>>,
    #[serde(default)]
    pub batch_index: usize,
    #[serde(default)]
    pub checkpoint: Option<BatchCheckpoint>,
    pub job: ReviewJob,
}

fn default_budget() -> usize {
    4096
}

fn default_drift() -> f64 {
    1.0
}

fn to_stored_session(session: &StoredReviewSession) -> Option<git_centola_types::StoredSession> {
    let value = serde_json::to_value(session).ok()?;
    let mut object = value.as_object()?.clone();
    let id = object.remove("id")?.as_str()?.to_owned();
    let repo_path = object.remove("repoPath")?.as_str()?.to_owned();
    let created_at = object.remove("createdAt")?.as_u64()?;
    let updated_at = object.remove("updatedAt")?.as_u64()?;
    Some(git_centola_types::StoredSession {
        id,
        repo_path: PathBuf::from(repo_path),
        created_at,
        updated_at,
        content: object,
    })
}

fn from_stored_session(stored: &git_centola_types::StoredSession) -> Option<StoredReviewSession> {
    let mut object = stored.content.clone();
    object.insert("id".to_owned(), Value::String(stored.id.clone()));
    object.insert(
        "repoPath".to_owned(),
        Value::String(stored.repo_path.to_string_lossy().into_owned()),
    );
    object.insert("createdAt".to_owned(), Value::from(stored.created_at));
    object.insert("updatedAt".to_owned(), Value::from(stored.updated_at));
    serde_json::from_value(Value::Object(object)).ok()
}

/// Prompt journal operations are append-only; updates are expressed as a new
/// `set` for the same index and truncations as a `truncate` record.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum PromptOp {
    Set {
        index: usize,
        prompt: ReviewPromptStep,
    },
    Truncate {
        len: usize,
    },
}

fn prompt_journal_path(sessions_dir: &Path, id: &str) -> PathBuf {
    sessions_dir.join(format!("{id}.prompts.jsonl"))
}

fn load_prompt_journal(sessions_dir: &Path, id: &str) -> Option<(Vec<ReviewPromptStep>, u64)> {
    let text = fs::read_to_string(prompt_journal_path(sessions_dir, id)).ok()?;
    let mut prompts: Vec<ReviewPromptStep> = Vec::new();
    let mut lines = 0u64;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        lines += 1;
        match serde_json::from_str::<PromptOp>(line) {
            Ok(PromptOp::Set { index, prompt }) => {
                if index < prompts.len() {
                    prompts[index] = prompt;
                } else if index == prompts.len() {
                    prompts.push(prompt);
                }
            }
            Ok(PromptOp::Truncate { len }) => prompts.truncate(len),
            Err(_) => {}
        }
    }
    Some((prompts, lines))
}

fn append_prompt_ops(sessions_dir: &Path, id: &str, ops: &[PromptOp]) -> std::io::Result<()> {
    if ops.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(sessions_dir)?;
    let path = prompt_journal_path(sessions_dir, id);
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    restrict_file(&path)?;
    for op in ops {
        let line = serde_json::to_string(op).map_err(std::io::Error::other)?;
        writeln!(file, "{line}")?;
    }
    Ok(())
}

fn rewrite_prompt_journal(
    sessions_dir: &Path,
    id: &str,
    prompts: &[ReviewPromptStep],
) -> std::io::Result<()> {
    let path = prompt_journal_path(sessions_dir, id);
    let temp = path.with_extension(format!("jsonl.tmp.{}", std::process::id()));
    let mut data = String::new();
    for (index, prompt) in prompts.iter().enumerate() {
        let op = PromptOp::Set {
            index,
            prompt: prompt.clone(),
        };
        data.push_str(&serde_json::to_string(&op).map_err(std::io::Error::other)?);
        data.push('\n');
    }
    fs::write(&temp, data)?;
    restrict_file(&temp)?;
    fs::rename(&temp, &path)?;
    Ok(())
}

fn drop_prompts(stored: &mut git_centola_types::StoredSession) {
    if let Some(job) = stored.content.get_mut("job").and_then(Value::as_object_mut) {
        job.remove("prompts");
    }
}

fn remove_prompt_journal(sessions_dir: &Path, id: &str) {
    let _ = fs::remove_file(prompt_journal_path(sessions_dir, id));
}

fn run_blocking(task: impl FnOnce()) {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(task);
        }
        _ => task(),
    }
}

/// The repository a review job (live or persisted) belongs to.
pub fn review_job_repo(sessions_dir: &Path, id: &str) -> Option<PathBuf> {
    read(sessions_dir, id).map(|session| session.repo_path)
}

type SummaryCache = Arc<Mutex<HashMap<String, (PathBuf, ReviewSession)>>>;

struct JobHandle {
    record: Mutex<StoredReviewSession>,
    paused: AtomicBool,
    cancelled: AtomicBool,
    cancel: Mutex<CancellationToken>,
    comment_seq: AtomicU64,
    generation: AtomicU64,
    sessions_dir: PathBuf,
    journaled: Mutex<Vec<ReviewPromptStep>>,
    journal_lines: AtomicU64,
    summaries: SummaryCache,
}

impl JobHandle {
    fn new(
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

    fn snapshot(&self) -> StoredReviewSession {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Read one field without cloning the full session. Reviews grow large, so
    /// the hot paths must not copy every prompt and tool result just to inspect
    /// a counter or a batch index.
    fn with_record<T>(&self, read: impl FnOnce(&StoredReviewSession) -> T) -> T {
        let record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        read(&record)
    }

    fn batch_index(&self) -> u32 {
        self.with_record(|record| record.job.batch_index)
    }

    fn prompt(&self, index: usize) -> Option<ReviewPromptStep> {
        self.with_record(|record| record.job.prompts.get(index).cloned())
    }

    fn budget_context(&self) -> (usize, u32, u32) {
        self.with_record(|record| {
            (
                effective_budget(record),
                record.job.batch_index,
                record.job.batch_total,
            )
        })
    }

    fn batch_plan(&self) -> (usize, usize) {
        self.with_record(|record| {
            (
                record.job.batch_index.saturating_sub(1) as usize,
                record.batches.len(),
            )
        })
    }

    fn max_comments(&self) -> usize {
        self.with_record(|record| record.rule.max_comments as usize)
    }

    fn comments_len(&self) -> usize {
        self.with_record(|record| record.job.comments.len())
    }

    fn summary(&self) -> (PathBuf, ReviewSession) {
        let record = self
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (record.repo_path.clone(), public_session(&record))
    }

    fn persist(&self) {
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

    fn token(&self) -> CancellationToken {
        self.cancel
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn replace_token(&self) -> CancellationToken {
        let token = CancellationToken::new();
        *self
            .cancel
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = token.clone();
        token
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    fn bump_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn stop(&self, cancelled: bool) {
        if cancelled {
            self.cancelled.store(true, Ordering::SeqCst);
        } else {
            self.paused.store(true, Ordering::SeqCst);
        }
        self.token().cancel();
    }

    fn running(&self) -> bool {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .job
            .state
            == ReviewJobState::Running
    }
}

pub struct ReviewManager {
    jobs: Mutex<HashMap<String, Arc<JobHandle>>>,
    sessions_dir: PathBuf,
    summaries: SummaryCache,
}

impl std::fmt::Debug for ReviewManager {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReviewManager")
            .field("sessions_dir", &self.sessions_dir)
            .finish_non_exhaustive()
    }
}

impl ReviewManager {
    pub fn new(sessions_dir: PathBuf) -> Self {
        Self {
            jobs: Mutex::new(HashMap::new()),
            sessions_dir,
            summaries: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn sessions_dir(&self) -> &Path {
        &self.sessions_dir
    }

    fn live(&self, id: &str) -> Option<Arc<JobHandle>> {
        self.jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(id)
            .cloned()
    }

    fn insert(&self, handle: Arc<JobHandle>) {
        let id = handle.snapshot().id;
        let mut jobs = self
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        jobs.insert(id, handle);
        if jobs.len() > MAX_LIVE_JOBS {
            let removable = jobs.iter().find_map(|(key, value)| {
                let state = value.snapshot().job.state;
                (!matches!(state, ReviewJobState::Running | ReviewJobState::Paused))
                    .then(|| key.clone())
            });
            if let Some(key) = removable {
                jobs.remove(&key);
            }
        }
    }

    fn handle_for(&self, id: &str) -> Option<Arc<JobHandle>> {
        if let Some(handle) = self.live(id) {
            return Some(handle);
        }
        let stored = read(&self.sessions_dir, id)?;
        let mut session = from_stored_session(&stored)?;
        let journal = load_prompt_journal(&self.sessions_dir, id);
        if let Some((prompts, _)) = &journal {
            session.job.prompts = prompts.clone();
        }
        let summary = public_session(&session);
        self.summaries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id.to_owned(), (session.repo_path.clone(), summary));
        let handle = Arc::new(JobHandle::new(
            session,
            self.sessions_dir.clone(),
            Arc::clone(&self.summaries),
            journal,
        ));
        self.insert(handle.clone());
        Some(handle)
    }

    pub async fn start(
        &self,
        repo_path: PathBuf,
        changes: ReviewChanges,
        provider: &StoredProvider,
        api_key: &str,
        rule: Option<ReviewRule>,
        cancel: &CancellationToken,
    ) -> Result<ReviewJob, BackendError> {
        if provider.model.trim().is_empty() {
            return Err(BackendError::InvalidInput(
                "No model set for the active AI provider".to_owned(),
            ));
        }
        self.ensure_head(&repo_path, &changes, cancel).await?;
        let id = self.new_session_id();
        let provider_id = (!provider.id.is_empty()).then(|| provider.id.clone());
        let review_rule = rule.unwrap_or_default();
        let session = StoredReviewSession {
            id: id.clone(),
            repo_path,
            created_at: now_ms(),
            updated_at: now_ms(),
            changes,
            rule: review_rule,
            provider_id,
            budget: 4096,
            token_drift: 1.0,
            batches: Vec::new(),
            batch_index: 0,
            checkpoint: None,
            job: ReviewJob {
                id: id.clone(),
                state: ReviewJobState::Running,
                batch_index: 0,
                batch_total: 1,
                batch_step: 0,
                trace: Vec::new(),
                prompts: Vec::new(),
                llm_duration_ms: 0,
                comments: Vec::new(),
                error: None,
                stalled_batch: None,
            },
        };
        let handle = Arc::new(JobHandle::new(
            session,
            self.sessions_dir.clone(),
            Arc::clone(&self.summaries),
            None,
        ));
        self.insert(handle.clone());
        handle.persist();
        spawn_run(handle, provider.clone(), api_key.to_owned());
        Ok(self.lean_job(&self.handle_for(&id).expect("job")))
    }

    pub fn status(&self, id: &str) -> Option<ReviewJob> {
        self.handle_for(id).map(|handle| self.lean_job(&handle))
    }

    /// The provider chosen when the session started (resolved again on resume).
    pub fn provider_id(&self, id: &str) -> Option<Option<String>> {
        self.handle_for(id)
            .map(|handle| handle.snapshot().provider_id)
    }

    pub fn log(&self, id: &str, index: usize) -> Option<ReviewPromptStep> {
        let handle = self.handle_for(id)?;
        handle.prompt(index)
    }

    /// The complete job, including the model input text that status updates
    /// strip to keep polling cheap. Used to export a log for outside diagnosis.
    pub fn export(&self, id: &str) -> Option<ReviewJob> {
        self.handle_for(id)
            .map(|handle| handle.with_record(|record| record.job.clone()))
    }

    pub fn pause(&self, id: &str) -> bool {
        let Some(handle) = self.live(id) else {
            return false;
        };
        if !handle.running() {
            return false;
        }
        handle.bump_generation();
        {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record.job.state = ReviewJobState::Paused;
        }
        handle.stop(false);
        handle.persist();
        true
    }

    pub fn cancel(&self, id: &str) -> bool {
        let Some(handle) = self.live(id) else {
            return false;
        };
        if !handle.running() {
            return false;
        }
        handle.bump_generation();
        {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record.job.state = ReviewJobState::Cancelled;
            record.checkpoint = None;
        }
        handle.stop(true);
        handle.persist();
        true
    }

    /// Update the comment prefix used by a persisted or live review. Returns
    /// true when the session was found and its stored rule changed.
    pub fn set_comment_prefix(&self, id: &str, prefix: &str) -> bool {
        let Some(handle) = self.handle_for(id) else {
            return false;
        };
        let changed = {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if record.rule.comment_prefix == prefix {
                false
            } else {
                record.rule.comment_prefix = prefix.to_owned();
                true
            }
        };
        if changed {
            handle.persist();
        }
        changed
    }

    /// Refresh the comment prefix for every live review so comments generated
    /// after Settings is saved use the new value.
    pub fn set_live_comment_prefix(&self, prefix: &str) -> usize {
        let ids: Vec<String> = self
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect();
        ids.iter()
            .filter(|id| self.set_comment_prefix(id, prefix))
            .count()
    }

    pub fn resume(
        &self,
        repo_path: &Path,
        id: &str,
        provider: &StoredProvider,
        api_key: &str,
    ) -> Option<ReviewJob> {
        let handle = self.handle_for(id)?;
        {
            let session = handle.snapshot();
            if session.repo_path != repo_path {
                return None;
            }
            if !matches!(
                session.job.state,
                ReviewJobState::Paused | ReviewJobState::Error
            ) {
                return None;
            }
        }
        handle.bump_generation();
        handle.paused.store(false, Ordering::SeqCst);
        handle.cancelled.store(false, Ordering::SeqCst);
        handle.replace_token();
        {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record.job.state = ReviewJobState::Running;
            record.job.error = None;
            record.job.stalled_batch = None;
            if record.provider_id.is_none() && !provider.id.is_empty() {
                record.provider_id = Some(provider.id.clone());
            }
        }
        handle.persist();
        spawn_run(handle.clone(), provider.clone(), api_key.to_owned());
        Some(self.lean_job(&handle))
    }

    pub fn resume_at_step(
        &self,
        repo_path: &Path,
        id: &str,
        index: usize,
        provider: &StoredProvider,
        api_key: &str,
    ) -> Option<ReviewJob> {
        let handle = self.handle_for(id)?;
        {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if record.repo_path != repo_path {
                return None;
            }
            if record.job.state == ReviewJobState::Running {
                return None;
            }
            let prompt = record.job.prompts.get(index)?.clone();
            let messages = messages_from_prompt(&prompt.text)?;
            let batch = prompt.batch_index as usize;
            let step = prompt.step as usize;
            record
                .job
                .prompts
                .retain(|item| !(item.batch_index as usize == batch && item.step as usize > step));
            record
                .job
                .trace
                .retain(|item| !(item.batch_index as usize == batch && item.step as usize > step));
            record.checkpoint = Some(BatchCheckpoint {
                batch_index: batch.saturating_sub(1),
                messages,
                step,
            });
            record.job.state = ReviewJobState::Running;
            record.job.error = None;
            record.job.stalled_batch = None;
            record.job.batch_index = batch as u32;
            record.job.batch_step = step as u32;
        }
        handle.bump_generation();
        handle.paused.store(false, Ordering::SeqCst);
        handle.cancelled.store(false, Ordering::SeqCst);
        handle.replace_token();
        handle.persist();
        spawn_run(handle.clone(), provider.clone(), api_key.to_owned());
        Some(self.lean_job(&handle))
    }

    pub fn list_sessions(&self, repo_path: &Path) -> Vec<ReviewSession> {
        let mut sessions: Vec<ReviewSession> = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.sessions_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let Some(id) = name.strip_suffix(".json") else {
                    continue;
                };
                let cached = self
                    .summaries
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(id)
                    .cloned();
                if let Some((cached_repo, session)) = cached {
                    if cached_repo == repo_path {
                        sessions.push(session);
                    }
                    continue;
                }
                let Some(stored) = read(&self.sessions_dir, id) else {
                    continue;
                };
                let Some(stored_session) = from_stored_session(&stored) else {
                    continue;
                };
                let summary = public_session(&stored_session);
                self.summaries
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(
                        id.to_owned(),
                        (stored_session.repo_path.clone(), summary.clone()),
                    );
                if stored_session.repo_path == repo_path {
                    sessions.push(summary);
                }
            }
        }
        let known: HashSet<String> = sessions.iter().map(|session| session.id.clone()).collect();
        let live: Vec<ReviewSession> = self
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .filter_map(|handle| {
                let (repo, session) = handle.summary();
                (repo == repo_path && !known.contains(&session.id)).then_some(session)
            })
            .collect();
        sessions.extend(live);
        sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
        sessions
    }

    pub fn load_session(&self, repo_path: &Path, id: &str) -> Option<ReviewSessionView> {
        let handle = self.handle_for(id)?;
        let session = handle.snapshot();
        if session.repo_path != repo_path {
            return None;
        }
        Some(ReviewSessionView {
            session: public_session(&session),
            changes: session.changes.clone(),
            job: lean_job(session.job),
        })
    }

    pub fn save_comments(&self, repo_path: &Path, id: &str, comments: &[ReviewComment]) -> bool {
        let Some(handle) = self.handle_for(id) else {
            return false;
        };
        {
            let mut record = handle
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if record.repo_path != repo_path {
                return false;
            }
            let incoming: HashMap<&str, &ReviewComment> = comments
                .iter()
                .map(|comment| (comment.id.as_str(), comment))
                .collect();
            for comment in &mut record.job.comments {
                if let Some(next) = incoming.get(comment.id.as_str()) {
                    merge_comment(comment, next);
                }
            }
            record.updated_at = now_ms();
        }
        handle.persist();
        true
    }

    pub fn delete(&self, repo_path: &Path, id: &str) -> bool {
        if let Some(handle) = self.live(id) {
            let session = handle.snapshot();
            if session.repo_path != repo_path || session.job.state == ReviewJobState::Running {
                return false;
            }
            let deleted = crate::sessions::delete(&self.sessions_dir, id);
            if deleted {
                self.jobs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(id);
                self.summaries
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(id);
                remove_prompt_journal(&self.sessions_dir, id);
            }
            return deleted;
        }
        let deleted = read(&self.sessions_dir, id).is_some_and(|session| {
            session.repo_path == repo_path && crate::sessions::delete(&self.sessions_dir, id)
        });
        if deleted {
            self.summaries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(id);
            remove_prompt_journal(&self.sessions_dir, id);
        }
        deleted
    }

    pub fn repo_of(&self, id: &str) -> Option<PathBuf> {
        if let Some(handle) = self.live(id) {
            return Some(handle.snapshot().repo_path);
        }
        review_job_repo(&self.sessions_dir, id)
    }

    pub fn shutdown(&self) {
        for handle in self
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
        {
            handle.token().cancel();
        }
    }

    fn lean_job(&self, handle: &Arc<JobHandle>) -> ReviewJob {
        let record = handle
            .record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        lean_job_ref(&record.job)
    }

    fn new_session_id(&self) -> String {
        for index in 1.. {
            let id = format!("rev{:x}{:x}", now_ms(), index);
            if read(&self.sessions_dir, &id).is_none()
                && !self
                    .jobs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .contains_key(&id)
            {
                return id;
            }
        }
        unreachable!("session id space exhausted")
    }

    async fn ensure_head(
        &self,
        repo_path: &Path,
        changes: &ReviewChanges,
        cancel: &CancellationToken,
    ) -> Result<(), BackendError> {
        let head = changes.diff_refs.head_sha.trim();
        let available = !head.is_empty()
            && crate::forge_client::has_commit(repo_path, head, cancel)
                .await
                .unwrap_or(false);
        if available {
            return Ok(());
        }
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
        Err(BackendError::InvalidInput(format!(
            "The {target} is not available locally — {action}"
        )))
    }
}

fn spawn_run(handle: Arc<JobHandle>, provider: StoredProvider, api_key: String) {
    let token = handle.token();
    let generation = handle.generation();
    tokio::spawn(async move {
        if let Err(error) = run_review(handle.clone(), provider, api_key, token, generation).await {
            finish_with_error(&handle, error, generation);
        }
    });
}

fn lean_job(job: ReviewJob) -> ReviewJob {
    lean_job_ref(&job)
}

fn lean_job_ref(job: &ReviewJob) -> ReviewJob {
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

fn public_session(session: &StoredReviewSession) -> ReviewSession {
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

fn next_comment_seq(comments: &[ReviewComment]) -> u64 {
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

fn merge_comment(target: &mut ReviewComment, next: &ReviewComment) {
    target.body = next.body.clone();
    target.status = next.status;
    target.hidden = next.hidden;
    target.discussion_id = next.discussion_id.clone();
    target.error = next.error.clone();
}

fn comment_key(comment: &ReviewComment) -> String {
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

fn sync_comments(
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

fn finish_with_error(handle: &JobHandle, error: BackendError, generation: u64) {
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

fn now_duration_ms(started: u64) -> u64 {
    now_ms().saturating_sub(started)
}

async fn run_review(
    handle: Arc<JobHandle>,
    provider: StoredProvider,
    api_key: String,
    cancel: CancellationToken,
    generation: u64,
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
        let outcome = run_batch(&handle, &provider, &api_key, &cancel, indices).await?;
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

fn prepare_batch_checkpoint(handle: &JobHandle, index: usize) -> bool {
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

fn batch_has_finished(job: &ReviewJob, batch_index: usize) -> bool {
    job.trace
        .iter()
        .any(|trace| trace.batch_index as usize == batch_index && trace.tool == "finish_batch")
}

fn checkpoint_from_logged_batch(job: &ReviewJob, batch_index: usize) -> Option<BatchCheckpoint> {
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

fn plan_review(handle: &JobHandle, provider: &StoredProvider) {
    let output_reserve = output_reserve_for(provider.context_window as usize, provider);
    let configured_budget = (provider.context_window as usize)
        .saturating_sub(output_reserve)
        .saturating_sub(tools_tokens())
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

fn batch_file_indices(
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

fn output_reserve_for(window: usize, provider: &StoredProvider) -> usize {
    if provider.max_tokens > 0 {
        provider.max_tokens as usize
    } else {
        ((window as f64) * OUTPUT_RESERVE_FRACTION).floor() as usize
    }
}

fn tool_result_limit(provider: &StoredProvider) -> usize {
    let configured = provider.tool_result_chars as usize;
    if configured > 0 {
        return configured;
    }
    ((provider.context_window as f64 * TOOL_RESULT_CONTEXT_FRACTION) * CHARS_PER_TOKEN)
        .floor()
        .max(1024.0) as usize
}

fn effective_budget(session: &StoredReviewSession) -> usize {
    ((session.budget as f64) / session.token_drift.max(1.0))
        .floor()
        .max(1024.0) as usize
}

async fn run_batch(
    handle: &JobHandle,
    provider: &StoredProvider,
    api_key: &str,
    cancel: &CancellationToken,
    indices: Vec<usize>,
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

    let context = ToolContext {
        repo_path: session.repo_path.clone(),
        head_ref: head_ref.clone(),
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
                    request_tokens(&messages)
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
                "tools": native_tools(),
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
            } else if limit_ask
                && matches!(
                    call.name.as_str(),
                    "read_file" | "search_code" | "list_files" | "git_log" | "show_commit"
                )
            {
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
                match execute_tool(&context, &call.name, &call.args, cancel).await {
                    Ok(output) => output,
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

fn chat_error(error: ChatError) -> BackendError {
    match error {
        ChatError::Backend(error) => error,
        ChatError::ContextOverflow { message, .. } => BackendError::Upstream(message),
    }
}

fn handle_add_comment(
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

fn push_segment(segments: &mut Vec<ReviewOutputSegment>, kind: ReviewOutputKind, text: &str) {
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

fn record_prompt(handle: &JobHandle, step: usize, request: &Value, nudges: u32) -> usize {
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

fn remove_prompt(handle: &JobHandle, index: usize) {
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
fn record_llm_ms(handle: &JobHandle) -> u64 {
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

fn record_usage(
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

fn adapt_context_budget(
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
            .saturating_sub(tools_tokens())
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

fn shingles(text: &str) -> HashSet<String> {
    let sliced = if text.chars().count() > REPEAT_WINDOW_CHARS {
        text.chars()
            .skip(text.chars().count() - REPEAT_WINDOW_CHARS)
            .collect::<String>()
    } else {
        text.to_owned()
    };
    let normalized: String = sliced
        .to_ascii_lowercase()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { ' ' })
        .collect();
    let words: Vec<&str> = normalized.split_whitespace().collect();
    let mut grams = HashSet::new();
    for window in words.windows(3) {
        grams.insert(window.join(" "));
    }
    grams
}

fn looks_repeated(current: &str, previous: &str) -> bool {
    let a = shingles(current);
    let b = shingles(previous);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let hits = a.iter().filter(|gram| b.contains(*gram)).count();
    (hits as f64) / (a.len().min(b.len()) as f64) > REPEAT_OVERLAP
}

fn call_key(call: &ToolCall) -> String {
    format!(
        "{}\u{0}{}",
        call.name,
        serde_json::to_string(&call.args).unwrap_or_default()
    )
}

fn round_signature(calls: &[ToolCall]) -> String {
    let mut parts: Vec<String> = calls.iter().map(call_key).collect();
    parts.sort();
    parts.join("\u{1}")
}

/// True when the tail of the recent round `signatures` is a block of length
/// `1..=MAX_REPEAT_PERIOD` repeated enough times to be a loop. A model that
/// alternates between two identical rounds (ABAB…) never repeats the same
/// signature consecutively, so the period must be checked, not just the
/// immediately previous round.
fn repeats_cycle(signatures: &VecDeque<String>) -> bool {
    for period in 1..=MAX_REPEAT_PERIOD {
        let span = period * (MAX_REPEAT_ROUNDS + 1);
        if signatures.len() < span {
            continue;
        }
        let tail: Vec<&String> = signatures.iter().skip(signatures.len() - span).collect();
        if tail
            .iter()
            .skip(period)
            .enumerate()
            .all(|(index, signature)| *signature == tail[index])
        {
            return true;
        }
    }
    false
}

/// Second net for wandering loops: the same signature appearing too often
/// anywhere inside a window that outgrows every period `repeats_cycle` can
/// see. A cycle of period MAX_REPEAT_PERIOD + 1 (A B C D A B C D…) never
/// matches a block of up to MAX_REPEAT_PERIOD rounds, so this count is what
/// stops it.
fn signature_occurrences(signatures: &VecDeque<String>) -> usize {
    let last = signatures.back();
    last.map_or(0, |signature| {
        signatures
            .iter()
            .filter(|round| *round == signature)
            .count()
    })
}

fn nudge_message(repeated: bool, comment_count: usize) -> String {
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
fn truncated_nudge_message(max_tokens: Option<u32>) -> String {
    let limit = match max_tokens {
        Some(tokens) if tokens > 0 => format!(" after {tokens} output tokens"),
        _ => String::new(),
    };
    format!(
        "Your previous reply was cut off by the output token limit{limit}. Skip any leftover thinking: call add_comment now, once for each issue you can substantiate in the files listed above, or — if there is nothing more to report — call finish_batch to end this batch. Keep replies short."
    )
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

fn tools_tokens() -> usize {
    static TOOLS_TOKENS: OnceLock<usize> = OnceLock::new();
    *TOOLS_TOKENS.get_or_init(|| {
        let tools = serde_json::to_string(&native_tools()).unwrap_or_default();
        estimate_tokens(&tools)
    })
}

fn request_tokens(messages: &[ChatMessage]) -> usize {
    messages_tokens(messages)
        .saturating_add(tools_tokens())
        .saturating_add(REQUEST_OVERHEAD_TOKENS)
}

fn system_prompt_budget(messages: &[ChatMessage], budget: usize) -> usize {
    let non_system = messages
        .iter()
        .filter(|message| message.role != "system")
        .map(message_tokens)
        .sum::<usize>();
    budget.saturating_sub(non_system).max(512)
}

fn to_wire(message: &ChatMessage) -> Value {
    if message.role == "tool" {
        return json!({
            "role": "tool",
            "content": message.content,
            "tool_call_id": message.tool_call_id.clone().unwrap_or_default(),
        });
    }
    if message.role == "assistant" && !message.tool_calls.is_empty() {
        return json!({
            "role": "assistant",
            "content": message.content,
            "tool_calls": message.tool_calls.iter().map(|call| json!({
                "id": call.id,
                "type": "function",
                "function": {
                    "name": call.name,
                    "arguments": serde_json::to_string(&call.args).unwrap_or_default(),
                }
            })).collect::<Vec<_>>(),
        });
    }
    json!({ "role": message.role, "content": message.content })
}

fn messages_from_prompt(text: &str) -> Option<Vec<ChatMessage>> {
    let parsed: Value = serde_json::from_str(text).ok()?;
    let messages = parsed["messages"].as_array()?;
    let mut out = Vec::with_capacity(messages.len());
    for raw in messages {
        let role = raw["role"].as_str()?;
        if !matches!(role, "system" | "user" | "assistant" | "tool") {
            return None;
        }
        let mut message = ChatMessage {
            role: role.to_owned(),
            content: raw["content"].as_str().unwrap_or_default().to_owned(),
            tool_call_id: raw["tool_call_id"].as_str().map(ToOwned::to_owned),
            tool_calls: Vec::new(),
        };
        if role == "assistant"
            && let Some(calls) = raw["tool_calls"].as_array()
        {
            message.tool_calls = calls
                .iter()
                .map(|call| ToolCall {
                    id: call["id"].as_str().unwrap_or_default().to_owned(),
                    name: call["function"]["name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    args: serde_json::from_str(
                        call["function"]["arguments"].as_str().unwrap_or("{}"),
                    )
                    .ok()
                    .filter(Value::is_object)
                    .unwrap_or_else(|| json!({})),
                })
                .collect();
        }
        out.push(message);
    }
    Some(out)
}

fn prune_messages(messages: &mut [ChatMessage], budget: usize) -> bool {
    if messages_tokens(messages) <= budget {
        return true;
    }
    for message in messages.iter_mut().skip(1) {
        if message.role == "tool" && message.content.chars().count() > 200 {
            message.content = format!(
                "(earlier observation, condensed) {}",
                summarize_result(&message.content)
            );
        }
    }
    if messages_tokens(messages) <= budget {
        return true;
    }
    for message in messages.iter_mut().skip(1) {
        if message.role == "assistant" && message.content.chars().count() > 200 {
            message.content = format!(
                "(earlier assistant message, condensed) {}",
                summarize_result(&message.content)
            );
        }
    }
    if messages_tokens(messages) <= budget {
        return true;
    }
    for message in messages.iter_mut().skip(1) {
        if message.role == "tool" && !message.content.is_empty() {
            message.content = "(tool result omitted to fit the model context)".to_owned();
        }
    }
    if messages_tokens(messages) <= budget {
        return true;
    }
    for message in messages.iter_mut().skip(1) {
        if message.role == "assistant" {
            if !message.content.is_empty() {
                message.content = "(assistant message omitted to fit the model context)".to_owned();
            }
            for call in &mut message.tool_calls {
                call.args = json!({});
            }
        }
    }
    if messages_tokens(messages) <= budget {
        return true;
    }
    for message in messages.iter_mut().skip(1) {
        if message.content.chars().count() > 120 {
            message.content = summarize_result(&message.content);
        }
    }
    messages_tokens(messages) <= budget
}

const DIFF_TRUNCATED_SUFFIX: &str = "\n… [diff truncated to fit the model context; use read_file or search_code to inspect the rest]";

fn truncate_diff(diff: &str, max_chars: usize) -> String {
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

fn fit_system_prompt(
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

fn build_system_prompt(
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
    lines.push(String::new());
    lines.push(
        "When you have covered the diff and have nothing further to report or inspect, call finish_batch to end this batch. Never write the review as a final message."
            .to_owned(),
    );
    lines.join("\n")
}

/// A small read-only helper used by tests and the status bar.
pub async fn head_available(repo_path: &Path, head: &str) -> bool {
    let output = run_git(
        repo_path,
        &[
            "cat-file".to_owned(),
            "-e".to_owned(),
            format!("{head}^{{commit}}"),
        ],
        &CancellationToken::new(),
    )
    .await;
    output.is_ok_and(|output| output.status.success())
}

#[cfg(test)]
mod tests {
    use std::process::Command as ProcessCommand;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;
    use git_centola_types::{DiffRefs, ForgeKind, ReviewRequest};

    fn git(cwd: &Path, args: &[&str]) -> String {
        let output = ProcessCommand::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
            .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00+0000")
            .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00+0000")
            .output()
            .expect("git");
        assert!(
            output.status.success(),
            "git {:?}: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn fixture() -> (tempfile::TempDir, PathBuf, ReviewChanges) {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("repo");
        std::fs::create_dir(&root).expect("repo dir");
        git(&root, &["init", "--initial-branch=main"]);
        std::fs::write(root.join("a.txt"), "one\n").expect("write");
        git(&root, &["add", "a.txt"]);
        git(&root, &["commit", "-m", "Initial"]);
        let head = git(&root, &["rev-parse", "HEAD"]);
        let changes = ReviewChanges {
            forge: ForgeKind::GitLab,
            mr: ReviewRequest {
                iid: 7,
                title: "Feature".to_owned(),
                author: "Ada".to_owned(),
                source_branch: "feature".to_owned(),
                target_branch: "main".to_owned(),
                state: "opened".to_owned(),
                web_url: String::new(),
                updated_at: String::new(),
                draft: false,
                approved: false,
                approvals: 0,
                approvals_required: 0,
            },
            files: vec![ReviewFile {
                old_path: "a.txt".to_owned(),
                new_path: "a.txt".to_owned(),
                new_file: false,
                deleted_file: false,
                renamed_file: false,
                diff: "@@ -1 +1 @@\n one\n".to_owned(),
                binary: None,
                is_submodule: None,
            }],
            diff_refs: DiffRefs {
                base_sha: head.clone(),
                head_sha: head,
                start_sha: String::new(),
            },
            commit: None,
            compare: None,
        };
        (directory, root, changes)
    }

    fn provider(base: &str) -> StoredProvider {
        StoredProvider {
            id: "p1".to_owned(),
            base_url: format!("{base}/v1"),
            model: "test-model".to_owned(),
            context_window: 8192,
            max_tokens: 512,
            tool_result_chars: 0,
            ..StoredProvider::default()
        }
    }

    fn sse_comments_and_finish() -> String {
        [
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"add_comment","arguments":"{\"filePath\":\"a.txt\",\"body\":\"Looks fine\",\"severity\":\"info\",\"newLine\":1}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"id":"call_2","function":{"name":"finish_batch","arguments":"{}"}}]}}]}"#,
            "data: [DONE]",
            "",
        ]
        .join("\n")
    }

    fn sse_tool_calls(calls: &[(&str, &str, &str)]) -> String {
        let fragments: Vec<String> = calls
            .iter()
            .enumerate()
            .map(|(index, (id, name, args))| {
                format!(
                    r#"data: {{"choices":[{{"delta":{{"tool_calls":[{{"index":{index},"id":"{id}","function":{{"name":"{name}","arguments":{}}}}}]}}}}]}}"#,
                    serde_json::to_string(args).expect("args")
                )
            })
            .collect();
        let mut lines = fragments;
        lines.push("data: [DONE]".to_owned());
        lines.push(String::new());
        lines.join("\n")
    }

    async fn spawn_scripted_server(responses: Vec<String>) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr");
        let count = Arc::new(AtomicUsize::new(0));
        let tracker = count.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let index = tracker.fetch_add(1, Ordering::SeqCst);
                let responses = responses.clone();
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 65536];
                    let _ = socket.read(&mut buffer).await;
                    let delay = if index == 0 && responses.len() > 1 {
                        Some(Duration::from_millis(300))
                    } else {
                        None
                    };
                    if let Some(delay) = delay {
                        tokio::time::sleep(delay).await;
                    }
                    let body = responses
                        .get(index)
                        .cloned()
                        .unwrap_or_else(sse_comments_and_finish);
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        (format!("http://{address}"), count)
    }

    async fn spawn_scripted_http_server(
        responses: Vec<(u16, &'static str, String)>,
    ) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr");
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let captured = bodies.clone();
        tokio::spawn(async move {
            let mut index = 0usize;
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buffer = vec![0u8; 2 * 1024 * 1024];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                if let Some((_, body)) = request.split_once("\r\n\r\n") {
                    captured
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(body.to_owned());
                }
                let (status, content_type, body) = responses.get(index).cloned().unwrap_or((
                    200,
                    "text/event-stream",
                    sse_comments_and_finish(),
                ));
                index += 1;
                let reason = if status == 200 { "OK" } else { "Bad Request" };
                let response = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });
        (format!("http://{address}"), bodies)
    }

    fn json_comments_and_finish() -> String {
        let args = json!({
            "filePath": "a.txt",
            "body": "Looks fine",
            "severity": "info",
            "newLine": 1,
        })
        .to_string();
        json!({
            "choices": [{
                "message": {
                    "content": "",
                    "tool_calls": [
                        {
                            "id": "call_1",
                            "type": "function",
                            "function": { "name": "add_comment", "arguments": args }
                        },
                        {
                            "id": "call_2",
                            "type": "function",
                            "function": { "name": "finish_batch", "arguments": "{}" }
                        }
                    ]
                },
                "finish_reason": "tool_calls"
            }],
            "usage": { "prompt_tokens": 12, "completion_tokens": 8 }
        })
        .to_string()
    }

    /// Serves a truncated SSE body on the first streaming request and a plain
    /// JSON completion on the non-streaming retry, simulating a connection
    /// that drops mid-generation.
    async fn spawn_flaky_stream_server() -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr");
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let captured = bodies.clone();
        let mut index = 0usize;
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                index += 1;
                let captured = captured.clone();
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 65536];
                    let read = socket.read(&mut buffer).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                    let streaming = request.contains("\"stream\":true");
                    if let Some((_, request_body)) = request.split_once("\r\n\r\n") {
                        captured
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .push(request_body.to_owned());
                    }
                    let (content_type, body, declared_len) = if streaming {
                        let full = sse_comments_and_finish();
                        if index == 1 {
                            (
                                "text/event-stream",
                                full[..full.len() / 2].to_owned(),
                                full.len() + 64,
                            )
                        } else {
                            let len = full.len();
                            ("text/event-stream", full, len)
                        }
                    } else {
                        let body = json_comments_and_finish();
                        let len = body.len();
                        ("application/json", body, len)
                    };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {declared_len}\r\nConnection: close\r\n\r\n{body}"
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        (format!("http://{address}"), bodies)
    }

    async fn wait_done(manager: &ReviewManager, id: &str) -> ReviewJob {
        for _ in 0..100 {
            if let Some(job) = manager.status(id)
                && job.state != ReviewJobState::Running
            {
                return job;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("review did not finish");
    }

    #[tokio::test]
    async fn retries_when_the_stream_is_cut_off() {
        let (_directory, root, changes) = fixture();
        let (base, requests) = spawn_flaky_stream_server().await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;

        assert_eq!(done.state, ReviewJobState::Done, "{:?}", done.error);
        assert_eq!(done.comments.len(), 1);
        let requests = requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(
            requests.len(),
            2,
            "the dropped stream should be retried once"
        );
        assert!(requests[0].contains("\"stream\":true"));
        assert!(
            !requests[1].contains("\"stream\":true"),
            "the retry should fall back to a non-streaming request"
        );
    }

    #[tokio::test]
    async fn nudges_about_truncation_when_finish_reason_is_length() {
        let (_directory, root, changes) = fixture();
        let sse_no_tools = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"long reasoning prose that never calls a tool\"},",
            "\"finish_reason\":\"length\"}]}\n\n",
            "data: [DONE]\n\n",
            ""
        );
        let (base, _) = spawn_scripted_server(vec![
            sse_no_tools.to_owned(),
            sse_no_tools.to_owned(),
            sse_no_tools.to_owned(),
        ])
        .await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;
        assert_eq!(done.state, ReviewJobState::Paused);
        assert_eq!(done.stalled_batch, Some(1));

        // Nudge #1 was recorded inside the second request: it must explain the
        // truncation instead of telling the model it is repeating itself.
        let second = manager.log(&id, 1).expect("second prompt");
        assert!(
            second
                .text
                .contains("output token limit after 512 output tokens")
        );
        assert!(second.text.contains("call finish_batch"));
        assert!(
            !second.text.contains("You are repeating yourself"),
            "truncation nudge must replace the repetition nudge"
        );
    }

    #[tokio::test]
    async fn pauses_on_an_alternating_tool_loop() {
        let (_directory, root, changes) = fixture();
        let round_a = sse_tool_calls(&[("a", "search_code", r#"{"pattern":"alpha"}"#)]);
        let round_b = sse_tool_calls(&[("b", "search_code", r#"{"pattern":"beta"}"#)]);
        let mut responses = Vec::new();
        for _ in 0..8 {
            responses.push(round_a.clone());
            responses.push(round_b.clone());
        }
        let (base, _) = spawn_scripted_server(responses).await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;

        assert_eq!(
            done.state,
            ReviewJobState::Paused,
            "an ABAB tool-call cycle must be detected as a loop"
        );
        assert_eq!(done.stalled_batch, Some(1));
        assert!(
            done.trace.len() < 16,
            "the loop should be cut short, not run to the end"
        );
    }

    #[tokio::test]
    async fn pauses_on_a_wandering_tool_loop() {
        // The 2026-12-10 incident shape: the model kept rephrasing the same
        // search across rounds that never repeated in a short period. Every
        // exact tool call is unique, so seen_calls must fire and hint; and
        // once round signatures start closing a period > MAX_REPEAT_PERIOD
        // cycle, the occurrence cap must pause the batch.
        let (_directory, root, changes) = fixture();
        let calls = |id: &str, pattern: &str| sse_tool_calls(&[(id, "search_code", pattern)]);
        let responses = vec![
            calls("1", r#"{"pattern":"validateWidget_ID|validateId"}"#),
            calls(
                "2",
                r#"{"pattern":"Widget_ID.*validate|validate.*Widget_ID"}"#,
            ),
            calls("3", r#"{"pattern":"validateWidget_ID"}"#),
            calls(
                "4",
                r#"{"pattern":"validate.*Widget.*ID|Widget.*ID.*validate"}"#,
            ),
            calls("5", r#"{"pattern":"validateWidget_ID|validateId"}"#),
            calls("6", r#"{"pattern":"validateWidget_ID|validateId"}"#),
            calls("7", r#"{"pattern":"validateWidget_ID|validateId"}"#),
        ];
        let (base, _) = spawn_scripted_server(responses).await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;

        assert_eq!(
            done.state,
            ReviewJobState::Paused,
            "a rephrasing loop must be detected even when no period-≤3 cycle forms"
        );
        assert_eq!(done.stalled_batch, Some(1));
        // The duplicate hint must push toward finishing, not toward rephrasing.
        // Round 5 reuses round 1's pattern, so its hint is carried inside the
        // request for round 6 (prompt index 5).
        let sixth = manager.log(&id, 5).expect("sixth prompt");
        assert!(sixth.text.contains("Do not repeat it"));
        assert!(sixth.text.contains("already covered"));
        assert!(!sixth.text.contains("use different arguments"));
    }

    #[tokio::test]
    async fn finishes_after_a_wrapup_nudge_when_findings_are_in() {
        // The December 10 rev1a26027cc601 endgame: the occurrence cap fired
        // while comments were already on the table, and the model kept
        // re-running an exhausted search. Now the batch gets one wrap-up
        // nudge, and a further loop ends the batch as Done, not Paused.
        let (_directory, root, changes) = fixture();
        let comment =
            r#"{"filePath":"a.txt","body":"Naming issue","severity":"minor","newLine":1}"#;
        let exhausted = sse_tool_calls(&[("x", "search_code", r#"{"pattern":"gone"}"#)]);
        let responses = vec![
            sse_tool_calls(&[("c", "add_comment", comment)]),
            exhausted.clone(),
            exhausted.clone(),
            exhausted.clone(),
            exhausted.clone(),
            exhausted.clone(),
        ];
        let (base, requests) = spawn_scripted_http_server(
            responses
                .into_iter()
                .map(|body| (200u16, "text/event-stream", body))
                .collect(),
        )
        .await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;

        assert_eq!(
            done.state,
            ReviewJobState::Done,
            "one wrap-up nudge and the batch must end with its comments, not pause"
        );
        assert_eq!(done.stalled_batch, None);
        assert!(!done.comments.is_empty());
        // The wrap-up nudge rode in the last request before the scripted
        // server's default finish reply.
        let requests = requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            requests
                .last()
                .is_some_and(|body| body.contains("Wrap up now")),
            "the wrap-up nudge must be sent before the batch ends"
        );
    }

    #[tokio::test]
    async fn still_pauses_a_loop_without_findings() {
        // No comments on the table: a loop must still pause for a manual
        // resume rather than silently end an empty review as Done.
        let (_directory, root, changes) = fixture();
        let exhausted = sse_tool_calls(&[("x", "search_code", r#"{"pattern":"gone"}"#)]);
        let responses = vec![exhausted; 6];
        let (base, _) = spawn_scripted_http_server(
            responses
                .into_iter()
                .map(|body| (200u16, "text/event-stream", body))
                .collect(),
        )
        .await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;

        assert_eq!(done.state, ReviewJobState::Paused);
        assert_eq!(done.stalled_batch, Some(1));
        assert!(done.comments.is_empty());
    }

    #[tokio::test]
    async fn wraps_up_after_the_round_cap_even_without_repeats() {
        // A slowly morphing loop keeps every round unique, so the signature
        // guards never fire; the round cap must still end the batch. Capped
        // rounds are report-or-finish: tool_choice "required" + the nudge,
        // with read/search refused — and the banked comment survives.
        let (_directory, root, changes) = fixture();
        let comment =
            r#"{"filePath":"a.txt","body":"Naming issue","severity":"minor","newLine":1}"#;
        let mut responses = vec![sse_tool_calls(&[("c", "add_comment", comment)])];
        for round in 1..MAX_BATCH_ROUNDS {
            responses.push(sse_tool_calls(&[(
                "s",
                "search_code",
                Box::leak(format!(r#"{{"pattern":"needle{round}.x"}}"#).into_boxed_str()),
            )]));
        }
        // After the cap the model reports one more finding, then finishes.
        // Fixture default max_comments=1, so the capped report is rejected
        // with a "comment limit" result — the batch still finishes Done.
        responses.push(sse_tool_calls(&[("f", "finish_batch", "{}")]));
        let (base, _) = spawn_scripted_server(responses).await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;

        assert_eq!(
            done.state,
            ReviewJobState::Done,
            "the capped batch reports and finishes instead of pausing"
        );
        assert_eq!(done.stalled_batch, None);
        assert_eq!(done.comments.len(), 1);
        assert_eq!(
            done.trace.len(),
            MAX_BATCH_ROUNDS + 1,
            "the capped round executes its finish_batch call"
        );
        assert_eq!(done.prompts.len(), MAX_BATCH_ROUNDS + 1);
        // The first capped request carried the report-or-finish nudge and the
        // forced tool choice; every earlier round kept "auto".
        let capped_prompt = manager.log(&id, MAX_BATCH_ROUNDS).expect("capped prompt");
        assert!(capped_prompt.text.contains("round limit"));
        assert!(
            capped_prompt.text.contains("\"tool_choice\": \"required\"")
                || capped_prompt.text.contains("\"tool_choice\":\"required\""),
            "capped rounds must force a tool call, not disable tools"
        );
        assert!(
            manager
                .log(&id, 0)
                .expect("first prompt")
                .text
                .contains("\"tool_choice\": \"auto\"")
                || manager
                    .log(&id, 0)
                    .expect("first prompt")
                    .text
                    .contains("\"tool_choice\":\"auto\""),
            "earlier rounds keep tool_choice auto"
        );
    }

    #[tokio::test]
    async fn capped_prose_round_ends_with_banked_findings() {
        // rev1a2618177971 regression: the capped round answered a 3k-char text
        // summary while its findings sat unreported, and the old implementation
        // discarded the response end ended the batch empty. Now prose burns a
        // capped round; after MAX_CAPPED_ROUNDS the batch ends with whatever
        // is banked — never "Done" with nothing.
        let (_directory, root, changes) = fixture();
        let comment =
            r#"{"filePath":"a.txt","body":"Naming issue","severity":"minor","newLine":1}"#;
        let mut responses = vec![sse_tool_calls(&[("c", "add_comment", comment)])];
        for round in 1..MAX_BATCH_ROUNDS {
            responses.push(sse_tool_calls(&[(
                "s",
                "search_code",
                Box::leak(format!(r#"{{"pattern":"needle{round}.x"}}"#).into_boxed_str()),
            )]));
        }
        // Post-cap: prose (despite tool_choice required), then prose again.
        let prose = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"## Review Summary\\n\\nthe export function is broken\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
            ""
        );
        responses.push(prose.to_owned());
        responses.push(prose.to_owned());
        let (base, _) = spawn_scripted_server(responses).await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;

        assert_eq!(done.state, ReviewJobState::Done);
        assert_eq!(
            done.comments.len(),
            1,
            "the banked comment must survive the capped ending"
        );
        assert!(
            done.trace
                .iter()
                .all(|step| step.tool != "read_file" || !step.result.contains("refused")),
            "no read_file was called here at all"
        );
    }

    #[tokio::test]
    async fn capped_round_refuses_exploration_without_running_it() {
        // In a report-or-finish round the model still reaches for search_code:
        // the engine refuses it in-process (no git, no scripted-server hit —
        // the scripted responses only cover the rounds the model earns).
        let (_directory, root, changes) = fixture();
        let comment =
            r#"{"filePath":"a.txt","body":"Naming issue","severity":"minor","newLine":1}"#;
        let mut responses = vec![sse_tool_calls(&[("c", "add_comment", comment)])];
        for round in 1..MAX_BATCH_ROUNDS {
            responses.push(sse_tool_calls(&[(
                "s",
                "search_code",
                Box::leak(format!(r#"{{"pattern":"needle{round}.x"}}"#).into_boxed_str()),
            )]));
        }
        // Post-cap: more searching (refused), then finish.
        responses.push(sse_tool_calls(&[(
            "s",
            "search_code",
            r#"{"pattern":"again"}"#,
        )]));
        responses.push(sse_tool_calls(&[("f", "finish_batch", "{}")]));
        let (base, _) = spawn_scripted_server(responses).await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;

        assert_eq!(done.state, ReviewJobState::Done);
        let capped = done
            .trace
            .iter()
            .rev()
            .find(|step| step.tool == "search_code")
            .expect("capped search");
        assert!(
            capped.result.contains("round limit"),
            "the capped search must be refused in-process, got: {}",
            capped.result
        );
    }

    #[test]
    fn batch_limits_hit_boundaries() {
        assert!(batch_limits_hit(MAX_BATCH_ROUNDS, 0));
        assert!(!batch_limits_hit(MAX_BATCH_ROUNDS - 1, 0));
        assert!(batch_limits_hit(0, MAX_BATCH_LLM_MS));
        assert!(!batch_limits_hit(0, MAX_BATCH_LLM_MS - 1));
    }

    #[tokio::test]
    async fn refuses_searches_after_the_no_match_budget() {
        // The rev1a25f8b8a211 attractor: searches keep coming back empty.
        // After MAX_EMPTY_SEARCHES misses the engine refuses further searches
        // WITHOUT running them (trace proves git never ran), and the batch
        // wraps up with the comment that was already on the table.
        let (_directory, root, changes) = fixture();
        let comment =
            r#"{"filePath":"a.txt","body":"Naming issue","severity":"minor","newLine":1}"#;
        let miss = |i: usize| {
            sse_tool_calls(&[(
                "m",
                "search_code",
                Box::leak(format!(r#"{{"pattern":"nothing_here{i}"}}"#).into_boxed_str()),
            )])
        };
        // Round 1 adds a comment, rounds 2..=9 run misses with MUTATING
        // patterns (each round unique — the wandering shape the signature
        // guards cannot see), round 10 issues two more searches that must be
        // refused, then the model follows the refusal text and the scripted
        // server closes with a finish reply.
        let mut responses = vec![sse_tool_calls(&[("c", "add_comment", comment)])];
        for i in 1..=MAX_EMPTY_SEARCHES {
            responses.push(miss(i));
        }
        responses.push(sse_tool_calls(&[
            ("m9", "search_code", r#"{"pattern":"nothing_here2"}"#),
            ("m10", "search_code", r#"{"pattern":"nothing_here3"}"#),
        ]));
        responses.push(sse_comments_and_finish());
        let (base, _) = spawn_scripted_server(responses).await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;

        assert_eq!(
            done.state,
            ReviewJobState::Done,
            "the batch wraps up with its comment once searches are refused"
        );
        assert_eq!(done.stalled_batch, None);
        assert_eq!(done.comments.len(), 1);
        // Exactly MAX_EMPTY_SEARCHES miss results ever entered the trace; the
        // two post-budget searches were refused (budget text, sub-ms).
        let misses = done
            .trace
            .iter()
            .filter(|step| step.result.starts_with("(no matches for "))
            .count();
        assert_eq!(misses, MAX_EMPTY_SEARCHES);
        let refusals = done
            .trace
            .iter()
            .filter(|step| step.result.contains("search budget"))
            .count();
        assert_eq!(refusals, 2, "post-budget searches must be refused");
        for step in done
            .trace
            .iter()
            .filter(|step| step.result.contains("search budget"))
        {
            assert_eq!(step.duration_ms, 0, "refused searches must not run git");
        }
        // The refusal text rode the request for the following round.
        let final_prompt = manager.log(&id, 10).expect("last prompt");
        assert!(final_prompt.text.contains("search budget"));
    }

    #[tokio::test]
    async fn still_searches_when_the_results_are_hits() {
        // Negative control: a healthy review searching successfully must never
        // see the budget. search_code never returns "(no matches", so the
        // counter stays at zero no matter how many searches run.
        let (_directory, root, changes) = fixture();
        let hits = sse_tool_calls(&[("h", "search_code", r#"{"pattern":"fn main"}"#)]);
        let responses = vec![hits; 12];
        let (base, _) = spawn_scripted_server(responses).await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;
        assert_eq!(
            done.state,
            ReviewJobState::Paused,
            "scripted server runs out of responses - 12 loop hits still hit the repeat guard"
        );
        assert_eq!(done.stalled_batch, Some(1));
        assert!(
            !done
                .trace
                .iter()
                .any(|step| step.result.contains("search budget")),
            "hit results never trip the no-match budget"
        );
    }

    #[tokio::test]
    async fn refuses_typo_reads_after_the_budget() {
        // The rev1a2618177971 attractor: 31 read_file failures across 17
        // spellings of one path, every failure carrying a "did you mean" with
        // the exact real path, and the model kept inventing new mangles. A
        // genuinely new path is always tried; close variants of an already
        // failed path are refused once the budget burns.
        let (_directory, root, changes) = fixture();
        let comment =
            r#"{"filePath":"a.txt","body":"Naming issue","severity":"minor","newLine":1}"#;
        let mangle = |n: usize| {
            let path = format!("b.txx{n}");
            sse_tool_calls(&[(
                "r",
                "read_file",
                Box::leak(format!(r#"{{"path":"{path}"}}"#).into_boxed_str()),
            )])
        };
        let mut responses = vec![sse_tool_calls(&[("c", "add_comment", comment)])];
        for n in 0..(MAX_TYPO_READ_RETRIES + 3) {
            responses.push(mangle(n));
        }
        responses.push(sse_tool_calls(&[("f", "finish_batch", "{}")]));
        let (base, _) = spawn_scripted_server(responses).await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;

        assert_eq!(done.state, ReviewJobState::Done);
        let refusals = done
            .trace
            .iter()
            .filter(|step| step.result.contains("read budget"))
            .count();
        assert_eq!(
            refusals, 2,
            "free read + 4 budget burns, then 2 in-process refusals"
        );
        let executed = done
            .trace
            .iter()
            .filter(|step| step.tool == "read_file" && !step.result.contains("read budget"))
            .count();
        assert_eq!(
            executed, 5,
            "the first read is free and the next 4 burn the budget before refusals start"
        );
    }

    #[tokio::test]
    async fn runs_a_review_and_persists_the_session() {
        let (_directory, root, changes) = fixture();
        let (base, _) = spawn_scripted_server(vec![sse_comments_and_finish()]).await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes.clone(),
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let job = wait_done(&manager, &id).await;
        assert_eq!(job.state, ReviewJobState::Done);
        assert_eq!(job.comments.len(), 1);
        assert_eq!(job.comments[0].file_path, "a.txt");
        assert_eq!(job.comments[0].status, ReviewCommentStatus::Pending);
        assert_eq!(job.comments[0].new_line, Some(1));
        assert_eq!(job.prompts.len(), 1);
        assert!(job.prompts[0].text.is_empty(), "status strips prompt text");
        assert!(
            job.prompts[0]
                .prompt_tokens
                .is_some_and(|tokens| tokens > 0)
        );
        assert!(job.prompts[0].usage_estimated);

        let full = manager.log(&id, 0).expect("full prompt");
        assert!(full.text.contains("\"tools\""));
        assert!(full.text.contains("add_comment"));
        assert_eq!(full.segments.len(), 0);

        let sessions = manager.list_sessions(&root);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].state, ReviewJobState::Done);
        assert_eq!(sessions[0].comment_count, 1);

        let view = manager.load_session(&root, &id).expect("view");
        assert_eq!(view.changes.files.len(), 1);
        assert_eq!(view.job.state, ReviewJobState::Done);

        let sessions_dir = root.join("sessions");
        let raw_session = std::fs::read_to_string(sessions_dir.join(format!("{id}.json")))
            .expect("stored session");
        assert!(
            !raw_session.contains("\"prompts\""),
            "prompts must live in the journal"
        );
        assert!(sessions_dir.join(format!("{id}.prompts.jsonl")).exists());
        let restarted = ReviewManager::new(sessions_dir);
        let journaled = restarted.log(&id, 0).expect("journal prompt");
        assert!(journaled.text.contains("\"tools\""));
        assert_eq!(restarted.list_sessions(&root).len(), 1);

        let mut comments = view.job.comments.clone();
        comments[0].status = ReviewCommentStatus::Approved;
        comments[0].body = "Edited".to_owned();
        assert!(manager.save_comments(&root, &id, &comments));
        let view = manager.load_session(&root, &id).expect("view");
        assert_eq!(view.job.comments[0].status, ReviewCommentStatus::Approved);
        assert_eq!(view.job.comments[0].body, "Edited");

        comments[0].status = ReviewCommentStatus::Pending;
        comments[0].hidden = true;
        assert!(manager.save_comments(&root, &id, &comments));
        let view = manager.load_session(&root, &id).expect("view");
        assert_eq!(view.job.comments[0].status, ReviewCommentStatus::Pending);
        assert!(view.job.comments[0].hidden);

        assert!(manager.delete(&root, &id));
        assert!(manager.list_sessions(&root).is_empty());
    }

    #[tokio::test]
    async fn prepends_the_configured_prefix_to_generated_comments() {
        let (_directory, root, changes) = fixture();
        let (base, _) = spawn_scripted_server(vec![sse_comments_and_finish()]).await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let rule = ReviewRule {
            comment_prefix: "[AI] ".to_owned(),
            ..ReviewRule::default()
        };
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                Some(rule),
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;
        assert_eq!(done.state, ReviewJobState::Done, "{:?}", done.error);
        assert_eq!(done.comments.len(), 1);
        assert_eq!(done.comments[0].body, "[AI] Looks fine");
    }

    #[tokio::test]
    async fn live_settings_changes_update_the_comment_prefix() {
        let (_directory, root, changes) = fixture();
        let (base, _) = spawn_scripted_server(vec![
            sse_comments_and_finish(),
            sse_tool_calls(&[("call_2", "finish_batch", "{}")]),
        ])
        .await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        assert!(manager.set_comment_prefix(&id, "[AI] "));
        let done = wait_done(&manager, &id).await;
        assert_eq!(done.state, ReviewJobState::Done, "{:?}", done.error);
        assert_eq!(done.comments.len(), 1);
        assert_eq!(done.comments[0].body, "[AI] Looks fine");
    }

    #[tokio::test]
    async fn pauses_and_resumes_at_the_saved_checkpoint() {
        let (_directory, root, changes) = fixture();
        let (base, _) = spawn_scripted_server(vec![
            sse_tool_calls(&[("call_2", "finish_batch", "{}")]),
            sse_tool_calls(&[("call_3", "finish_batch", "{}")]),
        ])
        .await;
        let sessions = root.join("sessions");
        let manager = ReviewManager::new(sessions.clone());
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(manager.pause(&id));
        for _ in 0..50 {
            if manager
                .status(&id)
                .is_some_and(|job| job.state == ReviewJobState::Paused)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(
            manager.status(&id).map(|job| job.state),
            Some(ReviewJobState::Paused)
        );
        // A fresh manager (as after an app restart) rebuilds the job from disk.
        let restarted = ReviewManager::new(sessions);
        let resumed = restarted
            .resume(&root, &id, &provider, "")
            .expect("resume from disk");
        assert_eq!(resumed.state, ReviewJobState::Running);
        let done = wait_done(&restarted, &id).await;
        assert_eq!(done.state, ReviewJobState::Done);
    }

    #[tokio::test]
    async fn resumes_from_a_logged_step() {
        let (_directory, root, changes) = fixture();
        let (base, _) = spawn_scripted_server(vec![
            sse_tool_calls(&[(
                "call_1",
                "add_comment",
                r#"{"filePath":"a.txt","body":"Looks fine","severity":"info","newLine":1}"#,
            )]),
            sse_tool_calls(&[("call_2", "finish_batch", "{}")]),
            sse_tool_calls(&[("call_3", "finish_batch", "{}")]),
        ])
        .await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;
        assert_eq!(done.state, ReviewJobState::Done);
        assert_eq!(done.prompts.len(), 2);
        assert_eq!(done.comments.len(), 1);

        let resumed = manager
            .resume_at_step(&root, &id, 0, &provider, "")
            .expect("resume from step");
        assert_eq!(resumed.state, ReviewJobState::Running);
        let done = wait_done(&manager, &id).await;
        assert_eq!(done.state, ReviewJobState::Done);
        assert_eq!(done.comments.len(), 1, "comments survive a step resume");
        assert!(done.prompts.iter().any(|prompt| prompt.step == 1));
    }

    #[tokio::test]
    async fn trace_keeps_the_full_tool_result() {
        let (_directory, root, mut changes) = fixture();
        std::fs::write(root.join("b.txt"), "alpha\nbeta\ngamma\n").expect("write");
        git(&root, &["add", "b.txt"]);
        git(&root, &["commit", "-m", "Add b"]);
        changes.diff_refs.head_sha = git(&root, &["rev-parse", "HEAD"]);
        let (base, _) = spawn_scripted_server(vec![
            sse_tool_calls(&[("call_1", "read_file", r#"{"path":"b.txt"}"#)]),
            sse_tool_calls(&[("call_2", "finish_batch", "{}")]),
        ])
        .await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;
        assert_eq!(done.state, ReviewJobState::Done);
        let trace = done
            .trace
            .iter()
            .find(|trace| trace.tool == "read_file")
            .expect("read_file trace");
        assert_eq!(trace.result, "alpha\nbeta\ngamma\n");
        assert_eq!(trace.result_summary, "alpha");
    }

    #[test]
    fn snapshots_the_review_system_prompt() {
        let (_directory, _root, changes) = fixture();
        let prompt = build_system_prompt(&ReviewRule::default(), &changes, &changes.files, 1, 1);
        insta::assert_snapshot!(prompt);
    }

    #[test]
    fn snapshots_the_stored_review_session() {
        let (_directory, _root, changes) = fixture();
        let session = StoredReviewSession {
            id: "revtest".to_owned(),
            repo_path: PathBuf::from("/tmp/repo"),
            created_at: 1,
            updated_at: 2,
            changes,
            rule: ReviewRule::default(),
            provider_id: Some("p1".to_owned()),
            budget: 4096,
            token_drift: 1.0,
            batches: vec![vec![0]],
            batch_index: 0,
            checkpoint: None,
            job: ReviewJob {
                id: "revtest".to_owned(),
                state: ReviewJobState::Paused,
                batch_index: 1,
                batch_total: 1,
                batch_step: 1,
                trace: Vec::new(),
                prompts: Vec::new(),
                llm_duration_ms: 0,
                comments: vec![ReviewComment {
                    id: "c1".to_owned(),
                    file_path: "a.txt".to_owned(),
                    old_line: None,
                    new_line: Some(1),
                    severity: git_centola_types::ReviewSeverity::Warning,
                    body: "Check this".to_owned(),
                    status: ReviewCommentStatus::Pending,
                    stage: ReviewCommentStage::Parsed,
                    hidden: false,
                    discussion_id: None,
                    error: None,
                }],
                error: None,
                stalled_batch: None,
            },
        };
        let stored = to_stored_session(&session).expect("stored");
        insta::assert_json_snapshot!(stored);
    }

    #[test]
    fn detects_loops_and_builds_nudges() {
        let calls = vec![
            ToolCall {
                id: "1".to_owned(),
                name: "read_file".to_owned(),
                args: json!({ "path": "a.txt" }),
            },
            ToolCall {
                id: "2".to_owned(),
                name: "git_log".to_owned(),
                args: json!({}),
            },
        ];
        assert_eq!(
            round_signature(&calls),
            "git_log\u{0}{}\u{1}read_file\u{0}{\"path\":\"a.txt\"}",
            "signature sorts by call"
        );
        assert!(looks_repeated(
            "the same words repeated over and over again",
            "the same words repeated over and over again"
        ));
        assert!(!looks_repeated("first finding", "a different finding"));
        assert!(nudge_message(true, 1).starts_with("You are repeating yourself"));
        assert!(nudge_message(false, 0).contains("not reported anything"));
        assert!(nudge_message(false, 2).contains("without calling finish_batch"));
    }

    #[test]
    fn detects_periodic_round_loops() {
        let cycle = |signatures: &[&str]| -> VecDeque<String> {
            signatures.iter().map(|value| (*value).to_owned()).collect()
        };

        let repeats = MAX_REPEAT_ROUNDS + 1;
        let repeated = |block: &[&str]| -> VecDeque<String> {
            let mut values = Vec::new();
            for _ in 0..repeats {
                values.extend_from_slice(block);
            }
            cycle(&values)
        };

        assert!(repeats_cycle(&repeated(&["A"])));
        assert!(
            repeats_cycle(&repeated(&["A", "B"])),
            "an ABAB alternation is a loop even though no two consecutive rounds match"
        );
        assert!(repeats_cycle(&repeated(&["A", "B", "C"])));

        assert!(!repeats_cycle(&cycle(&["A", "B", "A", "B", "A"])));
        assert!(!repeats_cycle(&cycle(&[
            "A", "B", "C", "D", "A", "B", "C", "E"
        ])));
        assert!(!repeats_cycle(&cycle(&["A", "B", "A", "B", "A", "B"])));

        // Wandering cycles whose period exceeds MAX_REPEAT_PERIOD escape
        // repeats_cycle; the occurrence cap on the same window is what
        // stops them: the window holds MAX_REPEAT_PERIOD * (MAX_REPEAT_ROUNDS
        // + 1) = 12 signatures, so a period-4 cycle trips the cap on its
        // 13th round.
        let slow: VecDeque<String> = cycle(&["A", "B", "C", "D", "A", "B", "C", "D", "A"]);
        assert!(!repeats_cycle(&slow));
        assert_eq!(
            signature_occurrences(&slow),
            MAX_SIGNATURE_OCCURRENCES,
            "at the cap, not yet over it: the next three rounds trip it"
        );
        let mut caught = slow.clone();
        caught.push_back("B".to_owned());
        caught.push_back("C".to_owned());
        caught.push_back("D".to_owned());
        caught.push_back("A".to_owned());
        assert!(
            signature_occurrences(&caught) > MAX_SIGNATURE_OCCURRENCES,
            "a period that no repeats_cycle window covers is caught by the cap"
        );
        assert!(
            signature_occurrences(&cycle(&["A", "B", "C", "D", "E", "F"]))
                <= MAX_SIGNATURE_OCCURRENCES,
            "fresh signatures must not trip the occurrence cap"
        );
    }

    #[test]
    fn request_tokens_count_the_tool_schema() {
        let messages = vec![ChatMessage {
            role: "user".to_owned(),
            content: "review this".to_owned(),
            tool_call_id: None,
            tool_calls: Vec::new(),
        }];
        assert!(tools_tokens() > 0);
        assert_eq!(
            request_tokens(&messages),
            messages_tokens(&messages) + tools_tokens() + REQUEST_OVERHEAD_TOKENS
        );
    }

    #[test]
    fn caps_unlimited_tool_results_to_the_context() {
        let mut provider = provider("http://example");
        provider.context_window = 8192;
        provider.tool_result_chars = 0;
        let cap = (8192.0 * TOOL_RESULT_CONTEXT_FRACTION * CHARS_PER_TOKEN) as usize;
        assert_eq!(tool_result_limit(&provider), cap);
        provider.tool_result_chars = 4096;
        assert_eq!(tool_result_limit(&provider), 4096);
    }

    #[test]
    fn prunes_a_large_recent_tool_result() {
        let mut messages = vec![
            ChatMessage {
                role: "system".to_owned(),
                content: "rules".to_owned(),
                tool_call_id: None,
                tool_calls: Vec::new(),
            },
            ChatMessage {
                role: "user".to_owned(),
                content: "review".to_owned(),
                tool_call_id: None,
                tool_calls: Vec::new(),
            },
            ChatMessage {
                role: "assistant".to_owned(),
                content: String::new(),
                tool_call_id: None,
                tool_calls: vec![ToolCall {
                    id: "call_1".to_owned(),
                    name: "read_file".to_owned(),
                    args: json!({ "path": "a.txt" }),
                }],
            },
            ChatMessage {
                role: "tool".to_owned(),
                content: "x".repeat(100_000),
                tool_call_id: Some("call_1".to_owned()),
                tool_calls: Vec::new(),
            },
        ];
        let budget = 500;
        assert!(messages_tokens(&messages) > budget);
        assert!(prune_messages(&mut messages, budget));
        assert!(messages_tokens(&messages) <= budget);
        assert!(messages[3].content.contains("condensed"));
    }

    #[tokio::test]
    async fn retries_after_context_overflow_and_shrinks_the_prompt() {
        let (_directory, root, mut changes) = fixture();
        changes.files[0].diff = "x".repeat(40_000);
        let overflow = r#"{"error":{"code":400,"message":"request (9000 tokens) exceeds the available context size (8192 tokens), try increasing it","type":"exceed_context_size_error","n_prompt_tokens":9000,"n_ctx":8192}}"#.to_owned();
        let (base, bodies) = spawn_scripted_http_server(vec![
            (400, "application/json", overflow),
            (
                200,
                "text/event-stream",
                sse_tool_calls(&[("call_2", "finish_batch", "{}")]),
            ),
        ])
        .await;
        let manager = ReviewManager::new(root.join("sessions"));
        let mut provider = provider(&base);
        provider.context_window = 8192;
        provider.max_tokens = 512;
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let done = wait_done(&manager, &job.id).await;
        assert_eq!(done.state, ReviewJobState::Done, "{:?}", done.error);

        let bodies = bodies
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(bodies.len() >= 2, "expected an overflow retry");
        let first = messages_from_prompt(&bodies[0]).expect("first request");
        let second = messages_from_prompt(&bodies[1]).expect("second request");
        assert!(
            messages_tokens(&second) < messages_tokens(&first),
            "retry must shrink the prompt: {} -> {}",
            messages_tokens(&first),
            messages_tokens(&second)
        );
        let ceiling =
            provider.context_window as usize - provider.max_tokens as usize - SAFETY_MARGIN_TOKENS;
        assert!(
            messages_tokens(&second) + tools_tokens() <= ceiling,
            "retry prompt {} + tools {} exceeds {ceiling}",
            messages_tokens(&second),
            tools_tokens()
        );
    }

    #[tokio::test]
    async fn export_keeps_the_model_input_that_status_strips() {
        let (_directory, root, changes) = fixture();
        let (base, _) =
            spawn_scripted_server(vec![sse_tool_calls(&[("call_1", "finish_batch", "{}")])]).await;
        let manager = ReviewManager::new(root.join("sessions"));
        let provider = provider(&base);
        let job = manager
            .start(
                root.clone(),
                changes,
                &provider,
                "",
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("start");
        let id = job.id.clone();
        let done = wait_done(&manager, &id).await;
        assert_eq!(done.state, ReviewJobState::Done, "{:?}", done.error);

        let lean = manager.status(&id).expect("status");
        assert!(lean.prompts.iter().all(|prompt| prompt.text.is_empty()));

        let exported = manager.export(&id).expect("export");
        assert!(!exported.prompts.is_empty());
        assert!(
            exported
                .prompts
                .iter()
                .any(|prompt| !prompt.text.is_empty()),
            "export must include the model input text"
        );
    }
}

use super::*;

pub(super) const BATCH_BUDGET_FRACTION: f64 = 0.5;
pub(super) const OUTPUT_RESERVE_FRACTION: f64 = 0.25;
pub(super) const MAX_CONTEXT_RETRIES: usize = 3;
pub(super) const MAX_STREAM_RETRIES: usize = 3;
pub(super) const STREAM_RETRY_BASE_DELAY: Duration = Duration::from_millis(500);
pub(super) const SAFETY_MARGIN_TOKENS: usize = 512;
pub(super) const REQUEST_OVERHEAD_TOKENS: usize = 256;
pub(super) const TOOL_RESULT_CONTEXT_FRACTION: f64 = 0.25;
pub(super) const CHARS_PER_TOKEN: f64 = 3.5;
pub(super) const MAX_NUDGES: u32 = 2;
pub(super) const MAX_LIVE_JOBS: usize = 20;
/// After a loop guard fires, the model gets this many chances to wrap the
/// batch up (report the findings it already has or call `finish_batch`)
/// before the batch is paused for manual resume.
pub(super) const MAX_WRAPUP_NUDGES: u32 = 1;
/// Sent when the loop guard fires: the round contributed nothing the model
/// has not already seen, so re-searching is pointless.
pub(super) const WRAPUP_NUDGE: &str = "The review is looping: the last rounds repeated tool calls that already ran. Wrap up now: if you found anything not yet reported, call add_comment for it; otherwise call finish_batch to end the batch.";
/// Tool rounds (LLM turns) a single batch may run before it is wrapped up.
/// Signature guards already cut repeating loops; this caps slowly morphing
/// loops whose rounds never repeat, bounding the worst case a batch can burn.
/// Generous on purpose: a healthy batch stays under ~15 rounds.
pub(super) const MAX_BATCH_ROUNDS: usize = 40;
/// LLM busy time a single batch may accumulate before it is wrapped up. Round
/// counting alone cannot bound a batch whose rounds are slow (long generations,
/// slow tools); this mirrors what a stalled review actually costs on a local
/// server.
pub(super) const MAX_BATCH_LLM_MS: u64 = 15 * 60 * 1000;
/// Report-or-finish rounds a batch may run after its round/time limits hit:
/// `tool_choice: "required"` forces a tool call and read/search are refused,
/// so the model must add_comment or finish_batch. Rounds that answer in prose
/// (or that keep re-reporting) burn one each; past this the batch ends with
/// whatever findings are banked.
pub(super) const MAX_CAPPED_ROUNDS: u32 = 3;
/// Sent on every round after the batch limits hit: the model must report or
/// finish — read/search calls are refused by the engine, so prose answers can
/// no longer carry findings nowhere. Wording validated live: with
/// tool_choice "required" the model emits add_comment immediately.
pub(super) const ROUND_LIMIT_NUDGE: &str = "The batch reached its round limit. Do not run more read_file, search_code, or list_files calls — they are refused now. Call add_comment now for each finding you have not reported yet (file, line, description), then call finish_batch to end the batch.";

/// Maximum number of `search_code` calls that return no matches before the
/// batch stops executing further searches. Code that exists matches within a
/// couple of searches (the changed files reference it); a string of zero-result
/// searches is the 224-round rev1a25f8b8a211 attractor — the model hunting a
/// method that is not in the repository at all. Refusing to run git at all is
/// the only prevention that survives `prune_messages` condensing the earlier
/// rounds and that a settled loop cannot argue with.
pub(super) const MAX_EMPTY_SEARCHES: usize = 8;

/// Tool result for a `search_code` call refused by the no-match budget.
pub(super) fn empty_search_budget_output() -> String {
    format!(
        "(search budget: {MAX_EMPTY_SEARCHES} searches in this batch already returned no matches. Searching again — this or any other pattern — will not help: the code you are looking for is not in this repository. Inspect the listed files with read_file, or call finish_batch to end the batch.)"
    )
}

/// Failed `read_file` calls per path family before typo-neighbours of already
/// failed paths are refused. A fresh failure is always allowed regardless of
/// the budget — only close spellings of paths that already failed get cut, so
/// a correct path can never be blocked by this.
pub(super) const MAX_TYPO_READ_RETRIES: usize = 4;

/// True when `candidate` is a typo-shaped variant of `failed`: the same
/// normalisation `path_suggestions` uses (`review_tools::normalize_path`) plus
/// a bounded edit distance. `com/example/app` vs `com.example.app` compares
/// equal; `ReportExport.java` is `distance<=4` from its 17 incident
/// mangles; `ReportExportForm.tsx` (a real file) is much farther.
pub(super) fn is_close_path_typos(target: &str, candidate: &str) -> bool {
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
pub(super) fn was_suggested(candidate: &str, failed_paths: &[(String, String)]) -> bool {
    failed_paths
        .iter()
        .any(|(_, result)| result.contains(candidate))
}

/// Bounded Levenshtein copy (shared with `path_suggestions`): `None` when the
/// distance provably exceeds `limit`.
pub(super) fn bounded_levenshtein(a: &str, b: &str, limit: usize) -> Option<usize> {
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
pub(super) fn typo_read_budget_output(failed_reads: &[(String, String)]) -> String {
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
pub(super) fn typo_read_blocked(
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
pub(super) fn capped_round_refusal() -> String {
    "(round limit: exploration is over — read_file, search_code, list_files, git_log and show_commit are refused for the rest of this batch. Call add_comment for each finding you have not reported (file, line, description), then call finish_batch.)".to_owned()
}

/// True when a batch has spent its round or LLM-time allowance and must move
/// to its report-or-finish rounds.
pub(super) fn batch_limits_hit(round: usize, llm_ms: u64) -> bool {
    round >= MAX_BATCH_ROUNDS || llm_ms >= MAX_BATCH_LLM_MS
}

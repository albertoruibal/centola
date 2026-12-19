pub const MAX_WRAPUP_NUDGES: u32 = 1;
pub const MAX_BATCH_ROUNDS: usize = 40;
pub const MAX_BATCH_LLM_MS: u64 = 15 * 60 * 1000;
pub const MAX_CAPPED_ROUNDS: u32 = 3;
pub const MAX_EMPTY_SEARCHES: usize = 8;
pub const MAX_TYPO_READ_RETRIES: usize = 4;
pub const MAX_LIVE_JOBS: usize = 20;

pub fn empty_search_budget_output() -> String {
    format!(
        "(search budget: {MAX_EMPTY_SEARCHES} searches in this batch already returned no matches. Searching again — this or any other pattern — will not help: the code you are looking for is not in this repository. Inspect the listed files with read_file, or call finish_batch to end the batch.)"
    )
}

pub fn is_close_path_typos(target: &str, candidate: &str) -> bool {
    let (a, b) = (
        crate::agent::tools::normalize_path(target),
        crate::agent::tools::normalize_path(candidate),
    );
    if a == b {
        return true;
    }
    crate::agent::tools::bounded_levenshtein(&a, &b, 4).is_some()
}

pub fn was_suggested(candidate: &str, failed_paths: &[(String, String)]) -> bool {
    failed_paths
        .iter()
        .any(|(_, result)| result.contains(candidate))
}

pub fn typo_read_budget_output(failed_reads: &[(String, String)]) -> String {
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

pub fn typo_read_blocked(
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

pub fn capped_round_refusal() -> String {
    "(round limit: exploration is over — read_file, search_code, list_files, git_log and show_commit are refused for the rest of this batch. Call add_comment for each finding you have not reported (file, line, description), then call finish_batch.)".to_owned()
}

pub fn batch_limits_hit(round: usize, llm_ms: u64) -> bool {
    round >= MAX_BATCH_ROUNDS || llm_ms >= MAX_BATCH_LLM_MS
}

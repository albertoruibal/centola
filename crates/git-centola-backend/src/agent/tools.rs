use std::collections::HashMap;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::BackendError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

impl ToolDefinition {
    /// The OpenAI-compatible function-tool schema for this definition.
    pub fn native_json(&self) -> Value {
        serde_json::json!({
            "type": "function",
            "function": {
                "name": self.name,
                "description": self.description,
                "parameters": self.parameters,
            }
        })
    }
}

/// The shared `finish_batch` tool used by the batch harnesses.
pub fn finish_batch_tool(subject: &str) -> ToolDefinition {
    ToolDefinition {
        name: "finish_batch".to_owned(),
        description: format!("Finish this batch of the {subject}."),
        parameters: serde_json::json!({
            "type": "object",
            "properties": {},
            "required": []
        }),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub args: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
}

/// Native tool schemas plus their estimated token cost, computed once per run
/// (or per batch) instead of rebuilding and serializing the catalogue on every
/// model round.
#[derive(Debug, Clone)]
pub struct ToolCatalogue {
    native: Vec<Value>,
    tokens: usize,
}

impl ToolCatalogue {
    pub fn new(tools: impl IntoIterator<Item = ToolDefinition>) -> Self {
        let native: Vec<Value> = tools.into_iter().map(|tool| tool.native_json()).collect();
        Self::from_native(native)
    }

    pub fn from_native(native: Vec<Value>) -> Self {
        let tokens = estimate_tokens(&serde_json::to_string(&native).unwrap_or_default());
        Self { native, tokens }
    }

    pub fn native(&self) -> &[Value] {
        &self.native
    }

    pub fn tokens(&self) -> usize {
        self.tokens
    }
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".to_owned(),
            content: content.into(),
            tool_call_id: None,
            tool_calls: Vec::new(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_owned(),
            content: content.into(),
            tool_call_id: None,
            tool_calls: Vec::new(),
        }
    }

    pub fn assistant(content: impl Into<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self {
            role: "assistant".to_owned(),
            content: content.into(),
            tool_call_id: None,
            tool_calls,
        }
    }

    pub fn tool(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: "tool".to_owned(),
            content: content.into(),
            tool_call_id: Some(tool_call_id.into()),
            tool_calls: Vec::new(),
        }
    }
}

/// Upper bound on the observed real/estimated prompt-token ratio.
pub const MAX_TOKEN_DRIFT: f64 = 8.0;

pub(crate) fn safe_repo_path(rel: &str) -> Result<String, BackendError> {
    let cleaned = rel.trim_start_matches('/');
    if cleaned.is_empty() {
        return Err(BackendError::InvalidInput("missing path".to_owned()));
    }
    let path = Path::new(cleaned);
    if path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(BackendError::InvalidInput(format!(
            "path outside repository: {rel}"
        )));
    }
    Ok(cleaned.to_owned())
}

/// Result text for a `read_file` whose path does not exist: the git error plus
/// close file paths from the same reference, so the model can retry with a
/// real path instead of re-guessing (the 2026-12-10 rev1a2604162a21 incident:
/// 16 mistyped `read_file` calls with the correct paths already in context).
pub(crate) fn missing_path_result(
    files: &[String],
    reference: &str,
    rel: &str,
    stderr: &str,
) -> String {
    let mut message = format!("error: {rel} does not exist in {reference}");
    if let Some(line) = stderr.lines().find(|line| !line.trim().is_empty()) {
        message = line.trim().to_owned();
    }
    let mut suggestions = path_suggestions(files, rel);
    if suggestions.is_empty() {
        format!(
            "{message}\n(that path is not in this repository; run list_files to see what exists)"
        )
    } else {
        suggestions.truncate(3);
        format!(
            "{message}\n(did you mean one of: {}? Read an exact path from list_files or search_code results)",
            suggestions.join(", ")
        )
    }
}

/// Closest file paths to a mistyped repo path. Scoring is typo-shaped, not
/// semantic: segment separators and case are normalized (the incident mistyped
/// `com/example/app` as `com.example.app`, `com:example`, `com/exampel`), then a
/// bounded edit distance against the full path and the file name decides.
fn path_suggestions(files: &[String], rel: &str) -> Vec<String> {
    let target = normalize_path(rel.trim_start_matches('/'));
    if target.is_empty() {
        return Vec::new();
    }
    let target_name = target.rsplit(['/', '.']).next().unwrap_or(&target);
    let mut scored: Vec<(usize, usize, &String)> = files
        .iter()
        .filter_map(|file| {
            let candidate = normalize_path(file);
            if candidate.is_empty() {
                return None;
            }
            let distance = bounded_levenshtein(&target, &candidate, 12)?;
            let candidate_name = candidate.rsplit(['/', '.']).next().unwrap_or(&candidate);
            let name_distance = bounded_levenshtein(target_name, candidate_name, 6)?;
            let score = if target.ends_with(&candidate_name) || candidate_name == target_name {
                distance + name_distance / 2
            } else {
                distance + name_distance
            };
            Some((score, distance, file))
        })
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(3)
        .map(|(_, _, file)| file.clone())
        .collect()
}

/// Lowercase with `.` and `:` folded to `/`, so separator typos compare equal.
pub(crate) fn normalize_path(path: &str) -> String {
    path.to_lowercase()
        .chars()
        .map(|c| match c {
            '.' | ':' => '/',
            other => other,
        })
        .collect()
}

/// Levenshtein distance, `None` when it provably exceeds `limit`.
/// Row-windowed: outside the window means distance > limit.
pub(crate) fn bounded_levenshtein(a: &str, b: &str, limit: usize) -> Option<usize> {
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
    let distance = previous[b.len()];
    if distance > limit {
        None
    } else {
        Some(distance)
    }
}

/// Cut `text` to `max` characters, noting the truncation. `max == 0` is unlimited.
pub fn truncate(text: &str, max: usize) -> String {
    if max == 0 {
        return text.to_owned();
    }
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let head: String = text.chars().take(max).collect();
    format!("{head}\n… [truncated {} chars]", count - max)
}

/// Keep the first 60% and the last 40% of `text` (plus a marker) when it does
/// not fit in `max` characters. Unlike [`truncate`], this preserves the tail,
/// which is where build/test failures usually appear. `max == 0` is unlimited.
pub fn truncate_head_tail(text: &str, max: usize) -> String {
    if max == 0 {
        return text.to_owned();
    }
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let head_len = max * 6 / 10;
    let tail_len = max - head_len;
    let head: String = text.chars().take(head_len).collect();
    let tail: String = text.chars().skip(count - tail_len).collect();
    format!("{head}\n… [truncated {} chars] …\n{tail}", count - max)
}

/// Truncate `text` to `max_chars`, appending `suffix`. If even the suffix does
/// not fit, return the suffix prefix alone.
pub fn truncate_with_suffix(text: &str, max_chars: usize, suffix: &str) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let suffix_chars = suffix.chars().count();
    if max_chars <= suffix_chars {
        return suffix.chars().take(max_chars).collect();
    }
    let head: String = text.chars().take(max_chars - suffix_chars).collect();
    format!("{head}{suffix}")
}

/// Match a path against a shell-style glob supporting `*`, `**`, and `?`.
pub fn glob_matches(pattern: &str, path: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let path: Vec<char> = path.chars().collect();
    let mut memo = HashMap::new();
    glob_match(&pattern, &path, 0, 0, &mut memo)
}

fn glob_match(
    pattern: &[char],
    path: &[char],
    pattern_index: usize,
    path_index: usize,
    memo: &mut HashMap<(usize, usize), bool>,
) -> bool {
    if let Some(cached) = memo.get(&(pattern_index, path_index)) {
        return *cached;
    }
    let result = if pattern_index == pattern.len() {
        path_index == path.len()
    } else {
        match pattern[pattern_index] {
            '*' if pattern.get(pattern_index + 1) == Some(&'*') => {
                let after = pattern_index + 2;
                let zero_segments = if pattern.get(after) == Some(&'/') {
                    glob_match(pattern, path, after + 1, path_index, memo)
                } else {
                    glob_match(pattern, path, after, path_index, memo)
                };
                zero_segments
                    || (path_index < path.len()
                        && glob_match(pattern, path, pattern_index, path_index + 1, memo))
            }
            '*' => {
                glob_match(pattern, path, pattern_index + 1, path_index, memo)
                    || (path_index < path.len()
                        && path[path_index] != '/'
                        && glob_match(pattern, path, pattern_index, path_index + 1, memo))
            }
            '?' => {
                path_index < path.len()
                    && path[path_index] != '/'
                    && glob_match(pattern, path, pattern_index + 1, path_index + 1, memo)
            }
            literal => {
                path_index < path.len()
                    && path[path_index] == literal
                    && glob_match(pattern, path, pattern_index + 1, path_index + 1, memo)
            }
        }
    };
    memo.insert((pattern_index, path_index), result);
    result
}

pub fn matches_any_glob(path: &str, globs: &[String]) -> bool {
    globs.iter().any(|glob| glob_matches(glob, path))
}

pub fn estimate_tokens(text: &str) -> usize {
    (text.chars().count() as f64 / 3.5).ceil() as usize + 4
}

pub fn message_tokens(message: &ChatMessage) -> usize {
    let args = message
        .tool_calls
        .iter()
        .map(|call| call.args.to_string())
        .collect::<String>();
    estimate_tokens(&format!("{}{args}", message.content))
}

pub fn messages_tokens(messages: &[ChatMessage]) -> usize {
    messages.iter().map(message_tokens).sum()
}

pub fn summarize_result(result: &str) -> String {
    let first = result
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    truncate(first, 120)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_paths_for_incident_typos() {
        // Exact wrong paths from a past incident log.
        let files: Vec<String> = [
            "runner/src/main/java/com/example/app/runner/Handler.java",
            "runner/src/main/java/com/example/app/runner/dto/Widget.java",
            "runner/src/main/java/com/example/app/runner/dto/Clock.java",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        // Separator typos: `.` and `:` instead of `/`.
        let hints = path_suggestions(
            &files,
            "runner/src/main/java/com.example.app/runner/dto/Widget.java",
        );
        assert!(
            hints.contains(&files[1].clone()),
            "separator typo should match dtto path, got {hints:?}"
        );
        // Character typos: `exampel` and wrong case still converge on the file.
        let hints = path_suggestions(
            &files,
            "runner/src/main/java/com/exampel/app/runner/widget.java",
        );
        assert!(
            hints.contains(&files[1].clone()),
            "case/char typos should match, got {hints:?}"
        );
        // A totally different family of paths stays empty instead of lying.
        assert!(path_suggestions(&files, "docs/readme.md").is_empty());
        // Separator + missing trailing token: name-only distance carries it.
        let files_ish: Vec<String> = vec!["src/main.rs".to_owned()];
        assert_eq!(path_suggestions(&files_ish, "src/main.rs.bak"), files_ish);
    }

    #[test]
    fn missing_path_result_mentions_suggestions() {
        let files = vec!["src/main.rs".to_owned()];
        let text = missing_path_result(
            &files,
            "HEAD",
            "src/mIAN.rs",
            "fatal: path 'src/mIAN.rs' does not exist in 'HEAD'",
        );
        assert!(text.starts_with("fatal: path"), "{text}");
        assert!(text.contains("src/main.rs"), "{text}");
        assert!(text.contains("search_code"), "{text}");
        // No candidates: point to list_files rather than inventing paths.
        let text = missing_path_result(&[], "HEAD", "src/zz.rs", "fatal:Boom");
        assert!(text.contains("list_files"), "{text}");
        assert!(!text.contains("did you mean"), "{text}");
    }

    #[test]
    fn matches_globs() {
        assert!(glob_matches("src/**/*.rs", "src/a/b.rs"));
        assert!(glob_matches("src/**/*.rs", "src/a.rs"));
        assert!(glob_matches("**/*.lock", "Cargo.lock"));
        assert!(!glob_matches("*.rs", "src/a.rs"));
        assert!(glob_matches("a?c", "abc"));
        assert!(matches_any_glob(
            "dist/app.js",
            &["**/dist/**".to_owned(), "**/*.lock".to_owned()]
        ));
    }

    #[test]
    fn truncates_and_summarizes() {
        assert_eq!(truncate("hello", 10), "hello");
        let text = truncate("abcdef", 3);
        assert!(text.starts_with("abc"));
        assert!(text.contains("truncated 3 chars"));
        assert_eq!(summarize_result("\n  first line\nsecond"), "first line");
    }

    #[test]
    fn builds_native_tools_and_truncates_with_a_suffix() {
        let tool = ToolDefinition {
            name: "probe".to_owned(),
            description: "Probe".to_owned(),
            parameters: serde_json::json!({"type": "object"}),
        };
        assert_eq!(tool.native_json()["function"]["name"], "probe");
        let catalogue = ToolCatalogue::new([tool]);
        assert!(catalogue.tokens() > 0);
        assert_eq!(catalogue.native().len(), 1);
        assert_eq!(truncate_with_suffix("abcdef", 10, "…"), "abcdef");
        assert_eq!(truncate_with_suffix("abcdef", 5, "…"), "abcd…");
        assert_eq!(truncate_with_suffix("abcdef", 1, "…"), "…");
    }
}

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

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

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::error::BackendError;
use crate::exec::{run_git, run_git_checked};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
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

/// Upper bound on the observed real/estimated prompt-token ratio.
pub const MAX_TOKEN_DRIFT: f64 = 8.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolContext {
    pub repo_path: PathBuf,
    pub head_ref: String,
    pub tool_result_chars: usize,
}

/// The read-only tool catalogue exposed to the review model. When
/// `suggest_changes` is enabled, `add_comment` also accepts an optional code
/// replacement so the reviewer can propose a forge suggestion.
pub fn tool_definitions(suggest_changes: bool) -> Vec<ToolDefinition> {
    let mut comment_properties = json!({
        "filePath": { "type": "string", "description": "Repository-relative path of a changed file." },
        "body": { "type": "string", "description": "The comment text." },
        "severity": { "type": "string", "enum": ["info", "warning", "error"], "description": "How serious the issue is (default info)." },
        "newLine": { "type": "integer", "description": "1-based new-side line present in the diff." },
        "oldLine": { "type": "integer", "description": "1-based old-side line present in the diff." }
    });
    if suggest_changes {
        comment_properties["suggestion"] = json!({
            "type": "string",
            "description": "Exact replacement code for the new-side line range; do not wrap it in a code fence."
        });
        comment_properties["suggestionStartLine"] = json!({
            "type": "integer",
            "description": "First new-side line replaced by the suggestion; defaults to newLine. When set, newLine is the last replaced line."
        });
    }
    vec![
        ToolDefinition {
            name: "list_files".to_owned(),
            description: "List repository files at a ref, optionally filtered by a glob pattern."
                .to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "Glob like \"src/**/*.ts\". Empty lists everything." },
                    "ref": { "type": "string", "description": "Git ref; defaults to the reviewed ref." }
                },
                "required": []
            }),
        },
        ToolDefinition {
            name: "read_file".to_owned(),
            description: "Read a text file at a ref, optionally a line range (1-based, inclusive)."
                .to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Repository-relative path." },
                    "ref": { "type": "string", "description": "Git ref; defaults to the reviewed ref." },
                    "startLine": { "type": "integer", "description": "First line to return (1-based)." },
                    "endLine": { "type": "integer", "description": "Last line to return (inclusive)." }
                },
                "required": ["path"]
            }),
        },
        ToolDefinition {
            name: "search_code".to_owned(),
            description: "Search tracked file contents at a ref and return matching lines."
                .to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "Regular expression to search for." },
                    "glob": { "type": "string", "description": "Optional pathspec/glob to limit the search." },
                    "ref": { "type": "string", "description": "Git ref; defaults to the reviewed ref." },
                    "ignoreCase": { "type": "boolean", "description": "Case-insensitive match." },
                    "fixedStrings": { "type": "boolean", "description": "Treat the pattern as a literal string." },
                    "word": { "type": "boolean", "description": "Match whole words only." },
                    "context": { "type": "integer", "description": "Lines of context before and after each match (0-10)." },
                    "filesOnly": { "type": "boolean", "description": "Return only the names of matching files." },
                    "maxResults": { "type": "integer", "description": "Maximum matching lines to return (default 200)." }
                },
                "required": ["pattern"]
            }),
        },
        ToolDefinition {
            name: "git_log".to_owned(),
            description: "Recent commit history, optionally limited to a path.".to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Limit history to this path." },
                    "ref": { "type": "string", "description": "Git ref; defaults to the reviewed ref." },
                    "max": { "type": "integer", "description": "Maximum commits (default 20)." }
                },
                "required": []
            }),
        },
        ToolDefinition {
            name: "show_commit".to_owned(),
            description: "Show a commit message, metadata, and changed files.".to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "sha": { "type": "string", "description": "Commit SHA or ref." }
                },
                "required": ["sha"]
            }),
        },
        ToolDefinition {
            name: "add_comment".to_owned(),
            description: "Report one review comment. The comment is only proposed for approval."
                .to_owned(),
            parameters: json!({
                "type": "object",
                "properties": comment_properties,
                "required": ["filePath", "body"]
            }),
        },
        ToolDefinition {
            name: "finish_batch".to_owned(),
            description: "Finish this batch of the review.".to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {},
                "required": []
            }),
        },
    ]
}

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

fn as_string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

fn as_u64(value: &Value, key: &str) -> Option<usize> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .map(|number| number as usize)
}

fn as_bool(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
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
    let distance = previous[b.len()];
    if distance > limit {
        None
    } else {
        Some(distance)
    }
}

/// Reject model-controlled revisions that could be parsed as git options or
/// smuggle a path into a `rev:path` expression.
fn validate_git_argument(value: &str, what: &str) -> Result<(), BackendError> {
    if value.is_empty()
        || value.starts_with('-')
        || value.contains('\0')
        || value.contains(':')
        || value.chars().any(char::is_whitespace)
    {
        return Err(BackendError::InvalidInput(format!(
            "{what} {value:?} is not a valid git argument"
        )));
    }
    Ok(())
}

/// Execute one read-only tool call and return its truncated text result.
pub async fn execute_tool(
    context: &ToolContext,
    name: &str,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let raw = run_tool(context, name, args, cancel).await?;
    Ok(truncate(&raw, context.tool_result_chars))
}

async fn run_tool(
    context: &ToolContext,
    name: &str,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let path = context.repo_path.as_path();
    let reference = as_string(args, "ref").unwrap_or(&context.head_ref);
    validate_git_argument(reference, "ref")?;
    match name {
        "list_files" => {
            let output = run_git_checked(
                path,
                &[
                    "ls-tree".to_owned(),
                    "-r".to_owned(),
                    "--name-only".to_owned(),
                    reference.to_owned(),
                ],
                cancel,
            )
            .await?;
            let files: Vec<&str> = output
                .stdout
                .lines()
                .filter(|line| !line.is_empty())
                .collect();
            let Some(pattern) = as_string(args, "pattern") else {
                return Ok(if files.is_empty() {
                    "(no files)".to_owned()
                } else {
                    files.join("\n")
                });
            };
            let matched: Vec<&str> = files
                .into_iter()
                .filter(|file| glob_matches(pattern, file))
                .collect();
            Ok(if matched.is_empty() {
                format!("(no files match {pattern})")
            } else {
                matched.join("\n")
            })
        }
        "read_file" => {
            let rel = safe_repo_path(as_string(args, "path").unwrap_or(""))?;
            let output = match run_git(
                path,
                &["show".to_owned(), format!("{reference}:{rel}")],
                cancel,
            )
            .await
            {
                Ok(output) if output.status.success() => output,
                Ok(failed) => {
                    let files: Vec<String> = match run_git(
                        path,
                        &[
                            "ls-tree".to_owned(),
                            "-r".to_owned(),
                            "--name-only".to_owned(),
                            reference.to_owned(),
                        ],
                        cancel,
                    )
                    .await
                    {
                        Ok(listing) if listing.status.success() => {
                            listing.stdout.lines().map(str::to_owned).collect()
                        }
                        _ => Vec::new(),
                    };
                    return Ok(missing_path_result(&files, reference, &rel, &failed.stderr));
                }
                Err(error) => return Err(error),
            };
            let start = as_u64(args, "startLine");
            let end = as_u64(args, "endLine");
            if start.is_none() && end.is_none() {
                return Ok(output.stdout);
            }
            let lines: Vec<&str> = output.stdout.split('\n').collect();
            let from = start.unwrap_or(1).max(1);
            let to = end.unwrap_or(lines.len()).min(lines.len());
            if from > to {
                return Ok(String::new());
            }
            Ok(lines[from - 1..to]
                .iter()
                .enumerate()
                .map(|(offset, line)| format!("{}: {line}", from + offset))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "search_code" => {
            let pattern = as_string(args, "pattern").unwrap_or("");
            let files_only = as_bool(args, "filesOnly");
            let mut git_args = vec!["grep".to_owned(), "-I".to_owned()];
            if as_bool(args, "ignoreCase") {
                git_args.push("-i".to_owned());
            }
            if as_bool(args, "word") {
                git_args.push("-w".to_owned());
            }
            git_args.push(if as_bool(args, "fixedStrings") {
                "-F".to_owned()
            } else {
                "-E".to_owned()
            });
            if let Some(context_lines) = as_u64(args, "context")
                && context_lines > 0
            {
                git_args.push("-C".to_owned());
                git_args.push(context_lines.min(10).to_string());
            }
            git_args.push(if files_only { "-l" } else { "-n" }.to_owned());
            git_args.push("-e".to_owned());
            git_args.push(pattern.to_owned());
            git_args.push(reference.to_owned());
            if let Some(glob) = as_string(args, "glob") {
                git_args.push("--".to_owned());
                git_args.push(safe_repo_path(glob)?);
            }
            let output = run_git(path, &git_args, cancel).await?;
            if !output.status.success() {
                return Ok(format!("(no matches for {pattern})"));
            }
            let lines: Vec<&str> = output.stdout.trim_end_matches('\n').split('\n').collect();
            let max = if files_only {
                1000
            } else {
                as_u64(args, "maxResults").unwrap_or(200).clamp(1, 1000)
            };
            if lines.len() <= max {
                Ok(lines.join("\n"))
            } else {
                Ok(format!(
                    "{}\n… [{} more matches]",
                    lines[..max].join("\n"),
                    lines.len() - max
                ))
            }
        }
        "git_log" => {
            let max = as_u64(args, "max").unwrap_or(20).clamp(1, 100);
            let mut git_args = vec![
                "log".to_owned(),
                "-n".to_owned(),
                max.to_string(),
                "--date=short".to_owned(),
                "--format=%h %ad %an%x09%s".to_owned(),
                reference.to_owned(),
            ];
            if let Some(path) = as_string(args, "path") {
                git_args.push("--".to_owned());
                git_args.push(safe_repo_path(path)?);
            }
            let output = run_git(path, &git_args, cancel).await?;
            if output.status.success() {
                Ok(output.stdout.trim_end().to_owned())
            } else {
                Ok("(no history)".to_owned())
            }
        }
        "show_commit" => {
            let sha = as_string(args, "sha").unwrap_or("");
            validate_git_argument(sha, "sha")?;
            let output = run_git(
                path,
                &[
                    "show".to_owned(),
                    "--stat".to_owned(),
                    "--format=fuller".to_owned(),
                    sha.to_owned(),
                ],
                cancel,
            )
            .await?;
            if output.status.success() {
                Ok(output.stdout.trim_end().to_owned())
            } else {
                Ok(format!("(commit {sha} not found)"))
            }
        }
        _ => Ok(format!("(unknown tool: {name})")),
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
    fn rejects_option_like_revisions() {
        assert!(validate_git_argument("-C/tmp", "ref").is_err());
        assert!(validate_git_argument("HEAD:path", "ref").is_err());
        assert!(validate_git_argument("a b", "ref").is_err());
        assert!(validate_git_argument("", "sha").is_err());
        assert!(validate_git_argument("deadbeef", "sha").is_ok());
        assert!(validate_git_argument("refs/centola/mr/7", "ref").is_ok());
    }

    #[test]
    fn add_comment_offers_suggestions_only_when_enabled() {
        let add_comment = |enabled| {
            tool_definitions(enabled)
                .into_iter()
                .find(|tool| tool.name == "add_comment")
                .expect("add_comment")
        };
        let off = add_comment(false);
        let properties = off.parameters["properties"]
            .as_object()
            .expect("properties");
        assert!(!properties.contains_key("suggestion"));
        assert!(!properties.contains_key("suggestionStartLine"));

        let on = add_comment(true);
        let properties = on.parameters["properties"].as_object().expect("properties");
        assert!(properties.contains_key("suggestion"));
        assert!(properties.contains_key("suggestionStartLine"));
    }

    #[tokio::test]
    async fn tool_call_with_option_like_ref_is_rejected() {
        let context = ToolContext {
            repo_path: std::path::PathBuf::from("/tmp"),
            head_ref: "HEAD".to_owned(),
            tool_result_chars: 0,
        };
        let error = execute_tool(
            &context,
            "list_files",
            &json!({ "ref": "-C/tmp" }),
            &CancellationToken::new(),
        )
        .await
        .expect_err("option-like ref must be rejected");
        assert!(matches!(error, BackendError::InvalidInput(_)), "{error}");
    }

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

    #[tokio::test]
    async fn executes_read_only_tools() {
        let directory = tempfile::tempdir().expect("tempdir");
        let run = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .args(args)
                .current_dir(directory.path())
                .env("GIT_AUTHOR_NAME", "Fixture")
                .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
                .env("GIT_COMMITTER_NAME", "Fixture")
                .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
                .output()
                .expect("git");
            assert!(
                output.status.success(),
                "git {:?}: {}",
                args,
                String::from_utf8_lossy(&output.stderr)
            );
        };
        run(&["init", "--initial-branch=main"]);
        std::fs::write(directory.path().join("hello.txt"), "hello\nworld\n").expect("write");
        run(&["add", "hello.txt"]);
        run(&["commit", "-m", "Initial"]);

        let context = ToolContext {
            repo_path: directory.path().to_path_buf(),
            head_ref: "HEAD".to_owned(),
            tool_result_chars: 0,
        };
        let cancel = CancellationToken::new();

        let files = execute_tool(&context, "list_files", &json!({}), &cancel)
            .await
            .expect("list files");
        assert_eq!(files, "hello.txt");

        let content = execute_tool(
            &context,
            "read_file",
            &json!({ "path": "hello.txt" }),
            &cancel,
        )
        .await
        .expect("read file");
        assert_eq!(content, "hello\nworld\n");

        let matches = execute_tool(
            &context,
            "search_code",
            &json!({ "pattern": "world" }),
            &cancel,
        )
        .await
        .expect("search");
        assert!(matches.contains("hello.txt"));

        let history = execute_tool(&context, "git_log", &json!({}), &cancel)
            .await
            .expect("log");
        assert!(history.contains("Initial"));
    }
}

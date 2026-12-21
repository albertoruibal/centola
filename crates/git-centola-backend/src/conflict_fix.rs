use std::fs;
use std::path::Path;

use tokio_util::sync::CancellationToken;

use git_centola_types::{AiConflictFix, ConflictFixKind, ConflictSides};

use crate::config::StoredProvider;
use crate::error::BackendError;
use crate::exec::{run_git, run_git_checked};
use crate::repo;

const INPUT_BUDGET_RATIO: f64 = 0.6;

/// Default instructions for the model that resolves a conflict. The UI shows
/// this text before the request so the user can edit it for one run.
pub const CONFLICT_FIX_INSTRUCTIONS: &str = "You are a careful git merge-conflict resolver. \
You are given the base revision and the two conflicting sides of a single file. \
Produce a single merged file that preserves the intent of BOTH sides, resolving the conflict markers. \
Prefer minimal, faithful edits; do not reformat or rewrite unrelated code. \
Never include conflict markers (<<<<<<<, =======, >>>>>>>) in the result.";

fn system_prompt(instructions: Option<&str>) -> &str {
    instructions
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(CONFLICT_FIX_INSTRUCTIONS)
}

fn stage(label: &str, content: Option<&str>) -> String {
    match content {
        Some(content) => format!("### {label}\n{content}"),
        None => format!("### {label} (this side deleted the file)\n"),
    }
}

fn strip_fence(text: &str) -> String {
    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let rest = rest.split_once('\n').map(|(_, body)| body).unwrap_or(rest);
        return rest.strip_suffix("```").unwrap_or(rest).trim().to_owned();
    }
    trimmed.to_owned()
}

fn parse_fix(raw: &str, file: &ConflictSides, model: &str) -> Result<AiConflictFix, BackendError> {
    let text = raw.replace("\r\n", "\n");
    let trimmed = text.trim();
    if !trimmed.contains("<<<MERGED>>>")
        && let Some(prefix) = trimmed.strip_suffix("<<<DELETE>>>")
        && (prefix.is_empty() || prefix.ends_with('\n'))
    {
        return Ok(AiConflictFix {
            path: file.path.clone(),
            kind: ConflictFixKind::Delete,
            content: None,
            explanation: prefix.trim().to_owned(),
            model: model.to_owned(),
        });
    }

    let marker = "<<<MERGED>>>";
    let (explanation, body) = if let Some(index) = text.find(marker) {
        (
            text[..index].trim().to_owned(),
            text[index + marker.len()..].to_owned(),
        )
    } else if let Some(start) = text.find("```") {
        let after = &text[start..];
        let body = if let Some(rest) = after.strip_prefix("```") {
            let rest = rest.split_once('\n').map(|(_, body)| body).unwrap_or(rest);
            rest.split("```").next().unwrap_or(rest)
        } else {
            after
        };
        (text.replace(after, "").trim().to_owned(), body.to_owned())
    } else {
        (String::new(), text)
    };

    let content = strip_fence(&body);
    if content.is_empty() {
        return Err(BackendError::InvalidInput(
            "the model returned an empty merge result".to_owned(),
        ));
    }
    Ok(AiConflictFix {
        path: file.path.clone(),
        kind: ConflictFixKind::Content,
        content: Some(content),
        explanation,
        model: model.to_owned(),
    })
}

async fn is_submodule(
    path: &Path,
    file_path: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let output = run_git(
        path,
        &[
            "ls-files".to_owned(),
            "-u".to_owned(),
            "-z".to_owned(),
            "--".to_owned(),
            file_path.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(output
        .stdout
        .split('\0')
        .filter(|entry| !entry.is_empty())
        .any(|entry| entry.split_whitespace().next() == Some("160000")))
}

pub async fn propose(
    path: impl AsRef<Path>,
    file_path: &str,
    provider: &StoredProvider,
    api_key: &str,
    instructions: Option<&str>,
    cancel: &CancellationToken,
) -> Result<AiConflictFix, BackendError> {
    let path = path.as_ref();
    if is_submodule(path, file_path, cancel).await? {
        return Err(BackendError::InvalidInput(
            "submodule conflicts cannot be merged with AI".to_owned(),
        ));
    }
    let file = repo::conflict_sides(path, file_path, cancel).await?;
    if file.binary {
        return Err(BackendError::InvalidInput(
            "binary conflicts cannot be merged with AI".to_owned(),
        ));
    }

    let user = [
        format!("File: {}", file.path),
        String::new(),
        "Return a short explanation, then a line containing exactly <<<MERGED>>> followed by the full merged file.".to_owned(),
        "If both sides agree the file should not exist, return exactly <<<DELETE>>> instead (no merged file).".to_owned(),
        String::new(),
        stage("BASE", file.base.as_deref()),
        stage("OURS", file.ours.as_deref()),
        stage("THEIRS", file.theirs.as_deref()),
    ]
    .join("\n");

    let context_window =
        crate::agent::engine::budget::resolve_context_window(provider.context_window as usize);
    let budget_chars = (context_window as f64 * INPUT_BUDGET_RATIO) as usize * 4;
    if user.chars().count() > budget_chars {
        return Err(BackendError::InvalidInput(format!(
            "conflict too large for the model's context ({} chars > {budget_chars}). Resolve it manually.",
            user.chars().count()
        )));
    }

    let max_tokens = (provider.max_tokens > 0).then_some(provider.max_tokens);
    let reply = crate::ai::chat_completion_text(
        provider,
        api_key,
        system_prompt(instructions),
        &user,
        max_tokens,
        cancel,
    )
    .await?;
    parse_fix(&reply, &file, &provider.model)
}

async fn is_unmerged(
    path: &Path,
    file_path: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let output = run_git(
        path,
        &[
            "ls-files".to_owned(),
            "-u".to_owned(),
            "-z".to_owned(),
            "--".to_owned(),
            file_path.to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(!output.stdout.is_empty())
}

pub async fn apply(
    path: impl AsRef<Path>,
    file_path: &str,
    kind: ConflictFixKind,
    content: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let path = path.as_ref();
    if !is_unmerged(path, file_path, cancel).await? {
        return Err(BackendError::InvalidInput(format!(
            "not a conflicted path (anymore): {file_path}"
        )));
    }
    match kind {
        ConflictFixKind::Delete => {
            let absolute = crate::repo::resolve_repo_path(path, file_path, false)?;
            if absolute.exists() {
                fs::remove_file(&absolute)?;
            }
            run_git_checked(
                path,
                &[
                    "add".to_owned(),
                    "-A".to_owned(),
                    "--".to_owned(),
                    file_path.to_owned(),
                ],
                cancel,
            )
            .await?;
        }
        ConflictFixKind::Content => {
            let content = content
                .ok_or_else(|| BackendError::InvalidInput("missing merged content".to_owned()))?;
            let absolute = crate::repo::resolve_repo_path(path, file_path, false)?;
            fs::write(&absolute, content)?;
            run_git_checked(
                path,
                &["add".to_owned(), "--".to_owned(), file_path.to_owned()],
                cancel,
            )
            .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sides() -> ConflictSides {
        ConflictSides {
            path: "README.md".to_owned(),
            base: Some("base\n".to_owned()),
            ours: Some("ours\n".to_owned()),
            theirs: Some("theirs\n".to_owned()),
            result: String::new(),
            binary: false,
        }
    }

    #[test]
    fn conflict_instructions_fall_back_to_the_default() {
        assert_eq!(system_prompt(None), CONFLICT_FIX_INSTRUCTIONS);
        assert_eq!(system_prompt(Some("  ")), CONFLICT_FIX_INSTRUCTIONS);
        assert_eq!(system_prompt(Some("  custom  ")), "custom");
    }

    #[test]
    fn parses_marker_and_delete_replies() {
        let fix = parse_fix(
            "Merged both sides.\n<<<MERGED>>>\nmerged\n",
            &sides(),
            "model",
        )
        .expect("content fix");
        assert_eq!(fix.kind, ConflictFixKind::Content);
        assert_eq!(fix.content.as_deref(), Some("merged"));
        assert_eq!(fix.explanation, "Merged both sides.");

        let fix =
            parse_fix("Both deleted it.\n<<<DELETE>>>", &sides(), "model").expect("delete fix");
        assert_eq!(fix.kind, ConflictFixKind::Delete);
        assert!(fix.content.is_none());
    }

    #[test]
    fn merged_content_containing_delete_marker_is_not_a_deletion() {
        let fix = parse_fix(
            "Merged.\n<<<MERGED>>>\nkeep <<<DELETE>>> text\n",
            &sides(),
            "model",
        )
        .expect("content fix");
        assert_eq!(fix.kind, ConflictFixKind::Content);
        assert!(fix.content.as_deref().unwrap().contains("<<<DELETE>>>"));
    }
}

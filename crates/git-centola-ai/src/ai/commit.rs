use super::*;

pub async fn chat_completion_text(
    provider: &StoredProvider,
    api_key: &str,
    system: &str,
    user: &str,
    max_tokens: Option<u32>,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    if provider.model.trim().is_empty() {
        return Err(BackendError::InvalidInput(
            "No model set for the active AI provider".to_owned(),
        ));
    }
    if is_anthropic(&provider.base_url) {
        return super::anthropic::text_completion(
            provider, api_key, system, user, max_tokens, cancel,
        )
        .await;
    }
    let client = client()?;
    let mut body = serde_json::json!({
        "model": provider.model,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ]
    });
    if let Some(max_tokens) = max_tokens {
        body["max_tokens"] = serde_json::json!(max_tokens);
    }
    let raw = request_json(
        &client,
        &format!("{}/chat/completions", openai_base(&provider.base_url)),
        api_key,
        Some(&body),
        COMPLETION_TIMEOUT,
        cancel,
    )
    .await?;
    Ok(raw["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned())
}

pub(super) fn clean_commit_message(raw: &str) -> String {
    let unfenced = raw
        .trim_start()
        .strip_prefix("```")
        .map(|rest| rest.split_once('\n').map(|(_, body)| body).unwrap_or(rest))
        .unwrap_or(raw);
    let unfenced = unfenced.trim_end();
    let unfenced = unfenced.strip_suffix("```").unwrap_or(unfenced);
    unfenced.trim().to_owned()
}

pub(super) fn build_commit_system_prompt(
    rule: &CommitRule,
    include_history: bool,
    include_branch: bool,
) -> String {
    let mut lines = vec![
        "You write git commit messages.".to_owned(),
        rule.instructions.clone(),
        "Use the imperative mood in the subject line and keep it under 72 characters.".to_owned(),
        "Add a short body separated by a blank line only when it helps explain why.".to_owned(),
    ];
    if include_history {
        lines.push("Match the style of the recent commits shown below.".to_owned());
    }
    if include_branch {
        lines.push(
            "The current branch name is provided as context; use it when relevant, but do not add it to the subject unless the commit rules require it."
                .to_owned(),
        );
    }
    lines.push(
        "Reply with the commit message only — no code fences, no preamble, no explanation."
            .to_owned(),
    );
    lines.join("\n")
}

pub(super) fn build_commit_user_prompt(
    diff: &str,
    history_text: &str,
    branch: Option<&str>,
) -> String {
    let branch_text = branch
        .map(str::trim)
        .filter(|branch| !branch.is_empty())
        .map(|branch| format!("Current branch: {branch}"))
        .unwrap_or_default();
    [
        branch_text,
        "Changes to commit:".to_owned(),
        if diff.is_empty() {
            "(no diff available)".to_owned()
        } else {
            diff.to_owned()
        },
        history_text.to_owned(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("\n")
}

/// Generate a commit message from a diff and recent commit subjects.
pub async fn generate_commit_message(
    provider: &StoredProvider,
    api_key: &str,
    rule: &CommitRule,
    diff: &str,
    history: &[String],
    branch: Option<&str>,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let history_text = if rule.include_history && !history.is_empty() {
        format!(
            "Recent commits (newest first):\n{}",
            history
                .iter()
                .map(|subject| format!("- {subject}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    } else {
        String::new()
    };
    let include_history = !history_text.is_empty();
    let include_branch = branch.is_some_and(|branch| !branch.trim().is_empty());
    let user = build_commit_user_prompt(diff, &history_text, branch);

    let max_tokens = if provider.max_tokens > 0 {
        Some(provider.max_tokens.min(512))
    } else {
        None
    };
    let reply = chat_completion_text(
        provider,
        api_key,
        &build_commit_system_prompt(rule, include_history, include_branch),
        &user,
        max_tokens,
        cancel,
    )
    .await?;
    Ok(clean_commit_message(&reply))
}

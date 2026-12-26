use super::*;

/// One-shot completion used by the settings "Test AI" button.
pub async fn test_provider(
    provider: &StoredProvider,
    api_key: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    if is_anthropic(&provider.base_url) {
        return super::anthropic::test_provider(provider, api_key, cancel).await;
    }
    let client = client()?;
    let body = serde_json::json!({
        "model": provider.model,
        "messages": [
            { "role": "system", "content": "Reply with the single word: ok" },
            { "role": "user", "content": "ping" }
        ],
        "max_tokens": 16
    });
    let raw = request_json(
        &client,
        &format!("{}/chat/completions", openai_base(&provider.base_url)),
        api_key,
        Some(&body),
        COMPLETION_TIMEOUT,
        cancel,
    )
    .await?;

    let content = raw["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    if content.is_empty() {
        Ok("(empty response)".to_owned())
    } else {
        Ok(content)
    }
}

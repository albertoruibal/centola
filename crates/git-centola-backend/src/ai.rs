use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use git_centola_types::{AiModelInfo, CommitRule};

use crate::config::StoredProvider;
use crate::error::BackendError;
use crate::review_tools::ToolCall;

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const COMPLETION_TIMEOUT: Duration = Duration::from_secs(10 * 60);

fn client() -> Result<reqwest::Client, BackendError> {
    crate::http::ai_client()
}

async fn request_json(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
    body: Option<&Value>,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<Value, BackendError> {
    let mut request = if body.is_some() {
        client.post(url)
    } else {
        client.get(url)
    };
    if !api_key.is_empty() {
        request = request.bearer_auth(api_key);
    }
    if let Some(body) = body {
        request = request.json(body);
    }

    let response = tokio::select! {
        result = request.send() => result?,
        () = cancel.cancelled() => return Err(BackendError::Cancelled),
        () = tokio::time::sleep(timeout) => {
            return Err(BackendError::Upstream(format!(
                "AI request timed out after {}s",
                timeout.as_secs()
            )));
        }
    };

    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        return Err(BackendError::Upstream(format!(
            "AI endpoint {}: {}",
            status.as_u16(),
            text
        )));
    }

    Ok(response.json::<Value>().await?)
}

/// List the models an OpenAI-compatible endpoint reports, backfilling Ollama limits.
pub async fn list_provider_models(
    provider: &StoredProvider,
    api_key: &str,
    cancel: &CancellationToken,
) -> Result<Vec<AiModelInfo>, BackendError> {
    let client = client()?;
    let base = provider.base_url.trim_end_matches('/');
    let raw = request_json(
        &client,
        &format!("{base}/models"),
        api_key,
        None,
        PROBE_TIMEOUT,
        cancel,
    )
    .await?;
    let mut models = parse_openai_models(&raw);

    if !models.is_empty() && models.len() <= 32 {
        let origin = ollama_origin(base);
        let loaded = match request_json(
            &client,
            &format!("{origin}/api/ps"),
            api_key,
            None,
            PROBE_TIMEOUT,
            cancel,
        )
        .await
        {
            Ok(raw) => ollama_loaded_contexts(&raw),
            Err(BackendError::Cancelled) => return Err(BackendError::Cancelled),
            Err(_) => HashMap::new(),
        };

        for model in &mut models {
            let runtime = loaded
                .get(&model.id)
                .or_else(|| loaded.get(model.id.split(':').next().unwrap_or(&model.id)));
            if let Some(context) = runtime {
                model.context_window = Some(*context);
            }
        }

        let pending: Vec<usize> = models
            .iter()
            .enumerate()
            .filter(|(_, model)| model.context_window.is_none())
            .map(|(index, _)| index)
            .collect();
        // Probe in small batches so a slow endpoint cannot serialize dozens of
        // 10-second timeouts back to back.
        for batch in pending.chunks(4) {
            let mut probes = tokio::task::JoinSet::new();
            for &index in batch {
                let client = client.clone();
                let origin = origin.clone();
                let api_key = api_key.to_owned();
                let cancel = cancel.clone();
                let model_id = models[index].id.clone();
                probes.spawn(async move {
                    let body = serde_json::json!({ "model": model_id });
                    let result = request_json(
                        &client,
                        &format!("{origin}/api/show"),
                        &api_key,
                        Some(&body),
                        PROBE_TIMEOUT,
                        &cancel,
                    )
                    .await;
                    (index, result)
                });
            }
            while let Some(joined) = probes.join_next().await {
                match joined {
                    Ok((index, Ok(raw))) => {
                        models[index].context_window = ollama_context(&raw);
                    }
                    Ok((_, Err(BackendError::Cancelled))) => {
                        probes.abort_all();
                        return Err(BackendError::Cancelled);
                    }
                    Ok((_, Err(_))) | Err(_) => {}
                }
            }
        }
    }

    Ok(models)
}

/// One-shot chat completion against the provider's OpenAI-compatible endpoint.
pub async fn chat_completion_text(
    provider: &StoredProvider,
    api_key: &str,
    system: &str,
    user: &str,
    temperature: f64,
    max_tokens: Option<u32>,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    if provider.model.trim().is_empty() {
        return Err(BackendError::InvalidInput(
            "No model set for the active AI provider".to_owned(),
        ));
    }
    let client = client()?;
    let mut body = serde_json::json!({
        "model": provider.model,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ],
        "temperature": temperature
    });
    if let Some(max_tokens) = max_tokens {
        body["max_tokens"] = serde_json::json!(max_tokens);
    }
    let raw = request_json(
        &client,
        &format!(
            "{}/chat/completions",
            provider.base_url.trim_end_matches('/')
        ),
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

fn clean_commit_message(raw: &str) -> String {
    let unfenced = raw
        .trim_start()
        .strip_prefix("```")
        .map(|rest| rest.split_once('\n').map(|(_, body)| body).unwrap_or(rest))
        .unwrap_or(raw);
    let unfenced = unfenced.trim_end();
    let unfenced = unfenced.strip_suffix("```").unwrap_or(unfenced);
    unfenced.trim().to_owned()
}

fn build_commit_system_prompt(rule: &CommitRule, include_history: bool) -> String {
    let mut lines = vec![
        "You write git commit messages.".to_owned(),
        rule.instructions.clone(),
        "Use the imperative mood in the subject line and keep it under 72 characters.".to_owned(),
        "Add a short body separated by a blank line only when it helps explain why.".to_owned(),
    ];
    if include_history {
        lines.push("Match the style of the recent commits shown below.".to_owned());
    }
    lines.push(
        "Reply with the commit message only — no code fences, no preamble, no explanation."
            .to_owned(),
    );
    lines.join("\n")
}

/// Generate a commit message from a diff and recent commit subjects.
pub async fn generate_commit_message(
    provider: &StoredProvider,
    api_key: &str,
    rule: &CommitRule,
    diff: &str,
    history: &[String],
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
    let user = [
        "Changes to commit:".to_owned(),
        if diff.is_empty() {
            "(no diff available)".to_owned()
        } else {
            diff.to_owned()
        },
        history_text,
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("\n");

    let max_tokens = if provider.max_tokens > 0 {
        Some(provider.max_tokens.min(512))
    } else {
        None
    };
    let reply = chat_completion_text(
        provider,
        api_key,
        &build_commit_system_prompt(rule, include_history),
        &user,
        provider.temperature.min(0.5),
        max_tokens,
        cancel,
    )
    .await?;
    Ok(clean_commit_message(&reply))
}

/// One-shot completion used by the settings "Test AI" button.
pub async fn test_provider(
    provider: &StoredProvider,
    api_key: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let client = client()?;
    let body = serde_json::json!({
        "model": provider.model,
        "messages": [
            { "role": "system", "content": "Reply with the single word: ok" },
            { "role": "user", "content": "ping" }
        ],
        "temperature": 0,
        "max_tokens": 16
    });
    let raw = request_json(
        &client,
        &format!(
            "{}/chat/completions",
            provider.base_url.trim_end_matches('/')
        ),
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

fn parse_openai_models(raw: &Value) -> Vec<AiModelInfo> {
    let Some(entries) = raw["data"].as_array() else {
        return Vec::new();
    };

    let mut models = Vec::new();
    for entry in entries {
        let id = entry["id"]
            .as_str()
            .or_else(|| entry["name"].as_str())
            .unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let meta = &entry["meta"];
        models.push(AiModelInfo {
            id: id.to_owned(),
            context_window: pick_number(&[
                &meta["n_ctx"],
                &entry["n_ctx"],
                &entry["context_length"],
                &entry["max_model_len"],
                &entry["max_context_length"],
                &meta["n_ctx_train"],
            ]),
            max_tokens: pick_number(&[
                &entry["max_output_tokens"],
                &entry["max_completion_tokens"],
            ]),
        });
    }
    models
}

fn ollama_loaded_contexts(raw: &Value) -> HashMap<String, u32> {
    let mut contexts = HashMap::new();
    let Some(models) = raw["models"].as_array() else {
        return contexts;
    };
    for entry in models {
        let name = entry["name"]
            .as_str()
            .or_else(|| entry["model"].as_str())
            .unwrap_or_default();
        let context = pick_number(&[&entry["context_length"], &entry["num_ctx"]]);
        if !name.is_empty()
            && let Some(context) = context
        {
            contexts.insert(name.to_owned(), context);
        }
    }
    contexts
}

fn ollama_context(raw: &Value) -> Option<u32> {
    if let Some(parameters) = raw["parameters"].as_str()
        && let Some(index) = parameters.find("num_ctx")
    {
        let digits: String = parameters[index + "num_ctx".len()..]
            .trim_start()
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect();
        if let Ok(value) = digits.parse::<u32>()
            && value > 0
        {
            return Some(value);
        }
    }

    let info = raw["model_info"].as_object()?;
    for (key, value) in info {
        if (key == "context_length" || key.ends_with(".context_length"))
            && let Some(value) = pick_number(&[value])
        {
            return Some(value);
        }
    }
    None
}

fn pick_number(values: &[&Value]) -> Option<u32> {
    for value in values {
        if let Some(number) = value.as_f64()
            && number.is_finite()
            && number > 0.0
        {
            return Some(number.floor().min(u32::MAX as f64) as u32);
        }
    }
    None
}

fn ollama_origin(base: &str) -> String {
    let base = base.trim_end_matches('/');
    if let Some((prefix, suffix)) = base.rsplit_once('/')
        && suffix.len() >= 2
        && suffix.starts_with('v')
        && suffix[1..].chars().all(|ch| ch.is_ascii_digit())
    {
        return prefix.to_owned();
    }
    base.to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompletionUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompletionResult {
    pub content: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Option<CompletionUsage>,
    /// OpenAI finish_reason of the response (`stop`, `length`, `tool_calls`,
    /// …); `None` when the endpoint never reported one.
    pub finish_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextOverflowDetails {
    pub status: u16,
    pub prompt_tokens: Option<u32>,
    pub context_size: Option<u32>,
}

#[derive(Debug, thiserror::Error)]
pub enum ChatError {
    #[error(transparent)]
    Backend(#[from] BackendError),
    #[error("{message}")]
    ContextOverflow {
        message: String,
        details: ContextOverflowDetails,
    },
}

impl ChatError {
    pub fn context_overflow(&self) -> Option<&ContextOverflowDetails> {
        match self {
            Self::ContextOverflow { details, .. } => Some(details),
            Self::Backend(_) => None,
        }
    }

    /// True when the transport dropped or truncated the response body, as
    /// opposed to the endpoint rejecting the request. Retrying the same turn
    /// is safe because no assistant message has been committed yet.
    pub fn is_transient_transport(&self) -> bool {
        match self {
            Self::Backend(BackendError::Http(error)) => error.is_body() || error.is_decode(),
            _ => false,
        }
    }
}

impl From<reqwest::Error> for ChatError {
    fn from(error: reqwest::Error) -> Self {
        Self::Backend(BackendError::Http(error))
    }
}

const CONTEXT_SIZE_KEYS: &[&str] = &[
    "n_ctx",
    "context_length",
    "max_model_len",
    "max_context_length",
    "context_window",
    "context_size",
];

const PROMPT_TOKEN_KEYS: &[&str] = &[
    "n_prompt_tokens",
    "prompt_tokens",
    "num_prompt_tokens",
    "input_tokens",
    "num_tokens",
];

fn digits_after(text: &str, start: usize) -> Option<u32> {
    for (offset, ch) in text[start..].char_indices() {
        if ch.is_ascii_digit() {
            let rest = &text[start + offset..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            return digits.parse().ok().filter(|value| *value > 0);
        }
        if offset > 20 || ch == '\n' {
            return None;
        }
    }
    None
}

fn number_for_keys(text: &str, keys: &[&str]) -> Option<u32> {
    let lower = text.to_ascii_lowercase();
    for key in keys {
        let mut from = 0;
        while let Some(index) = lower[from..].find(key) {
            let at = from + index + key.len();
            let tail = &lower[at..];
            let trimmed = tail.trim_start();
            if trimmed.starts_with(':') || trimmed.starts_with('=') {
                let skip = tail.len() - trimmed.len();
                if let Some(value) = digits_after(&lower, at + skip + 1) {
                    return Some(value);
                }
            }
            from = at;
            if from >= lower.len() {
                break;
            }
        }
    }
    None
}

fn number_after_phrase(text: &str, phrase: &str) -> Option<u32> {
    let lower = text.to_ascii_lowercase();
    let index = lower.find(phrase)?;
    digits_after(&lower, index + phrase.len())
}

fn parse_context_overflow(text: &str, status: u16) -> Option<ContextOverflowDetails> {
    let context_size = number_for_keys(text, CONTEXT_SIZE_KEYS).or_else(|| {
        [
            "available context size",
            "maximum context length",
            "context length of only",
            "context window",
        ]
        .into_iter()
        .find_map(|phrase| number_after_phrase(text, phrase))
    });
    let prompt_tokens = number_for_keys(text, PROMPT_TOKEN_KEYS).or_else(|| {
        ["request", "prompt"]
            .into_iter()
            .find_map(|phrase| number_after_phrase(text, phrase))
    });
    let lower = text.to_ascii_lowercase();
    let phrase = lower.contains("maximum context length")
        || lower.contains("maximum context size")
        || lower.contains("available context size")
        || lower.contains("too many tokens")
        || lower.contains("prompt is too long")
        || lower.contains("input is too long")
        || (lower.contains("exceed") && lower.contains("context"))
        || (lower.contains("context") && lower.contains("limit"));
    let numeric_overflow =
        context_size.is_some() && prompt_tokens.is_some() && prompt_tokens > context_size;
    (phrase || numeric_overflow).then_some(ContextOverflowDetails {
        status,
        prompt_tokens,
        context_size,
    })
}

fn parse_usage(raw: &Value) -> Option<CompletionUsage> {
    let usage = raw.get("usage")?;
    let prompt = usage.get("prompt_tokens")?.as_u64()?;
    let completion = usage.get("completion_tokens")?.as_u64()?;
    Some(CompletionUsage {
        prompt_tokens: prompt.min(u64::from(u32::MAX)) as u32,
        completion_tokens: completion.min(u64::from(u32::MAX)) as u32,
    })
}

fn parse_args(raw: &str) -> Value {
    serde_json::from_str(raw)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(serde_json::Map::new()))
}

fn parse_completion(raw: &Value) -> CompletionResult {
    let message = &raw["choices"][0]["message"];
    let content = message["content"].as_str().unwrap_or_default().to_owned();
    let reasoning = message["reasoning_content"]
        .as_str()
        .or_else(|| message["reasoning"].as_str())
        .unwrap_or_default()
        .to_owned();
    let mut tool_calls = Vec::new();
    if let Some(calls) = message["tool_calls"].as_array() {
        for call in calls {
            let name = call["function"]["name"].as_str().unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            tool_calls.push(ToolCall {
                id: call["id"]
                    .as_str()
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| format!("call_{}", tool_calls.len())),
                name: name.to_owned(),
                args: parse_args(call["function"]["arguments"].as_str().unwrap_or("{}")),
            });
        }
    }
    CompletionResult {
        content,
        reasoning,
        tool_calls,
        usage: parse_usage(raw),
        finish_reason: raw["choices"][0]["finish_reason"]
            .as_str()
            .map(ToOwned::to_owned),
    }
}

/// POST one OpenAI-compatible chat completion, streaming SSE deltas when the
/// endpoint says so and accepting a plain JSON body when it ignores `stream`.
pub async fn chat_completion(
    provider: &StoredProvider,
    api_key: &str,
    body: &Value,
    cancel: &CancellationToken,
    on_content: &mut (dyn FnMut(&str) + Send),
    on_reasoning: &mut (dyn FnMut(&str) + Send),
) -> Result<CompletionResult, ChatError> {
    let client = client()?;
    let url = format!(
        "{}/chat/completions",
        provider.base_url.trim_end_matches('/')
    );
    let mut request = client.post(&url).json(body);
    if !api_key.is_empty() {
        request = request.bearer_auth(api_key);
    }

    let response = tokio::select! {
        result = request.send() => result?,
        () = cancel.cancelled() => return Err(BackendError::Cancelled.into()),
        () = tokio::time::sleep(COMPLETION_TIMEOUT) => {
            return Err(BackendError::Upstream(
                "AI request timed out".to_owned(),
            ).into());
        }
    };

    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        let message = format!("AI endpoint {}: {text}", status.as_u16());
        if let Some(details) = parse_context_overflow(&text, status.as_u16()) {
            return Err(ChatError::ContextOverflow { message, details });
        }
        return Err(BackendError::Upstream(message).into());
    }

    let is_sse = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("text/event-stream"));
    if is_sse {
        return read_stream(response, cancel, on_content, on_reasoning).await;
    }

    let raw: Value = tokio::select! {
        result = response.json() => result?,
        () = cancel.cancelled() => return Err(BackendError::Cancelled.into()),
        () = tokio::time::sleep(COMPLETION_TIMEOUT) => {
            return Err(BackendError::Upstream(
                "AI request timed out".to_owned(),
            ).into());
        }
    };
    Ok(parse_completion(&raw))
}

async fn read_stream(
    mut response: reqwest::Response,
    cancel: &CancellationToken,
    on_content: &mut (dyn FnMut(&str) + Send),
    on_reasoning: &mut (dyn FnMut(&str) + Send),
) -> Result<CompletionResult, ChatError> {
    let mut buffer: Vec<u8> = Vec::new();
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut usage = None;
    let mut finish_reason = None;
    let mut calls: std::collections::BTreeMap<u64, (String, String, String)> =
        std::collections::BTreeMap::new();

    loop {
        let chunk = tokio::select! {
            result = response.chunk() => result?,
            () = cancel.cancelled() => return Err(BackendError::Cancelled.into()),
            () = tokio::time::sleep(COMPLETION_TIMEOUT) => {
                return Err(BackendError::Upstream(
                    "AI request timed out".to_owned(),
                ).into());
            }
        };
        let Some(chunk) = chunk else {
            break;
        };
        buffer.extend_from_slice(&chunk);
        while let Some(position) = buffer.iter().position(|byte| *byte == b'\n') {
            let line_bytes: Vec<u8> = buffer.drain(..=position).collect();
            let line = String::from_utf8_lossy(&line_bytes[..line_bytes.len() - 1]);
            let trimmed = line.trim();
            let Some(data) = trimmed.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data.is_empty() || data == "[DONE]" {
                continue;
            }
            let Ok(parsed) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            usage = parse_usage(&parsed).or(usage);
            if let Some(reason) = parsed["choices"][0]["finish_reason"].as_str() {
                finish_reason = Some(reason.to_owned());
            }
            let Some(delta) = parsed["choices"][0].get("delta") else {
                continue;
            };
            let reason_chunk = delta["reasoning_content"]
                .as_str()
                .or_else(|| delta["reasoning"].as_str())
                .unwrap_or_default();
            if !reason_chunk.is_empty() {
                reasoning.push_str(reason_chunk);
                on_reasoning(reason_chunk);
            }
            if let Some(text) = delta["content"].as_str()
                && !text.is_empty()
            {
                content.push_str(text);
                on_content(text);
            }
            if let Some(fragments) = delta["tool_calls"].as_array() {
                for (position, fragment) in fragments.iter().enumerate() {
                    let index = fragment["index"].as_u64().unwrap_or(position as u64);
                    let entry = calls.entry(index).or_default();
                    if let Some(id) = fragment["id"].as_str() {
                        entry.0 = id.to_owned();
                    }
                    if let Some(name) = fragment["function"]["name"].as_str() {
                        entry.1 = name.to_owned();
                    }
                    if let Some(args) = fragment["function"]["arguments"].as_str() {
                        entry.2.push_str(args);
                    }
                }
            }
        }
    }

    let tool_calls = calls
        .into_values()
        .enumerate()
        .filter(|(_, (_, name, _))| !name.is_empty())
        .map(|(position, (id, name, args))| ToolCall {
            id: if id.is_empty() {
                format!("stream_{position}")
            } else {
                id
            },
            name,
            args: parse_args(&args),
        })
        .collect();

    Ok(CompletionResult {
        content,
        reasoning,
        tool_calls,
        usage,
        finish_reason,
    })
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    #[derive(Clone)]
    struct Route {
        path: &'static str,
        status: u16,
        body: &'static str,
    }

    async fn spawn_server(routes: Vec<Route>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let routes = routes.clone();
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 8192];
                    let read = socket.read(&mut buffer).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                    let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    let route = routes
                        .into_iter()
                        .find(|route| route.path == path)
                        .unwrap_or(Route {
                            path: "/",
                            status: 404,
                            body: "{}",
                        });
                    let status = if route.status == 200 {
                        "200 OK"
                    } else {
                        "500 Internal Server Error"
                    };
                    let response = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        route.body.len(),
                        route.body
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        format!("http://{address}")
    }

    fn provider(base_url: String) -> StoredProvider {
        StoredProvider {
            base_url,
            model: "test-model".to_owned(),
            ..StoredProvider::default()
        }
    }

    #[tokio::test]
    async fn lists_models_and_backfills_ollama_context() {
        let base = spawn_server(vec![
            Route {
                path: "/v1/models",
                status: 200,
                body: r#"{"data":[{"id":"llama3","max_output_tokens":2048},{"id":"qwen","n_ctx":4096},{"id":"mystery"}]}"#,
            },
            Route {
                path: "/api/ps",
                status: 200,
                body: r#"{"models":[{"name":"llama3","context_length":8192}]}"#,
            },
            Route {
                path: "/api/show",
                status: 200,
                body: r#"{"parameters":"num_ctx 16384"}"#,
            },
        ])
        .await;

        let models = list_provider_models(
            &provider(format!("{base}/v1")),
            "secret",
            &CancellationToken::new(),
        )
        .await
        .expect("models");

        assert_eq!(models.len(), 3);
        assert_eq!(models[0].id, "llama3");
        assert_eq!(models[0].context_window, Some(8192));
        assert_eq!(models[0].max_tokens, Some(2048));
        assert_eq!(models[1].context_window, Some(4096));
        assert_eq!(models[2].context_window, Some(16384));
    }

    #[tokio::test]
    async fn tests_a_provider_completion() {
        let base = spawn_server(vec![Route {
            path: "/v1/chat/completions",
            status: 200,
            body: r#"{"choices":[{"message":{"content":" ok "}}]}"#,
        }])
        .await;

        let reply = test_provider(
            &provider(format!("{base}/v1")),
            "",
            &CancellationToken::new(),
        )
        .await
        .expect("reply");
        assert_eq!(reply, "ok");
    }

    #[tokio::test]
    async fn generates_and_cleans_a_commit_message() {
        let base = spawn_server(vec![Route {
            path: "/v1/chat/completions",
            status: 200,
            body: r#"{"choices":[{"message":{"content":"```\nAdd parser tests\n```"}}]}"#,
        }])
        .await;

        let message = generate_commit_message(
            &provider(format!("{base}/v1")),
            "",
            &CommitRule::default(),
            "diff --git a/a b/a\n+hello",
            &["Initial commit".to_owned()],
            &CancellationToken::new(),
        )
        .await
        .expect("commit message");
        assert_eq!(message, "Add parser tests");
    }

    #[tokio::test]
    async fn preserves_upstream_error_text() {
        let base = spawn_server(vec![Route {
            path: "/v1/models",
            status: 500,
            body: r#"{"error":"boom"}"#,
        }])
        .await;

        let error = list_provider_models(
            &provider(format!("{base}/v1")),
            "",
            &CancellationToken::new(),
        )
        .await
        .expect_err("must fail");
        assert!(
            error
                .to_string()
                .contains("AI endpoint 500: {\"error\":\"boom\"}")
        );
    }

    #[tokio::test]
    async fn parses_ollama_context_sources() {
        let parameters = serde_json::json!({ "parameters": "stop foo\nnum_ctx 32768" });
        assert_eq!(ollama_context(&parameters), Some(32768));

        let info = serde_json::json!({
            "model_info": { "general.architecture": "llama", "llama.context_length": 65536 }
        });
        assert_eq!(ollama_context(&info), Some(65536));

        assert_eq!(ollama_context(&serde_json::json!({})), None);
    }

    #[test]
    fn strips_openai_version_suffix() {
        assert_eq!(
            ollama_origin("http://localhost:11434/v1"),
            "http://localhost:11434"
        );
        assert_eq!(
            ollama_origin("http://localhost:11434/v1/"),
            "http://localhost:11434"
        );
        assert_eq!(
            ollama_origin("http://localhost:11434"),
            "http://localhost:11434"
        );
    }

    async fn spawn_stream_server(
        status: u16,
        content_type: &'static str,
        body: &'static str,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 8192];
                    let _ = socket.read(&mut buffer).await;
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    let response = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        format!("http://{address}")
    }

    #[tokio::test]
    async fn captures_finish_reason_from_json_and_stream_tail() {
        let base = spawn_server(vec![Route {
            path: "/v1/chat/completions",
            status: 200,
            body: r#"{"choices":[{"message":{"content":"hi"},"finish_reason":"length"}]}"#,
        }])
        .await;
        let json_result = chat_completion(
            &provider(format!("{base}/v1")),
            "",
            &serde_json::json!({ "model": "test-model", "messages": [] }),
            &CancellationToken::new(),
            &mut |_| {},
            &mut |_| {},
        )
        .await
        .expect("json completion");
        assert_eq!(json_result.finish_reason.as_deref(), Some("length"));

        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let stream_base = spawn_stream_server(200, "text/event-stream", body).await;
        let stream_result = chat_completion(
            &provider(format!("{stream_base}/v1")),
            "",
            &serde_json::json!({ "model": "test-model", "messages": [] }),
            &CancellationToken::new(),
            &mut |_| {},
            &mut |_| {},
        )
        .await
        .expect("stream completion");
        assert_eq!(stream_result.finish_reason.as_deref(), Some("length"));
    }

    #[tokio::test]
    async fn streams_content_reasoning_and_tool_calls() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"think\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"hi \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"a.txt\\\"}\"}}]}}]}\n\n",
            "data: {\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":4},\"choices\":[]}\n\n",
            "data: [DONE]\n\n"
        );
        let base = spawn_stream_server(200, "text/event-stream", body).await;
        let mut content = String::new();
        let mut reasoning = String::new();
        let result = chat_completion(
            &provider(format!("{base}/v1")),
            "",
            &serde_json::json!({ "model": "test-model", "messages": [] }),
            &CancellationToken::new(),
            &mut |chunk| content.push_str(chunk),
            &mut |chunk| reasoning.push_str(chunk),
        )
        .await
        .expect("stream");

        assert_eq!(content, "hi ");
        assert_eq!(reasoning, "think");
        assert_eq!(result.content, "hi ");
        assert_eq!(result.reasoning, "think");
        assert_eq!(result.tool_calls.len(), 1);
        assert_eq!(result.tool_calls[0].name, "read_file");
        assert_eq!(result.tool_calls[0].args["path"], "a.txt");
        assert_eq!(
            result.usage,
            Some(CompletionUsage {
                prompt_tokens: 10,
                completion_tokens: 4
            })
        );
    }

    #[tokio::test]
    async fn preserves_multibyte_characters_split_across_chunks() {
        use tokio::io::AsyncWriteExt;

        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"あ\"}}]}\n\ndata: [DONE]\n\n";
        let bytes = body.as_bytes().to_vec();
        let split = bytes
            .iter()
            .position(|byte| *byte >= 0x80)
            .expect("multibyte character")
            + 1;
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buffer = vec![0u8; 8192];
            let _ = socket.read(&mut buffer).await;
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            );
            socket.write_all(header.as_bytes()).await.expect("header");
            socket
                .write_all(&bytes[..split])
                .await
                .expect("first chunk");
            socket.flush().await.expect("flush");
            tokio::time::sleep(Duration::from_millis(50)).await;
            socket
                .write_all(&bytes[split..])
                .await
                .expect("second chunk");
        });

        let mut content = String::new();
        let result = chat_completion(
            &provider(format!("http://{address}/v1")),
            "",
            &serde_json::json!({ "model": "test-model", "messages": [] }),
            &CancellationToken::new(),
            &mut |chunk| content.push_str(chunk),
            &mut |_| {},
        )
        .await
        .expect("stream");

        assert_eq!(content, "あ");
        assert_eq!(result.content, "あ");
    }

    #[tokio::test]
    async fn times_out_a_stream_that_stalls_after_headers() {
        use tokio::io::AsyncWriteExt;

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buffer = vec![0u8; 8192];
            let _ = socket.read(&mut buffer).await;
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
                )
                .await
                .expect("headers");
            socket
                .write_all(b"data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n")
                .await
                .expect("partial event");
            socket.flush().await.expect("flush");
            tokio::time::sleep(Duration::from_secs(30)).await;
        });

        let started = std::time::Instant::now();
        let result = chat_completion(
            &provider(format!("http://{address}/v1")),
            "",
            &serde_json::json!({ "model": "test-model", "messages": [] }),
            &CancellationToken::new(),
            &mut |_| {},
            &mut |_| {},
        )
        .await;
        assert!(result.is_err(), "stalled stream must fail");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "timed out too slowly: {:?}",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn accepts_non_sse_json_for_streaming_requests() {
        let base = spawn_server(vec![Route {
            path: "/v1/chat/completions",
            status: 200,
            body: r#"{"choices":[{"message":{"content":"plain","tool_calls":[]}}]}"#,
        }])
        .await;
        let result = chat_completion(
            &provider(format!("{base}/v1")),
            "",
            &serde_json::json!({ "model": "test-model", "messages": [], "stream": true }),
            &CancellationToken::new(),
            &mut |_| {},
            &mut |_| {},
        )
        .await
        .expect("json fallback");
        assert_eq!(result.content, "plain");
    }

    #[tokio::test]
    async fn reports_context_overflow_with_llama_cpp_details() {
        let base = spawn_stream_server(
            400,
            "application/json",
            r#"{"error":"the request exceeds the available context size (4096 tokens), n_prompt_tokens 9000"}"#,
        )
        .await;
        let error = chat_completion(
            &provider(format!("{base}/v1")),
            "",
            &serde_json::json!({ "model": "test-model", "messages": [] }),
            &CancellationToken::new(),
            &mut |_| {},
            &mut |_| {},
        )
        .await
        .expect_err("overflow");
        let details = error.context_overflow().expect("details");
        assert_eq!(details.context_size, Some(4096));
        assert_eq!(details.prompt_tokens, Some(9000));
    }

    #[test]
    fn parses_context_overflow_shapes() {
        let llama =
            parse_context_overflow("n_ctx: 8192, n_prompt_tokens=9000 too many tokens", 400)
                .expect("llama");
        assert_eq!(llama.context_size, Some(8192));
        assert_eq!(llama.prompt_tokens, Some(9000));

        let vllm = parse_context_overflow(
            "This model's maximum context length is 4096 tokens. However, you requested 5000 tokens",
            400,
        )
        .expect("vllm");
        assert_eq!(vllm.context_size, Some(4096));

        let llama_cpp = parse_context_overflow(
            r#"{"error":{"code":400,"message":"request (65611 tokens) exceeds the available context size (65536 tokens), try increasing it","type":"exceed_context_size_error","n_prompt_tokens":65611,"n_ctx":65536}}"#,
            400,
        )
        .expect("llama.cpp fields");
        assert_eq!(llama_cpp.context_size, Some(65536));
        assert_eq!(llama_cpp.prompt_tokens, Some(65611));

        assert!(parse_context_overflow("rate limit exceeded", 429).is_none());
    }
}

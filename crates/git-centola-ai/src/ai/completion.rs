use super::*;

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

pub(super) const CONTEXT_SIZE_KEYS: &[&str] = &[
    "n_ctx",
    "context_length",
    "max_model_len",
    "max_context_length",
    "context_window",
    "context_size",
];

pub(super) const PROMPT_TOKEN_KEYS: &[&str] = &[
    "n_prompt_tokens",
    "prompt_tokens",
    "num_prompt_tokens",
    "input_tokens",
    "num_tokens",
];

pub(super) fn digits_after(text: &str, start: usize) -> Option<u32> {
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

pub(super) fn number_for_keys(text: &str, keys: &[&str]) -> Option<u32> {
    let lower = text.to_ascii_lowercase();
    for key in keys {
        let mut from = 0;
        while let Some(index) = lower[from..].find(key) {
            let at = from + index + key.len();
            let mut consumed = 0usize;
            let mut tail = &lower[at..];
            let trimmed = tail.trim_start();
            consumed += tail.len() - trimmed.len();
            tail = trimmed;
            if let Some(after_quote) = tail.strip_prefix('"') {
                consumed += 1;
                tail = after_quote;
                let trimmed = tail.trim_start();
                consumed += tail.len() - trimmed.len();
                tail = trimmed;
            }
            if tail.starts_with(':') || tail.starts_with('=') {
                consumed += 1;
                if let Some(value) = digits_after(&lower, at + consumed) {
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

pub(super) fn number_after_phrase(text: &str, phrase: &str) -> Option<u32> {
    let lower = text.to_ascii_lowercase();
    let index = lower.find(phrase)?;
    digits_after(&lower, index + phrase.len())
}

pub(super) fn parse_context_overflow(text: &str, status: u16) -> Option<ContextOverflowDetails> {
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

pub(super) fn parse_usage(raw: &Value) -> Option<CompletionUsage> {
    let usage = raw.get("usage")?;
    let prompt = usage.get("prompt_tokens")?.as_u64()?;
    let completion = usage.get("completion_tokens")?.as_u64()?;
    Some(CompletionUsage {
        prompt_tokens: prompt.min(u64::from(u32::MAX)) as u32,
        completion_tokens: completion.min(u64::from(u32::MAX)) as u32,
    })
}

pub(super) fn parse_args(raw: &str) -> Value {
    serde_json::from_str(raw)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(serde_json::Map::new()))
}

pub(super) fn parse_completion(raw: &Value) -> CompletionResult {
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
    if is_anthropic(&provider.base_url) {
        return super::anthropic::chat_completion(
            provider,
            api_key,
            body,
            cancel,
            on_content,
            on_reasoning,
        )
        .await;
    }
    let client = client()?;
    let url = format!("{}/chat/completions", openai_base(&provider.base_url));
    let mut request = client.post(&url).json(body);
    if !api_key.is_empty() {
        request = request.bearer_auth(api_key);
    }

    let response = tokio::select! {
        result = request.send() => result?,
        () = cancel.cancelled() => return Err(BackendError::Cancelled.into()),
        () = tokio::time::sleep(COMPLETION_TIMEOUT) => {
            return Err(completion_timeout_error("waiting for response headers"));
        }
    };

    let status = response.status();
    if !status.is_success() {
        let text = tokio::select! {
            result = response.text() => result.unwrap_or_default(),
            () = cancel.cancelled() => return Err(BackendError::Cancelled.into()),
            () = tokio::time::sleep(COMPLETION_TIMEOUT) => {
                return Err(completion_timeout_error("waiting for error response body"));
            }
        };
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
            return Err(completion_timeout_error("waiting for response body"));
        }
    };
    Ok(parse_completion(&raw))
}

pub(super) async fn read_stream(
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
                return Err(completion_timeout_error("idle while reading stream"));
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
            if parsed.get("error").is_some()
                || parsed.get("type").and_then(Value::as_str) == Some("error")
            {
                let message = parsed
                    .get("error")
                    .and_then(|error| {
                        error
                            .get("message")
                            .and_then(Value::as_str)
                            .or_else(|| error.as_str())
                    })
                    .or_else(|| parsed.get("message").and_then(Value::as_str))
                    .unwrap_or(data)
                    .to_owned();
                return Err(BackendError::Upstream(format!("AI stream error: {message}")).into());
            }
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

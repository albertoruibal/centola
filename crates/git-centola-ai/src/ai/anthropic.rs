use super::http::*;
use super::models::pick_number;
use super::*;

use git_centola_core::protocol::ToolCall;

fn apply_headers(request: reqwest::RequestBuilder, api_key: &str) -> reqwest::RequestBuilder {
    let request = request.header("anthropic-version", "2023-06-01");
    if api_key.is_empty() {
        request
    } else {
        request.header("x-api-key", api_key)
    }
}

pub(super) async fn list_models(
    provider: &StoredProvider,
    api_key: &str,
    cancel: &CancellationToken,
) -> Result<Vec<AiModelInfo>, BackendError> {
    let client = client()?;
    let base = anthropic_base(&provider.base_url);
    let mut models = Vec::new();
    let mut after_id: Option<String> = None;
    for _ in 0..20 {
        let url = match after_id.as_deref() {
            Some(id) => format!("{base}/models?after_id={}", url_encode(id)),
            None => format!("{base}/models"),
        };
        let raw =
            request_json_anthropic(&client, &url, api_key, None, PROBE_TIMEOUT, cancel).await?;
        models.extend(parse_models(&raw));
        let has_more = raw["has_more"].as_bool().unwrap_or(false);
        let last_id = raw["last_id"].as_str().unwrap_or_default().to_owned();
        if !has_more || last_id.is_empty() {
            break;
        }
        after_id = Some(last_id);
    }
    Ok(models)
}

fn url_encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn parse_models(raw: &Value) -> Vec<AiModelInfo> {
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
        models.push(AiModelInfo {
            id: id.to_owned(),
            context_window: pick_number(&[
                &entry["context_window"],
                &entry["max_input_tokens"],
                &entry["context_length"],
            ]),
            max_tokens: pick_number(&[&entry["max_output_tokens"], &entry["max_tokens"]]),
        });
    }
    models
}

pub(super) async fn test_provider(
    provider: &StoredProvider,
    api_key: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let body = serde_json::json!({
        "model": provider.model,
        "messages": [
            { "role": "system", "content": "Reply with the single word: ok" },
            { "role": "user", "content": "ping" }
        ],
        "max_tokens": 16
    });
    let result = chat_completion(provider, api_key, &body, cancel, &mut |_| {}, &mut |_| {})
        .await
        .map_err(|error| match error {
            ChatError::Backend(error) => error,
            ChatError::ContextOverflow { message, .. } => BackendError::Upstream(message),
        })?;
    let content = result.content.trim();
    if content.is_empty() {
        Ok("(empty response)".to_owned())
    } else {
        Ok(content.to_owned())
    }
}

pub(super) async fn text_completion(
    provider: &StoredProvider,
    api_key: &str,
    system: &str,
    user: &str,
    max_tokens: Option<u32>,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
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
    let result = chat_completion(provider, api_key, &body, cancel, &mut |_| {}, &mut |_| {})
        .await
        .map_err(|error| match error {
            ChatError::Backend(error) => error,
            ChatError::ContextOverflow { message, .. } => BackendError::Upstream(message),
        })?;
    Ok(result.content.trim().to_owned())
}

pub(super) async fn chat_completion(
    provider: &StoredProvider,
    api_key: &str,
    body: &Value,
    cancel: &CancellationToken,
    on_content: &mut (dyn FnMut(&str) + Send),
    on_reasoning: &mut (dyn FnMut(&str) + Send),
) -> Result<CompletionResult, ChatError> {
    let client = client()?;
    let url = format!("{}/messages", anthropic_base(&provider.base_url));
    let payload = translate_request(provider, body);
    let request = apply_headers(client.post(&url).json(&payload), api_key);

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
        if let Some(details) = super::completion::parse_context_overflow(&text, status.as_u16()) {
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
    Ok(parse_response(&raw))
}

pub(super) fn translate_request(provider: &StoredProvider, body: &Value) -> Value {
    let mut system_parts = Vec::new();
    let mut messages: Vec<Value> = Vec::new();

    if let Some(entries) = body["messages"].as_array() {
        for entry in entries {
            let role = entry["role"].as_str().unwrap_or("user");
            match role {
                "system" => {
                    if let Some(text) = content_text(&entry["content"])
                        && !text.is_empty()
                    {
                        system_parts.push(text);
                    }
                }
                "assistant" => {
                    let mut blocks = Vec::new();
                    if let Some(text) = content_text(&entry["content"])
                        && !text.is_empty()
                    {
                        blocks.push(json_text_block(text));
                    }
                    if let Some(calls) = entry["tool_calls"].as_array() {
                        for call in calls {
                            let name = call["function"]["name"]
                                .as_str()
                                .or_else(|| call["name"].as_str())
                                .unwrap_or_default();
                            if name.is_empty() {
                                continue;
                            }
                            let input = call["function"]["arguments"]
                                .as_str()
                                .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                                .or_else(|| {
                                    call["function"]["arguments"]
                                        .as_object()
                                        .map(|_| call["function"]["arguments"].clone())
                                })
                                .or_else(|| {
                                    call["input"].as_object().map(|_| call["input"].clone())
                                })
                                .filter(Value::is_object)
                                .unwrap_or_else(|| serde_json::json!({}));
                            blocks.push(serde_json::json!({
                                "type": "tool_use",
                                "id": call["id"].as_str().unwrap_or_default(),
                                "name": name,
                                "input": input,
                            }));
                        }
                    }
                    if !blocks.is_empty() {
                        push_message(&mut messages, "assistant", blocks);
                    }
                }
                "tool" => {
                    let block = serde_json::json!({
                        "type": "tool_result",
                        "tool_use_id": entry["tool_call_id"].as_str().unwrap_or_default(),
                        "content": content_text(&entry["content"]).unwrap_or_default(),
                    });
                    push_message(&mut messages, "user", vec![block]);
                }
                _ => {
                    let mut blocks = Vec::new();
                    if let Some(parts) = entry["content"].as_array() {
                        for part in parts {
                            if let Some(text) = part["text"].as_str() {
                                blocks.push(json_text_block(text.to_owned()));
                            } else if part["type"].as_str() == Some("image_url")
                                && let Some(url) = part["image_url"]["url"].as_str()
                                && let Some((media_type, data)) = parse_image_data_uri(url)
                            {
                                blocks.push(serde_json::json!({
                                    "type": "image",
                                    "source": {
                                        "type": "base64",
                                        "media_type": media_type,
                                        "data": data,
                                    }
                                }));
                            }
                        }
                    } else if let Some(text) = content_text(&entry["content"])
                        && !text.is_empty()
                    {
                        blocks.push(json_text_block(text));
                    }
                    if !blocks.is_empty() {
                        push_message(&mut messages, "user", blocks);
                    }
                }
            }
        }
    }

    if let Some(last) = messages.last_mut()
        && let Some(blocks) = last["content"].as_array_mut()
        && let Some(block) = blocks.last_mut()
    {
        block["cache_control"] = cache_control();
    }

    let mut request = serde_json::json!({
        "model": body["model"].as_str().unwrap_or(&provider.model),
        "messages": messages,
        "max_tokens": request_max_tokens(provider, body),
    });
    if !system_parts.is_empty() {
        let mut blocks: Vec<Value> = system_parts.into_iter().map(json_text_block).collect();
        if let Some(last) = blocks.last_mut() {
            last["cache_control"] = cache_control();
        }
        request["system"] = serde_json::json!(blocks);
    }
    if let Some(mut tools) = translate_tools(&body["tools"])
        && tools.as_array().is_some_and(|tools| !tools.is_empty())
    {
        if let Some(last) = tools.as_array_mut().and_then(|tools| tools.last_mut()) {
            last["cache_control"] = cache_control();
        }
        request["tools"] = tools;
        if let Some(choice) = translate_tool_choice(&body["tool_choice"]) {
            request["tool_choice"] = choice;
        }
    }
    for key in ["temperature", "top_p"] {
        if !body[key].is_null() {
            request[key] = body[key].clone();
        }
    }
    if !body["stop"].is_null() {
        request["stop_sequences"] = match &body["stop"] {
            Value::Array(_) => body["stop"].clone(),
            Value::String(_) => serde_json::json!([body["stop"]]),
            _ => Value::Null,
        };
    }
    if body["stream"].as_bool().unwrap_or(false) {
        request["stream"] = serde_json::json!(true);
    }
    request
}

/// Cap sent to Anthropic when the model is unlimited. Anthropic rejects a
/// `max_tokens` above the model's own maximum, and that maximum is not derivable
/// from the context window, so an unlimited model (the default) keeps this
/// conservative value instead of omitting the required field.
const UNLIMITED_MAX_TOKENS_FALLBACK: u32 = 4096;

fn request_max_tokens(provider: &StoredProvider, body: &Value) -> u32 {
    let requested = pick_number(&[&body["max_completion_tokens"], &body["max_tokens"]]);
    requested
        .or_else(|| (provider.max_tokens > 0).then_some(provider.max_tokens))
        .unwrap_or(UNLIMITED_MAX_TOKENS_FALLBACK)
}

fn content_text(content: &Value) -> Option<String> {
    content.as_str().map(ToOwned::to_owned).or_else(|| {
        content.as_array().map(|parts| {
            parts
                .iter()
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("")
        })
    })
}

fn json_text_block(text: String) -> Value {
    serde_json::json!({ "type": "text", "text": text })
}

/// Split a `data:<media-type>;base64,<payload>` URL into its media type and
/// base64 payload for Anthropic's `base64` image source.
fn parse_image_data_uri(url: &str) -> Option<(&str, &str)> {
    let rest = url.trim().strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    let media_type = meta.strip_suffix(";base64")?;
    if media_type.is_empty() || data.is_empty() {
        return None;
    }
    Some((media_type, data))
}

fn cache_control() -> Value {
    serde_json::json!({ "type": "ephemeral" })
}

fn push_message(messages: &mut Vec<Value>, role: &str, blocks: Vec<Value>) {
    if let Some(last) = messages.last_mut()
        && last["role"].as_str() == Some(role)
        && let Some(content) = last["content"].as_array_mut()
    {
        content.extend(blocks);
        return;
    }
    messages.push(serde_json::json!({ "role": role, "content": blocks }));
}

fn translate_tools(tools: &Value) -> Option<Value> {
    let entries = tools.as_array()?;
    let translated: Vec<Value> = entries
        .iter()
        .filter_map(|tool| {
            let function = tool.get("function").unwrap_or(tool);
            let name = function["name"].as_str()?;
            let mut result = serde_json::json!({
                "name": name,
                "input_schema": function["parameters"].as_object()
                    .map(|_| function["parameters"].clone())
                    .unwrap_or_else(|| serde_json::json!({ "type": "object", "properties": {} })),
            });
            if let Some(description) = function["description"].as_str() {
                result["description"] = serde_json::json!(description);
            }
            Some(result)
        })
        .collect();
    Some(Value::Array(translated))
}

fn translate_tool_choice(choice: &Value) -> Option<Value> {
    match choice {
        Value::String(value) => match value.as_str() {
            "auto" => Some(serde_json::json!({ "type": "auto" })),
            "required" | "any" => Some(serde_json::json!({ "type": "any" })),
            "none" => Some(serde_json::json!({ "type": "none" })),
            _ => None,
        },
        Value::Object(object) => {
            if let Some(name) = object
                .get("function")
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
            {
                return Some(serde_json::json!({ "type": "tool", "name": name }));
            }
            if object.get("type").and_then(Value::as_str) == Some("tool")
                && let Some(name) = object.get("name").and_then(Value::as_str)
            {
                return Some(serde_json::json!({ "type": "tool", "name": name }));
            }
            None
        }
        _ => None,
    }
}

fn parse_response(raw: &Value) -> CompletionResult {
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut tool_calls = Vec::new();
    if let Some(blocks) = raw["content"].as_array() {
        for block in blocks {
            match block["type"].as_str() {
                Some("text") => {
                    if let Some(text) = block["text"].as_str() {
                        content.push_str(text);
                    }
                }
                Some("thinking") => {
                    if let Some(text) = block["thinking"].as_str() {
                        reasoning.push_str(text);
                    }
                }
                Some("tool_use") => {
                    let name = block["name"].as_str().unwrap_or_default();
                    if name.is_empty() {
                        continue;
                    }
                    let args = block["input"]
                        .as_object()
                        .map(|_| block["input"].clone())
                        .unwrap_or_else(|| serde_json::json!({}));
                    tool_calls.push(ToolCall {
                        id: block["id"]
                            .as_str()
                            .map(ToOwned::to_owned)
                            .unwrap_or_else(|| format!("toolu_{}", tool_calls.len())),
                        name: name.to_owned(),
                        args,
                    });
                }
                _ => {}
            }
        }
    }
    let usage = parse_usage(raw);
    CompletionResult {
        content,
        reasoning,
        tool_calls,
        usage,
        finish_reason: map_stop_reason(raw["stop_reason"].as_str()),
    }
}

fn parse_usage(raw: &Value) -> Option<CompletionUsage> {
    let usage = raw.get("usage")?;
    let prompt = usage["input_tokens"].as_u64()?;
    let completion = usage["output_tokens"].as_u64().unwrap_or(0);
    Some(CompletionUsage {
        prompt_tokens: prompt.min(u64::from(u32::MAX)) as u32,
        completion_tokens: completion.min(u64::from(u32::MAX)) as u32,
    })
}

fn map_stop_reason(reason: Option<&str>) -> Option<String> {
    reason.map(|reason| {
        match reason {
            "end_turn" | "stop_sequence" => "stop",
            "max_tokens" => "length",
            "tool_use" => "tool_calls",
            other => other,
        }
        .to_owned()
    })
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
    let mut blocks: std::collections::BTreeMap<u64, StreamBlock> =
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
            if data.is_empty() {
                continue;
            }
            let Ok(event) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            match event["type"].as_str() {
                Some("message_start") => {
                    if let Some(parsed) = parse_usage(&event["message"]) {
                        usage = Some(parsed);
                    }
                }
                Some("content_block_start") => {
                    let index = event["index"].as_u64().unwrap_or(0);
                    let block = &event["content_block"];
                    match block["type"].as_str() {
                        Some("text") => {
                            if let Some(text) = block["text"].as_str()
                                && !text.is_empty()
                            {
                                content.push_str(text);
                                on_content(text);
                            }
                        }
                        Some("thinking") => {
                            if let Some(text) = block["thinking"].as_str()
                                && !text.is_empty()
                            {
                                reasoning.push_str(text);
                                on_reasoning(text);
                            }
                        }
                        Some("tool_use") => {
                            let entry = blocks.entry(index).or_default();
                            entry.id = block["id"].as_str().unwrap_or_default().to_owned();
                            entry.name = block["name"].as_str().unwrap_or_default().to_owned();
                            if block["input"]
                                .as_object()
                                .is_some_and(|input| !input.is_empty())
                            {
                                entry.args =
                                    serde_json::to_string(&block["input"]).unwrap_or_default();
                            }
                            entry.streamed = false;
                        }
                        _ => {}
                    }
                }
                Some("content_block_delta") => {
                    let index = event["index"].as_u64().unwrap_or(0);
                    let delta = &event["delta"];
                    match delta["type"].as_str() {
                        Some("text_delta") => {
                            if let Some(text) = delta["text"].as_str()
                                && !text.is_empty()
                            {
                                content.push_str(text);
                                on_content(text);
                            }
                        }
                        Some("thinking_delta") => {
                            if let Some(text) = delta["thinking"].as_str()
                                && !text.is_empty()
                            {
                                reasoning.push_str(text);
                                on_reasoning(text);
                            }
                        }
                        Some("input_json_delta") => {
                            if let Some(fragment) = delta["partial_json"].as_str() {
                                let entry = blocks.entry(index).or_default();
                                if entry.args.is_empty() || entry.streamed {
                                    entry.args.push_str(fragment);
                                    entry.streamed = true;
                                } else {
                                    entry.args = fragment.to_owned();
                                    entry.streamed = true;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Some("message_delta") => {
                    if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                        finish_reason = map_stop_reason(Some(reason));
                    }
                    if let Some(output) = event["usage"]["output_tokens"].as_u64() {
                        let prompt = event["usage"]["input_tokens"]
                            .as_u64()
                            .or_else(|| usage.as_ref().map(|usage| u64::from(usage.prompt_tokens)))
                            .unwrap_or(0);
                        usage = Some(CompletionUsage {
                            prompt_tokens: prompt.min(u64::from(u32::MAX)) as u32,
                            completion_tokens: output.min(u64::from(u32::MAX)) as u32,
                        });
                    }
                }
                Some("error") => {
                    let message = event["error"]["message"]
                        .as_str()
                        .or_else(|| event["message"].as_str())
                        .unwrap_or(data);
                    return Err(
                        BackendError::Upstream(format!("AI endpoint error: {message}")).into(),
                    );
                }
                _ => {}
            }
        }
    }

    let tool_calls = blocks
        .into_iter()
        .filter(|(_, block)| !block.name.is_empty())
        .map(|(index, block)| ToolCall {
            id: if block.id.is_empty() {
                format!("toolu_{index}")
            } else {
                block.id
            },
            name: block.name,
            args: serde_json::from_str(&block.args)
                .ok()
                .filter(Value::is_object)
                .unwrap_or_else(|| serde_json::json!({})),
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

#[derive(Default)]
struct StreamBlock {
    id: String,
    name: String,
    args: String,
    streamed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(max_tokens: u32) -> StoredProvider {
        StoredProvider {
            base_url: "https://api.anthropic.com/v1".to_owned(),
            model: "claude-sonnet-4".to_owned(),
            max_tokens,
            ..StoredProvider::default()
        }
    }

    #[test]
    fn marks_system_tools_and_latest_turn_for_prompt_caching() {
        let body = serde_json::json!({
            "model": "claude-sonnet-4",
            "messages": [
                { "role": "system", "content": "rules" },
                { "role": "user", "content": "fix it" },
                {
                    "role": "assistant",
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": { "name": "read_file", "arguments": "{\"path\":\"a.txt\"}" }
                    }]
                },
                { "role": "tool", "tool_call_id": "call_1", "content": "alpha" }
            ],
            "tools": [
                {
                    "type": "function",
                    "function": {
                        "name": "read_file",
                        "description": "Read",
                        "parameters": { "type": "object", "properties": {} }
                    }
                },
                {
                    "type": "function",
                    "function": {
                        "name": "bash",
                        "description": "Run",
                        "parameters": { "type": "object", "properties": {} }
                    }
                }
            ]
        });
        let request = translate_request(&provider(0), &body);
        assert_eq!(request["system"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(request["tools"][1]["cache_control"]["type"], "ephemeral");
        let messages = request["messages"].as_array().expect("messages");
        let last = messages.last().expect("last message");
        let blocks = last["content"].as_array().expect("blocks");
        assert_eq!(
            blocks.last().expect("last block")["cache_control"]["type"],
            "ephemeral"
        );
    }

    #[test]
    fn unlimited_models_still_send_a_numeric_max_tokens() {
        let body = serde_json::json!({});
        let unlimited = provider(0);
        assert_eq!(
            request_max_tokens(&unlimited, &body),
            UNLIMITED_MAX_TOKENS_FALLBACK
        );
        assert_eq!(request_max_tokens(&provider(1024), &body), 1024);

        // An explicit request cap always wins.
        let requested = serde_json::json!({ "max_tokens": 2048 });
        assert_eq!(request_max_tokens(&unlimited, &requested), 2048);
    }
}

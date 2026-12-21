use super::*;

/// Normalize a configured provider base URL to the OpenAI-compatible `/v1`
/// surface. Ollama advertises its native API at `…/api`, including the hosted
/// endpoint `https://ollama.com/api`, while the OpenAI-compatible routes live
/// under the sibling `/v1` prefix. Full endpoint URLs and host-only OpenAI or
/// Ollama bases are folded back to the same base.
pub(super) fn openai_base(base: &str) -> String {
    let mut base = base.trim_end_matches('/');
    for suffix in ["/chat/completions", "/completions", "/models"] {
        if let Some(prefix) = base.strip_suffix(suffix)
            && !prefix.is_empty()
        {
            base = prefix;
            break;
        }
    }
    if is_openrouter(base) {
        if base.ends_with("/api") {
            return format!("{base}/v1");
        }
        if base.ends_with("/api/v1") || base.ends_with("/v1") {
            return base.to_owned();
        }
        return format!("{base}/api/v1");
    }
    if let Some(prefix) = base.strip_suffix("/api")
        && !prefix.is_empty()
    {
        return format!("{prefix}/v1");
    }
    if needs_openai_v1(base) {
        return format!("{base}/v1");
    }
    base.to_owned()
}

pub(super) fn is_openrouter(base: &str) -> bool {
    let lower = base.to_ascii_lowercase();
    let rest = lower
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(&lower);
    let host = rest.split('/').next().unwrap_or_default();
    host == "openrouter.ai" || host.ends_with(".openrouter.ai")
}

fn needs_openai_v1(base: &str) -> bool {
    let lower = base.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "https://api.openai.com"
            | "http://api.openai.com"
            | "https://ollama.com"
            | "http://ollama.com"
            | "http://localhost:11434"
            | "http://127.0.0.1:11434"
    )
}

pub(super) fn is_anthropic(base: &str) -> bool {
    let trimmed = base.trim_end_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    let rest = lower
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(&lower);
    let host = rest.split('/').next().unwrap_or_default();
    host.contains("anthropic")
        || rest.contains("/anthropic")
        || rest.contains("/claude")
        || trimmed.ends_with("/messages")
}

pub(super) fn anthropic_base(base: &str) -> String {
    let mut base = base.trim_end_matches('/');
    if let Some(prefix) = base.strip_suffix("/messages")
        && !prefix.is_empty()
    {
        base = prefix;
    }
    if base.ends_with("/v1") {
        base.to_owned()
    } else {
        format!("{base}/v1")
    }
}

pub(super) fn client() -> Result<reqwest::Client, BackendError> {
    crate::http::ai_client()
}

pub(super) async fn request_json(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
    body: Option<&Value>,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<Value, BackendError> {
    request_json_with_headers(client, url, api_key, false, body, timeout, cancel).await
}

pub(super) async fn request_json_anthropic(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
    body: Option<&Value>,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<Value, BackendError> {
    request_json_with_headers(client, url, api_key, true, body, timeout, cancel).await
}

async fn request_json_with_headers(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
    anthropic: bool,
    body: Option<&Value>,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<Value, BackendError> {
    let mut request = if body.is_some() {
        client.post(url)
    } else {
        client.get(url)
    };
    if anthropic {
        request = request.header("anthropic-version", "2023-06-01");
        if !api_key.is_empty() {
            request = request.header("x-api-key", api_key);
        }
    } else if !api_key.is_empty() {
        request = request.bearer_auth(api_key);
    }
    if let Some(body) = body {
        request = request.json(body);
    }

    let deadline = tokio::time::Instant::now() + timeout;
    let timeout_error =
        || BackendError::Upstream(format!("AI request timed out after {}s", timeout.as_secs()));
    let response = tokio::select! {
        result = tokio::time::timeout_at(deadline, request.send()) => match result {
            Ok(result) => result?,
            Err(_) => return Err(timeout_error()),
        },
        () = cancel.cancelled() => return Err(BackendError::Cancelled),
    };

    let status = response.status();
    if !status.is_success() {
        let text = tokio::select! {
            result = tokio::time::timeout_at(deadline, response.text()) => match result {
                Ok(result) => result.unwrap_or_default(),
                Err(_) => return Err(timeout_error()),
            },
            () = cancel.cancelled() => return Err(BackendError::Cancelled),
        };
        return Err(BackendError::Upstream(format!(
            "AI endpoint {}: {}",
            status.as_u16(),
            text
        )));
    }

    tokio::select! {
        result = tokio::time::timeout_at(deadline, response.json::<Value>()) => match result {
            Ok(result) => Ok(result?),
            Err(_) => Err(timeout_error()),
        },
        () = cancel.cancelled() => Err(BackendError::Cancelled),
    }
}

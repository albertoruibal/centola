use super::*;

pub(super) async fn send_raw(
    account: &ForgeAccount,
    method: &Method,
    path: &str,
    body: Option<&Value>,
    cancel: &CancellationToken,
) -> Result<(u16, String), BackendError> {
    let client = crate::http::forge_client()?;
    let url = format!("{}{}", account.base_url, path);
    let mut request = client.request(method.clone(), &url);
    request = match account.kind {
        ForgeKind::GitLab => request.header("PRIVATE-TOKEN", &account.token),
        ForgeKind::GitHub => request
            .header("Authorization", format!("Bearer {}", account.token))
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28"),
    };
    if let Some(body) = body {
        request = request.json(body);
    }

    let deadline = tokio::time::Instant::now() + FORGE_TIMEOUT;
    let timeout_error = || {
        BackendError::Upstream(format!(
            "{} request timed out after {}s",
            account.label(),
            FORGE_TIMEOUT.as_secs()
        ))
    };
    let response = tokio::select! {
        result = tokio::time::timeout_at(deadline, request.send()) => match result {
            Ok(result) => result.map_err(|error| {
                BackendError::Upstream(format!(
                    "Could not reach {} at {}: {error}",
                    account.label(),
                    account.base_url
                ))
            })?,
            Err(_) => return Err(timeout_error()),
        },
        () = cancel.cancelled() => return Err(BackendError::Cancelled),
    };
    let status = response.status().as_u16();
    let text = tokio::select! {
        result = tokio::time::timeout_at(deadline, response.text()) => match result {
            Ok(result) => result?,
            Err(_) => return Err(timeout_error()),
        },
        () = cancel.cancelled() => return Err(BackendError::Cancelled),
    };
    Ok((status, text))
}

pub(super) async fn request(
    account: &ForgeAccount,
    method: Method,
    path: &str,
    body: Option<&Value>,
    cancel: &CancellationToken,
) -> Result<Value, BackendError> {
    let (status, text) = send_raw(account, &method, path, body, cancel).await?;
    if !(200..300).contains(&status) {
        return Err(BackendError::Upstream(format!(
            "{} {} {} → {}: {}",
            account.label(),
            method.as_str(),
            path,
            status,
            upstream_message(&text)
        )));
    }
    if text.trim().is_empty() {
        return Ok(Value::Object(serde_json::Map::new()));
    }
    serde_json::from_str(&text).map_err(|error| {
        BackendError::Upstream(format!(
            "{} returned invalid JSON: {error}",
            account.label()
        ))
    })
}

pub(super) fn upstream_message(text: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        if let Some(message) = value.get("message") {
            return message.to_string();
        }
        if let Some(error) = value.get("error").and_then(Value::as_str) {
            return error.to_owned();
        }
    }
    text.to_owned()
}

pub(super) fn encode_component(value: &str) -> String {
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

pub(super) fn encode_repo(repo: &str) -> String {
    repo.split('/')
        .map(encode_component)
        .collect::<Vec<_>>()
        .join("/")
}

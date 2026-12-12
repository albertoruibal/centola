use super::*;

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

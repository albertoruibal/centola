use super::*;

pub(super) async fn request_status(
    account: &ForgeAccount,
    method: Method,
    path: &str,
    body: Option<&Value>,
    cancel: &CancellationToken,
) -> Result<(u16, Value), BackendError> {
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
    let response = tokio::select! {
        result = request.send() => result.map_err(|error| {
            BackendError::Upstream(format!(
                "Could not reach {} at {}: {error}",
                account.label(),
                account.base_url
            ))
        })?,
        () = cancel.cancelled() => return Err(BackendError::Cancelled),
        () = tokio::time::sleep(FORGE_TIMEOUT) => {
            return Err(BackendError::Upstream(format!(
                "{} request timed out after {}s",
                account.label(),
                FORGE_TIMEOUT.as_secs()
            )));
        }
    };
    let status = response.status().as_u16();
    let text = response.text().await?;
    if (300..400).contains(&status) {
        return Err(BackendError::Upstream(format!(
            "{} redirected the request (HTTP {status}); refusing to follow redirects to protect credentials",
            account.label()
        )));
    }
    let value = serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text));
    Ok((status, value))
}

pub async fn approve(
    account: &ForgeAccount,
    iid: u64,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let project = account.require_project()?;
    match account.kind {
        ForgeKind::GitLab => {
            let path = format!(
                "/api/v4/projects/{}/merge_requests/{iid}/approve",
                encode_component(project)
            );
            request(account, Method::POST, &path, None, cancel).await?;
        }
        ForgeKind::GitHub => {
            let path = format!("/repos/{}/pulls/{iid}/reviews", encode_repo(project));
            let body = serde_json::json!({
                "event": "APPROVE",
                "body": "Approved from Centola."
            });
            request(account, Method::POST, &path, Some(&body), cancel).await?;
        }
    }
    Ok(())
}

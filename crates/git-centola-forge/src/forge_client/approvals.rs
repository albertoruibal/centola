use super::*;

pub(super) async fn request_status(
    account: &ForgeAccount,
    method: Method,
    path: &str,
    body: Option<&Value>,
    cancel: &CancellationToken,
) -> Result<(u16, Value), BackendError> {
    let (status, text) = send_raw(account, &method, path, body, cancel).await?;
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

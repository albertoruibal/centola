use super::*;

/// Post one approved review comment, anchored to a line when the forge supports it.
pub async fn post_comment(
    account: &ForgeAccount,
    iid: u64,
    comment: &git_centola_types::ReviewComment,
    refs: &DiffRefs,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let project = account.require_project()?;
    match account.kind {
        ForgeKind::GitLab => {
            let mut body = serde_json::json!({ "body": comment.body });
            if !refs.head_sha.is_empty()
                && (comment.new_line.is_some() || comment.old_line.is_some())
            {
                let mut position = serde_json::json!({
                    "position_type": "text",
                    "base_sha": refs.base_sha,
                    "head_sha": refs.head_sha,
                    "start_sha": refs.start_sha,
                    "new_path": comment.file_path,
                    "old_path": comment.file_path,
                });
                if let Some(line) = comment.new_line {
                    position["new_line"] = serde_json::json!(line);
                }
                if let Some(line) = comment.old_line {
                    position["old_line"] = serde_json::json!(line);
                }
                body["position"] = position;
            }
            let path = format!(
                "/api/v4/projects/{}/merge_requests/{iid}/discussions",
                encode_component(project)
            );
            let raw = request(account, Method::POST, &path, Some(&body), cancel).await?;
            Ok(raw["id"].as_str().unwrap_or_default().to_owned())
        }
        ForgeKind::GitHub => {
            let repo = encode_repo(project);
            let Some(new_line) = comment.new_line else {
                if comment.old_line.is_none() || refs.head_sha.is_empty() {
                    return post_issue_comment(account, &repo, iid, &comment.body, cancel).await;
                }
                let body = serde_json::json!({
                    "body": comment.body,
                    "commit_id": refs.head_sha,
                    "path": comment.file_path,
                    "line": comment.old_line,
                    "side": "LEFT",
                });
                return post_github_comment(account, &repo, iid, &body, &comment.body, cancel)
                    .await;
            };
            if refs.head_sha.is_empty() {
                return post_issue_comment(account, &repo, iid, &comment.body, cancel).await;
            }
            let mut body = serde_json::json!({
                "body": comment.body,
                "commit_id": refs.head_sha,
                "path": comment.file_path,
                "line": new_line,
                "side": "RIGHT",
            });
            if let Some(old_line) = comment.old_line
                && old_line < new_line
            {
                body["start_line"] = serde_json::json!(old_line);
                body["start_side"] = serde_json::json!("LEFT");
            }
            let path = format!("/repos/{repo}/pulls/{iid}/comments");
            let (status, raw) =
                request_status(account, Method::POST, &path, Some(&body), cancel).await?;
            if (200..300).contains(&status) {
                return Ok(string_value(&raw, "id")
                    .or_else(|| string_value(&raw, "html_url"))
                    .unwrap_or_default());
            }
            if status != 422 && status != 404 {
                return Err(BackendError::Upstream(format!(
                    "{} POST {} → {}: {}",
                    account.label(),
                    path,
                    status,
                    raw
                )));
            }
            if body.get("start_line").is_some() {
                let single = serde_json::json!({
                    "body": comment.body,
                    "commit_id": refs.head_sha,
                    "path": comment.file_path,
                    "line": new_line,
                    "side": "RIGHT",
                });
                if let Ok((status, raw)) =
                    request_status(account, Method::POST, &path, Some(&single), cancel).await
                    && (200..300).contains(&status)
                {
                    return Ok(string_value(&raw, "id")
                        .or_else(|| string_value(&raw, "html_url"))
                        .unwrap_or_default());
                }
            }
            post_issue_comment(account, &repo, iid, &comment.body, cancel).await
        }
    }
}

pub(super) async fn post_github_comment(
    account: &ForgeAccount,
    repo: &str,
    iid: u64,
    body: &Value,
    text: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let path = format!("/repos/{repo}/pulls/{iid}/comments");
    let (status, raw) = request_status(account, Method::POST, &path, Some(body), cancel).await?;
    if (200..300).contains(&status) {
        return Ok(string_value(&raw, "id")
            .or_else(|| string_value(&raw, "html_url"))
            .unwrap_or_default());
    }
    if status == 422 || status == 404 {
        return post_issue_comment(account, repo, iid, text, cancel).await;
    }
    Err(BackendError::Upstream(format!(
        "{} POST {} → {}: {}",
        account.label(),
        path,
        status,
        raw
    )))
}

pub(super) async fn post_issue_comment(
    account: &ForgeAccount,
    repo: &str,
    iid: u64,
    body: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let path = format!("/repos/{repo}/issues/{iid}/comments");
    let raw = request(
        account,
        Method::POST,
        &path,
        Some(&serde_json::json!({ "body": body })),
        cancel,
    )
    .await?;
    Ok(string_value(&raw, "id")
        .or_else(|| string_value(&raw, "html_url"))
        .unwrap_or_default())
}

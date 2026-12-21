use super::*;

/// Post one approved review comment, anchored to a line when the forge supports it.
pub async fn post_comment(
    account: &ForgeAccount,
    iid: u64,
    comment: &ReviewComment,
    refs: &DiffRefs,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let project = account.require_project()?;
    match account.kind {
        ForgeKind::GitLab => {
            let body = gitlab_discussion_body(comment, refs)?;
            let path = format!(
                "/api/v4/projects/{}/merge_requests/{iid}/discussions",
                encode_component(project)
            );
            let raw = request(account, Method::POST, &path, Some(&body), cancel).await?;
            Ok(raw["id"].as_str().unwrap_or_default().to_owned())
        }
        ForgeKind::GitHub => {
            let repo = encode_repo(project);
            let suggestion = has_suggestion(comment);
            let Some(new_line) = comment.new_line else {
                if suggestion {
                    return Err(BackendError::InvalidInput(
                        "A code suggestion needs a new-side line anchor".to_owned(),
                    ));
                }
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
                if suggestion {
                    return Err(BackendError::InvalidInput(
                        "A code suggestion needs a head commit".to_owned(),
                    ));
                }
                return post_issue_comment(account, &repo, iid, &comment.body, cancel).await;
            }
            let body = github_review_comment_body(comment, refs, new_line);
            let path = format!("/repos/{repo}/pulls/{iid}/comments");
            let (status, raw) =
                request_status(account, Method::POST, &path, Some(&body), cancel).await?;
            if (200..300).contains(&status) {
                return Ok(string_value(&raw, "id")
                    .or_else(|| string_value(&raw, "html_url"))
                    .unwrap_or_default());
            }
            if suggestion {
                return Err(BackendError::Upstream(format!(
                    "{} POST {} → {}: {}",
                    account.label(),
                    path,
                    status,
                    raw
                )));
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

fn has_suggestion(comment: &ReviewComment) -> bool {
    comment
        .suggestion
        .as_deref()
        .is_some_and(|text| !text.trim().is_empty())
}

fn gitlab_discussion_body(comment: &ReviewComment, refs: &DiffRefs) -> Result<Value, BackendError> {
    let suggestion = has_suggestion(comment);
    let mut body = serde_json::json!({ "body": comment.body_for(ForgeKind::GitLab) });
    if suggestion {
        let Some(line) = comment.new_line else {
            return Err(BackendError::InvalidInput(
                "A code suggestion needs a new-side line anchor".to_owned(),
            ));
        };
        if refs.head_sha.is_empty() {
            return Err(BackendError::InvalidInput(
                "A code suggestion needs a head commit".to_owned(),
            ));
        }
        let mut position = serde_json::json!({
            "position_type": "text",
            "base_sha": refs.base_sha,
            "head_sha": refs.head_sha,
            "start_sha": refs.start_sha,
            "new_path": comment.file_path,
            "old_path": comment.file_path,
            "new_line": line,
        });
        if let Some(old_line) = comment.old_line {
            position["old_line"] = serde_json::json!(old_line);
        }
        body["position"] = position;
    } else if !refs.head_sha.is_empty()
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
    Ok(body)
}

fn github_review_comment_body(comment: &ReviewComment, refs: &DiffRefs, new_line: u32) -> Value {
    let mut body = serde_json::json!({
        "body": comment.body_for(ForgeKind::GitHub),
        "commit_id": refs.head_sha,
        "path": comment.file_path,
        "line": new_line,
        "side": "RIGHT",
    });
    if has_suggestion(comment)
        && let Some((start, end)) = comment.suggestion_range()
        && start < end
    {
        body["start_line"] = serde_json::json!(start);
        body["start_side"] = serde_json::json!("RIGHT");
    }
    body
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

#[cfg(test)]
mod tests {
    use super::*;
    use git_centola_types::{ReviewCommentStage, ReviewCommentStatus, ReviewSeverity};

    fn comment(new_line: Option<u32>, old_line: Option<u32>) -> ReviewComment {
        ReviewComment {
            id: "c1".to_owned(),
            file_path: "src/a.rs".to_owned(),
            old_line,
            new_line,
            severity: ReviewSeverity::Warning,
            body: "explain".to_owned(),
            suggestion: None,
            suggestion_start_line: None,
            status: ReviewCommentStatus::Pending,
            stage: ReviewCommentStage::Parsed,
            hidden: false,
            discussion_id: None,
            error: None,
        }
    }

    fn refs() -> DiffRefs {
        DiffRefs {
            base_sha: "base".to_owned(),
            head_sha: "head".to_owned(),
            start_sha: "start".to_owned(),
        }
    }

    #[test]
    fn builds_gitlab_suggestion_offsets() {
        let mut comment = comment(Some(10), None);
        comment.suggestion = Some("fixed\nlines".to_owned());
        comment.suggestion_start_line = Some(8);
        let body = gitlab_discussion_body(&comment, &refs()).expect("body");
        assert!(
            body["body"]
                .as_str()
                .expect("body")
                .contains("```suggestion:-2+0\nfixed\nlines\n```")
        );
        assert_eq!(body["position"]["new_line"], 10);
        assert_eq!(body["position"]["new_path"], "src/a.rs");
        assert!(body["position"].get("old_line").is_none());
    }

    #[test]
    fn gitlab_suggestion_requires_a_head_commit() {
        let mut comment = comment(Some(10), None);
        comment.suggestion = Some("fixed".to_owned());
        let mut refs = refs();
        refs.head_sha.clear();
        assert!(gitlab_discussion_body(&comment, &refs).is_err());
    }

    #[test]
    fn gitlab_context_suggestion_keeps_the_old_anchor() {
        let mut comment = comment(Some(10), Some(9));
        comment.suggestion = Some("fixed".to_owned());
        comment.suggestion_start_line = Some(10);
        let body = gitlab_discussion_body(&comment, &refs()).expect("body");
        assert_eq!(body["position"]["old_line"], 9);
    }

    #[test]
    fn builds_github_suggestion_range() {
        let mut comment = comment(Some(10), None);
        comment.suggestion = Some("fixed\nlines".to_owned());
        comment.suggestion_start_line = Some(8);
        let body = github_review_comment_body(&comment, &refs(), 10);
        assert_eq!(body["line"], 10);
        assert_eq!(body["start_line"], 8);
        assert_eq!(body["start_side"], "RIGHT");
        assert_eq!(body["side"], "RIGHT");
        assert!(
            body["body"]
                .as_str()
                .expect("body")
                .contains("```suggestion\nfixed\nlines\n```")
        );
    }

    #[test]
    fn github_single_line_suggestion_has_no_start_line() {
        let mut comment = comment(Some(10), None);
        comment.suggestion = Some("fixed\nlines".to_owned());
        let body = github_review_comment_body(&comment, &refs(), 10);
        assert!(body.get("start_line").is_none());
        assert_eq!(body["line"], 10);
    }

    #[test]
    fn github_plain_comments_stay_single_line_anchored() {
        let comment = comment(Some(10), None);
        let body = github_review_comment_body(&comment, &refs(), 10);
        assert!(body.get("start_line").is_none());
        assert!(body.get("start_side").is_none());
        assert_eq!(body["line"], 10);
        assert_eq!(body["body"], "explain");
    }
}

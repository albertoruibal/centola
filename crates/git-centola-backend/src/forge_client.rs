use std::collections::HashMap;
use std::time::Duration;

use reqwest::Method;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use git_centola_types::{DiffRefs, ForgeKind, ReviewChanges, ReviewFile, ReviewRequest};

use crate::config::Settings;
use crate::error::BackendError;
use crate::exec::{run_git, run_git_checked};
use crate::forge::{hidden_head_ref, project_from_remote};
use crate::repo::validate_ref_name;

const FORGE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct ForgeAccount {
    pub kind: ForgeKind,
    pub base_url: String,
    pub token: String,
    pub project: Option<String>,
}

impl ForgeAccount {
    pub fn from_settings(settings: &Settings, kind: ForgeKind, origin: Option<&str>) -> Self {
        let project = origin.and_then(project_from_remote);
        match kind {
            ForgeKind::GitLab => Self {
                kind,
                base_url: settings
                    .gitlab
                    .base_url
                    .trim()
                    .trim_end_matches('/')
                    .to_owned(),
                token: settings.gitlab_token(),
                project,
            },
            ForgeKind::GitHub => Self {
                kind,
                base_url: settings
                    .github
                    .base_url
                    .trim()
                    .trim_end_matches('/')
                    .to_owned(),
                token: settings.github_token(),
                project,
            },
        }
    }

    fn label(&self) -> &'static str {
        match self.kind {
            ForgeKind::GitLab => "GitLab",
            ForgeKind::GitHub => "GitHub",
        }
    }

    fn require_project(&self) -> Result<&str, BackendError> {
        self.project.as_deref().ok_or_else(|| {
            BackendError::Upstream(format!(
                "No {} project: add an `origin` remote",
                self.label()
            ))
        })
    }
}

pub async fn test(
    account: &ForgeAccount,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let (path, field) = match account.kind {
        ForgeKind::GitLab => ("/api/v4/user", "username"),
        ForgeKind::GitHub => ("/user", "login"),
    };
    let raw = request(account, Method::GET, path, None, cancel).await?;
    Ok(raw[field]
        .as_str()
        .filter(|value| !value.is_empty())
        .unwrap_or("authenticated")
        .to_owned())
}

pub async fn list_requests(
    account: &ForgeAccount,
    cancel: &CancellationToken,
) -> Result<Vec<ReviewRequest>, BackendError> {
    let project = account.require_project()?;
    let path = match account.kind {
        ForgeKind::GitLab => format!(
            "/api/v4/projects/{}/merge_requests?state=opened&order_by=updated_at&per_page=50",
            encode_component(project)
        ),
        ForgeKind::GitHub => format!(
            "/repos/{}/pulls?state=open&sort=updated&direction=desc&per_page=50",
            encode_repo(project)
        ),
    };
    let raw = request(account, Method::GET, &path, None, cancel).await?;
    let Some(entries) = raw.as_array() else {
        return Ok(Vec::new());
    };
    let mut requests = entries
        .iter()
        .filter_map(Value::as_object)
        .map(|raw| match account.kind {
            ForgeKind::GitLab => map_gitlab_request(raw),
            ForgeKind::GitHub => map_github_request(raw),
        })
        .collect::<Vec<_>>();
    fill_approvals(account, &mut requests, cancel).await;
    Ok(requests)
}

struct ApprovalInfo {
    approved: bool,
    approvals: u32,
    approvals_required: u32,
}

async fn fill_approvals(
    account: &ForgeAccount,
    requests: &mut [ReviewRequest],
    cancel: &CancellationToken,
) {
    const MAX_CONCURRENT: usize = 8;
    for chunk in requests.chunks_mut(MAX_CONCURRENT) {
        let mut tasks = tokio::task::JoinSet::new();
        for request in chunk.iter() {
            let account = account.clone();
            let cancel = cancel.clone();
            let iid = request.iid;
            tasks.spawn(async move {
                let approval = fetch_approval(&account, iid, &cancel).await.ok();
                (iid, approval)
            });
        }
        let mut approvals = HashMap::new();
        while let Some(result) = tasks.join_next().await {
            if let Ok((iid, Some(approval))) = result {
                approvals.insert(iid, approval);
            }
        }
        for request in chunk.iter_mut() {
            if let Some(approval) = approvals.remove(&request.iid) {
                request.approved = approval.approved;
                request.approvals = approval.approvals;
                request.approvals_required = approval.approvals_required;
            }
        }
    }
}

async fn fetch_approval(
    account: &ForgeAccount,
    iid: u64,
    cancel: &CancellationToken,
) -> Result<ApprovalInfo, BackendError> {
    let project = account.require_project()?;
    match account.kind {
        ForgeKind::GitLab => {
            let path = format!(
                "/api/v4/projects/{}/merge_requests/{iid}/approvals",
                encode_component(project)
            );
            let raw = request(account, Method::GET, &path, None, cancel).await?;
            Ok(ApprovalInfo {
                approved: raw["approved"].as_bool().unwrap_or(false),
                approvals: raw["approved_by"]
                    .as_array()
                    .map_or(0, |users| users.len() as u32),
                approvals_required: raw["approvals_required"]
                    .as_u64()
                    .unwrap_or(0)
                    .min(u64::from(u32::MAX)) as u32,
            })
        }
        ForgeKind::GitHub => {
            let repo = encode_repo(project);
            let mut latest: HashMap<String, (u64, String)> = HashMap::new();
            for page in 1..=10 {
                let path = format!("/repos/{repo}/pulls/{iid}/reviews?per_page=100&page={page}");
                let raw = request(account, Method::GET, &path, None, cancel).await?;
                let Some(entries) = raw.as_array() else {
                    break;
                };
                if entries.is_empty() {
                    break;
                }
                for entry in entries.iter().filter_map(Value::as_object) {
                    let state = string_field(entry, "state");
                    if !matches!(
                        state.as_str(),
                        "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED"
                    ) {
                        continue;
                    }
                    let user = nested_string_field(entry, "user", "login");
                    if user.is_empty() {
                        continue;
                    }
                    let id = number_field(entry, "id");
                    let latest_review = latest.entry(user).or_insert((0, String::new()));
                    if id >= latest_review.0 {
                        *latest_review = (id, state);
                    }
                }
                if entries.len() < 100 {
                    break;
                }
            }
            let approvals = latest
                .values()
                .filter(|(_, state)| state == "APPROVED")
                .count() as u32;
            let changes_requested = latest
                .values()
                .any(|(_, state)| state == "CHANGES_REQUESTED");
            Ok(ApprovalInfo {
                approved: approvals > 0 && !changes_requested,
                approvals,
                approvals_required: 0,
            })
        }
    }
}

pub async fn get_changes(
    account: &ForgeAccount,
    iid: u64,
    cancel: &CancellationToken,
) -> Result<ReviewChanges, BackendError> {
    let project = account.require_project()?;
    match account.kind {
        ForgeKind::GitLab => {
            let path = format!(
                "/api/v4/projects/{}/merge_requests/{iid}/changes",
                encode_component(project)
            );
            let raw = request(account, Method::GET, &path, None, cancel).await?;
            let raw = raw.as_object().ok_or_else(|| {
                BackendError::Upstream("GitLab returned an invalid merge request".to_owned())
            })?;
            let files = raw
                .get("changes")
                .and_then(Value::as_array)
                .map(|changes| {
                    changes
                        .iter()
                        .filter_map(Value::as_object)
                        .map(map_gitlab_file)
                        .collect()
                })
                .unwrap_or_default();
            Ok(ReviewChanges {
                forge: ForgeKind::GitLab,
                mr: map_gitlab_request(raw),
                files,
                diff_refs: DiffRefs {
                    base_sha: nested_string_field(raw, "diff_refs", "base_sha"),
                    head_sha: nested_string_field(raw, "diff_refs", "head_sha"),
                    start_sha: nested_string_field(raw, "diff_refs", "start_sha"),
                },
                commit: None,
                compare: None,
            })
        }
        ForgeKind::GitHub => {
            let repo = encode_repo(project);
            let raw = request(
                account,
                Method::GET,
                &format!("/repos/{repo}/pulls/{iid}"),
                None,
                cancel,
            )
            .await?;
            let raw = raw.as_object().ok_or_else(|| {
                BackendError::Upstream("GitHub returned an invalid pull request".to_owned())
            })?;
            let files = fetch_github_files(account, &repo, iid, cancel).await?;
            let base_sha = nested_string_field(raw, "base", "sha");
            let head_sha = nested_string_field(raw, "head", "sha");
            Ok(ReviewChanges {
                forge: ForgeKind::GitHub,
                mr: map_github_request(raw),
                files,
                diff_refs: DiffRefs {
                    base_sha: base_sha.clone(),
                    head_sha,
                    start_sha: base_sha,
                },
                commit: None,
                compare: None,
            })
        }
    }
}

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

async fn post_github_comment(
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

async fn post_issue_comment(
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

fn string_value(raw: &Value, key: &str) -> Option<String> {
    match raw.get(key) {
        Some(Value::String(value)) => Some(value.clone()),
        Some(Value::Number(value)) => Some(value.to_string()),
        _ => None,
    }
}

async fn request_status(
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

async fn fetch_github_files(
    account: &ForgeAccount,
    repo: &str,
    iid: u64,
    cancel: &CancellationToken,
) -> Result<Vec<ReviewFile>, BackendError> {
    let mut files = Vec::new();
    for page in 1..=30 {
        let path = format!("/repos/{repo}/pulls/{iid}/files?per_page=100&page={page}");
        let raw = request(account, Method::GET, &path, None, cancel).await?;
        let Some(entries) = raw.as_array() else {
            break;
        };
        if entries.is_empty() {
            break;
        }
        for entry in entries.iter().filter_map(Value::as_object) {
            let new_path = string_field(entry, "filename");
            let old_path = entry
                .get("previous_filename")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| new_path.clone());
            let status = string_field(entry, "status");
            files.push(ReviewFile {
                old_path,
                new_path,
                new_file: status == "added",
                deleted_file: status == "removed",
                renamed_file: status == "renamed",
                diff: string_field(entry, "patch"),
                binary: None,
                is_submodule: None,
            });
        }
        if entries.len() < 100 {
            break;
        }
    }
    Ok(files)
}

fn map_gitlab_request(raw: &serde_json::Map<String, Value>) -> ReviewRequest {
    ReviewRequest {
        iid: number_field(raw, "iid"),
        title: string_field(raw, "title"),
        author: raw["author"]["name"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        source_branch: string_field(raw, "source_branch"),
        target_branch: string_field(raw, "target_branch"),
        state: string_field(raw, "state"),
        web_url: string_field(raw, "web_url"),
        updated_at: string_field(raw, "updated_at"),
        draft: raw["draft"].as_bool().unwrap_or(false),
        approved: false,
        approvals: 0,
        approvals_required: 0,
    }
}

fn map_gitlab_file(raw: &serde_json::Map<String, Value>) -> ReviewFile {
    ReviewFile {
        old_path: string_field(raw, "old_path"),
        new_path: string_field(raw, "new_path"),
        new_file: bool_field(raw, "new_file"),
        deleted_file: bool_field(raw, "deleted_file"),
        renamed_file: bool_field(raw, "renamed_file"),
        diff: string_field(raw, "diff"),
        binary: None,
        is_submodule: None,
    }
}

fn map_github_request(raw: &serde_json::Map<String, Value>) -> ReviewRequest {
    let state = string_field(raw, "state");
    ReviewRequest {
        iid: number_field(raw, "number"),
        title: string_field(raw, "title"),
        author: raw["user"]["login"].as_str().unwrap_or_default().to_owned(),
        source_branch: nested_string_field(raw, "head", "ref"),
        target_branch: nested_string_field(raw, "base", "ref"),
        state: if state == "open" {
            "opened".to_owned()
        } else {
            state
        },
        web_url: string_field(raw, "html_url"),
        updated_at: string_field(raw, "updated_at"),
        draft: bool_field(raw, "draft"),
        approved: false,
        approvals: 0,
        approvals_required: 0,
    }
}

fn string_field(raw: &serde_json::Map<String, Value>, key: &str) -> String {
    raw.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn number_field(raw: &serde_json::Map<String, Value>, key: &str) -> u64 {
    raw.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn bool_field(raw: &serde_json::Map<String, Value>, key: &str) -> bool {
    raw.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn nested_string_field(raw: &serde_json::Map<String, Value>, parent: &str, key: &str) -> String {
    raw.get(parent)
        .and_then(Value::as_object)
        .map(|raw| string_field(raw, key))
        .unwrap_or_default()
}

async fn request(
    account: &ForgeAccount,
    method: Method,
    path: &str,
    body: Option<&Value>,
    cancel: &CancellationToken,
) -> Result<Value, BackendError> {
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

    let status = response.status();
    let text = response.text().await?;
    if !status.is_success() {
        return Err(BackendError::Upstream(format!(
            "{} {} {} → {}: {}",
            account.label(),
            method.as_str(),
            path,
            status.as_u16(),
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

fn upstream_message(text: &str) -> String {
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

fn encode_component(value: &str) -> String {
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

fn encode_repo(repo: &str) -> String {
    repo.split('/')
        .map(encode_component)
        .collect::<Vec<_>>()
        .join("/")
}

// --- read-only git helpers ---

pub async fn has_commit(
    repo_path: impl AsRef<std::path::Path>,
    sha: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    if sha.trim().is_empty() {
        return Ok(false);
    }
    let output = run_git(
        repo_path,
        &[
            "cat-file".to_owned(),
            "-e".to_owned(),
            format!("{}^{{commit}}", sha.trim()),
        ],
        cancel,
    )
    .await?;
    Ok(output.status.success())
}

pub async fn ensure_refs(
    repo_path: impl AsRef<std::path::Path>,
    changes: &ReviewChanges,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let path = repo_path.as_ref();
    let sha = changes.diff_refs.head_sha.trim();
    if sha.is_empty() {
        return Err(BackendError::InvalidInput(
            "Request has no head SHA".to_owned(),
        ));
    }
    if has_commit(path, sha, cancel).await? {
        return Ok(false);
    }

    let remote = pick_remote(path, cancel).await?;
    let Some(remote) = remote else {
        return Err(BackendError::Upstream(
            "No git remote configured to fetch the request commit from".to_owned(),
        ));
    };

    let head_ref = crate::forge::request_head_ref(changes.forge, changes.mr.iid);
    let hidden_ref = hidden_head_ref(changes.forge, changes.mr.iid);
    let head_fetch = run_git(
        path,
        &[
            "fetch".to_owned(),
            "--no-tags".to_owned(),
            remote.clone(),
            format!("+{head_ref}:{hidden_ref}"),
        ],
        cancel,
    )
    .await;
    let head_fetch_error = match &head_fetch {
        Ok(output) if !output.status.success() => Some(output.stderr.trim().to_owned()),
        Err(error) => Some(error.to_string()),
        _ => None,
    };

    if !has_commit(path, sha, cancel).await? {
        let fallback = run_git(
            path,
            &[
                "fetch".to_owned(),
                "--no-tags".to_owned(),
                remote,
                sha.to_owned(),
            ],
            cancel,
        )
        .await?;
        if !fallback.status.success() {
            let mut message = format!("Could not fetch {sha}: {}", fallback.stderr.trim());
            if let Some(previous) = &head_fetch_error {
                message.push_str(&format!(" (fetching {head_ref} also failed: {previous})"));
            }
            return Err(BackendError::Upstream(message));
        }
    }

    if !has_commit(path, sha, cancel).await? {
        return Err(BackendError::Upstream(format!(
            "Fetched request ref but {sha} is still missing"
        )));
    }
    Ok(true)
}

pub async fn checkout_branch(
    repo_path: impl AsRef<std::path::Path>,
    branch: &str,
    hidden_ref: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let path = repo_path.as_ref();
    let branch = branch.trim();
    if branch.is_empty() {
        return Err(BackendError::InvalidInput(
            "The request has no source branch".to_owned(),
        ));
    }
    validate_ref_name(branch)?;

    // Unlike a normal branch checkout this rewrites the branch with
    // `reset --hard`, so refuse to touch a worktree with uncommitted changes.
    crate::repo::dirty_guard(path, "checking out the review branch", cancel).await?;

    let remote = pick_remote(path, cancel).await?;
    let Some(remote) = remote else {
        return Err(BackendError::Upstream(
            "No git remote configured".to_owned(),
        ));
    };

    let hidden = hidden_ref.trim();
    let has_hidden = !hidden.is_empty() && has_commit(path, hidden, cancel).await?;
    if !has_hidden {
        run_git_checked(
            path,
            &[
                "fetch".to_owned(),
                "--no-tags".to_owned(),
                remote.clone(),
                branch.to_owned(),
            ],
            cancel,
        )
        .await?;
    }

    let target = if has_hidden {
        hidden.to_owned()
    } else {
        "FETCH_HEAD".to_owned()
    };
    let target_sha = run_git_checked(
        path,
        &["rev-parse".to_owned(), format!("{target}^{{commit}}")],
        cancel,
    )
    .await?
    .stdout
    .trim()
    .to_owned();

    if local_branch_exists(path, branch, cancel).await? {
        run_git_checked(path, &["checkout".to_owned(), branch.to_owned()], cancel).await?;
        let local_sha = run_git_checked(path, &["rev-parse".to_owned(), "HEAD".to_owned()], cancel)
            .await?
            .stdout
            .trim()
            .to_owned();
        if local_sha == target_sha {
            return Ok(String::new());
        }
        run_git_checked(
            path,
            &["reset".to_owned(), "--hard".to_owned(), target],
            cancel,
        )
        .await?;
        return Ok(format!("Reset {branch} to {}.", short_sha(&target_sha)));
    }

    if has_hidden {
        run_git_checked(
            path,
            &[
                "checkout".to_owned(),
                "-b".to_owned(),
                branch.to_owned(),
                hidden.to_owned(),
            ],
            cancel,
        )
        .await?;
    } else if remote_branch_exists(path, &remote, branch, cancel).await? {
        run_git_checked(
            path,
            &[
                "checkout".to_owned(),
                "-b".to_owned(),
                branch.to_owned(),
                "--track".to_owned(),
                format!("{remote}/{branch}"),
            ],
            cancel,
        )
        .await?;
    } else {
        return Err(BackendError::Upstream(format!(
            "Branch \"{branch}\" is not available locally; load the request first"
        )));
    }

    Ok(String::new())
}

async fn pick_remote(
    path: &std::path::Path,
    cancel: &CancellationToken,
) -> Result<Option<String>, BackendError> {
    let output = run_git(path, &["remote".to_owned()], cancel).await?;
    let remotes: Vec<String> = output
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    Ok(if remotes.iter().any(|remote| remote == "origin") {
        Some("origin".to_owned())
    } else {
        remotes.into_iter().next()
    })
}

async fn local_branch_exists(
    path: &std::path::Path,
    branch: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let output = run_git(
        path,
        &[
            "show-ref".to_owned(),
            "--verify".to_owned(),
            "--quiet".to_owned(),
            format!("refs/heads/{branch}"),
        ],
        cancel,
    )
    .await?;
    Ok(output.status.success())
}

async fn remote_branch_exists(
    path: &std::path::Path,
    remote: &str,
    branch: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let output = run_git(
        path,
        &[
            "show-ref".to_owned(),
            "--verify".to_owned(),
            "--quiet".to_owned(),
            format!("refs/remotes/{remote}/{branch}"),
        ],
        cancel,
    )
    .await?;
    Ok(output.status.success())
}

fn short_sha(sha: &str) -> &str {
    sha.get(..10).unwrap_or(sha)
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
                    let path = request
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or("/")
                        .split('?')
                        .next()
                        .unwrap_or("/")
                        .to_owned();
                    let route = routes
                        .into_iter()
                        .find(|route| route.path == path)
                        .unwrap_or(Route {
                            path: "/",
                            status: 404,
                            body: "{}",
                        });
                    let status = match route.status {
                        200 => "200 OK",
                        422 => "422 Unprocessable Entity",
                        _ => "500 Internal Server Error",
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

    fn account(kind: ForgeKind, base_url: String, project: &str) -> ForgeAccount {
        ForgeAccount {
            kind,
            base_url,
            token: "token".to_owned(),
            project: Some(project.to_owned()),
        }
    }

    #[tokio::test]
    async fn lists_gitlab_requests() {
        let base = spawn_server(vec![
            Route {
                path: "/api/v4/projects/group%2Fproject/merge_requests",
                status: 200,
                body: r#"[{"iid":3,"title":"Add feature","author":{"name":"Ada"},"source_branch":"topic","target_branch":"main","state":"opened","web_url":"https://gitlab.com/group/project/-/merge_requests/3","updated_at":"2026-01-01","draft":true}]"#,
            },
            Route {
                path: "/api/v4/projects/group%2Fproject/merge_requests/3/approvals",
                status: 200,
                body: r#"{"approved":true,"approvals_required":2,"approved_by":[{"user":{"username":"ada"}},{"user":{"username":"grace"}}]}"#,
            },
        ])
        .await;

        let requests = list_requests(
            &account(ForgeKind::GitLab, base, "group/project"),
            &CancellationToken::new(),
        )
        .await
        .expect("requests");
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].iid, 3);
        assert_eq!(requests[0].author, "Ada");
        assert!(requests[0].draft);
        assert!(requests[0].approved);
        assert_eq!(requests[0].approvals, 2);
        assert_eq!(requests[0].approvals_required, 2);
    }

    #[tokio::test]
    async fn lists_github_requests_with_approvals() {
        let base = spawn_server(vec![
            Route {
                path: "/repos/owner/repo/pulls",
                status: 200,
                body: r#"[{"number":4,"title":"Fix","user":{"login":"octocat"},"head":{"ref":"topic","sha":"head"},"base":{"ref":"main","sha":"base"},"state":"open","html_url":"https://github.com/owner/repo/pull/4","updated_at":"2026-01-01","draft":false}]"#,
            },
            Route {
                path: "/repos/owner/repo/pulls/4/reviews",
                status: 200,
                body: r#"[{"id":1,"state":"APPROVED","user":{"login":"ada"}},{"id":2,"state":"COMMENTED","user":{"login":"grace"}}]"#,
            },
        ])
        .await;

        let requests = list_requests(
            &account(ForgeKind::GitHub, base, "owner/repo"),
            &CancellationToken::new(),
        )
        .await
        .expect("requests");
        assert_eq!(requests.len(), 1);
        assert!(requests[0].approved);
        assert_eq!(requests[0].approvals, 1);
        assert_eq!(requests[0].approvals_required, 0);
    }

    #[tokio::test]
    async fn github_changes_requested_blocks_approval() {
        let base = spawn_server(vec![
            Route {
                path: "/repos/owner/repo/pulls",
                status: 200,
                body: r#"[{"number":4,"title":"Fix","user":{"login":"octocat"},"head":{"ref":"topic","sha":"head"},"base":{"ref":"main","sha":"base"},"state":"open","html_url":"https://github.com/owner/repo/pull/4","updated_at":"2026-01-01","draft":false}]"#,
            },
            Route {
                path: "/repos/owner/repo/pulls/4/reviews",
                status: 200,
                body: r#"[{"id":1,"state":"APPROVED","user":{"login":"ada"}},{"id":2,"state":"CHANGES_REQUESTED","user":{"login":"grace"}}]"#,
            },
        ])
        .await;

        let requests = list_requests(
            &account(ForgeKind::GitHub, base, "owner/repo"),
            &CancellationToken::new(),
        )
        .await
        .expect("requests");
        assert!(!requests[0].approved);
        assert_eq!(requests[0].approvals, 1);
    }

    #[tokio::test]
    async fn fetches_gitlab_changes() {
        let base = spawn_server(vec![Route {
            path: "/api/v4/projects/group%2Fproject/merge_requests/3/changes",
            status: 200,
            body: r#"{"iid":3,"title":"Add feature","author":{"name":"Ada"},"source_branch":"topic","target_branch":"main","state":"opened","web_url":"https://gitlab.com/group/project/-/merge_requests/3","updated_at":"2026-01-01","draft":false,"changes":[{"old_path":"a.txt","new_path":"a.txt","new_file":false,"deleted_file":false,"renamed_file":false,"diff":"@@ -1 +1 @@"}],"diff_refs":{"base_sha":"base","head_sha":"head","start_sha":"start"}}"#,
        }])
        .await;

        let changes = get_changes(
            &account(ForgeKind::GitLab, base, "group/project"),
            3,
            &CancellationToken::new(),
        )
        .await
        .expect("changes");
        assert_eq!(changes.forge, ForgeKind::GitLab);
        assert_eq!(changes.mr.iid, 3);
        assert_eq!(changes.files.len(), 1);
        assert_eq!(changes.diff_refs.head_sha, "head");
    }

    #[tokio::test]
    async fn fetches_github_changes_with_files() {
        let base = spawn_server(vec![
            Route {
                path: "/repos/owner/repo/pulls/4",
                status: 200,
                body: r#"{"number":4,"title":"Fix","user":{"login":"octocat"},"head":{"ref":"topic","sha":"head"},"base":{"ref":"main","sha":"base"},"state":"open","html_url":"https://github.com/owner/repo/pull/4","updated_at":"2026-01-01","draft":false}"#,
            },
            Route {
                path: "/repos/owner/repo/pulls/4/files",
                status: 200,
                body: r#"[{"filename":"src/main.rs","status":"modified","patch":"@@ -1 +1 @@"}]"#,
            },
        ])
        .await;

        let changes = get_changes(
            &account(ForgeKind::GitHub, base, "owner/repo"),
            4,
            &CancellationToken::new(),
        )
        .await
        .expect("changes");
        assert_eq!(changes.forge, ForgeKind::GitHub);
        assert_eq!(changes.mr.state, "opened");
        assert_eq!(changes.files[0].new_path, "src/main.rs");
        assert_eq!(changes.diff_refs.base_sha, "base");
        assert_eq!(changes.diff_refs.start_sha, "base");
    }

    #[tokio::test]
    async fn tests_and_approves_github() {
        let base = spawn_server(vec![
            Route {
                path: "/user",
                status: 200,
                body: r#"{"login":"octocat"}"#,
            },
            Route {
                path: "/repos/owner/repo/pulls/4/reviews",
                status: 200,
                body: r#"{}"#,
            },
        ])
        .await;
        let account = account(ForgeKind::GitHub, base, "owner/repo");

        let username = test(&account, &CancellationToken::new())
            .await
            .expect("test");
        assert_eq!(username, "octocat");
        approve(&account, 4, &CancellationToken::new())
            .await
            .expect("approve");
    }

    #[tokio::test]
    async fn preserves_forge_error_text() {
        let base = spawn_server(vec![Route {
            path: "/repos/owner/repo/pulls/4/reviews",
            status: 422,
            body: r#"{"message":"review not allowed"}"#,
        }])
        .await;

        let error = approve(
            &account(ForgeKind::GitHub, base, "owner/repo"),
            4,
            &CancellationToken::new(),
        )
        .await
        .expect_err("must fail");
        assert!(error.to_string().contains(
            "GitHub POST /repos/owner/repo/pulls/4/reviews → 422: \"review not allowed\""
        ));
    }

    #[test]
    fn extracts_upstream_error_messages() {
        assert_eq!(upstream_message(r#"{"message":"bad"}"#), "\"bad\"");
        assert_eq!(upstream_message(r#"{"error":"nope"}"#), "nope");
        assert_eq!(upstream_message("plain text"), "plain text");
    }

    #[test]
    fn encodes_projects_and_repos() {
        assert_eq!(encode_component("group/project"), "group%2Fproject");
        assert_eq!(encode_repo("owner/repo"), "owner/repo");
        assert_eq!(encode_component("a b"), "a%20b");
    }

    #[test]
    fn maps_gitlab_and_github_requests() {
        let gitlab = serde_json::json!({
            "iid": 3,
            "title": "Title",
            "author": { "name": "Ada" },
            "source_branch": "topic",
            "target_branch": "main",
            "state": "opened",
            "web_url": "https://gitlab.com/o/r/-/merge_requests/3",
            "updated_at": "2026-01-01",
            "draft": true
        });
        let request = map_gitlab_request(gitlab.as_object().expect("object"));
        assert_eq!(request.iid, 3);
        assert_eq!(request.author, "Ada");
        assert!(request.draft);

        let github = serde_json::json!({
            "number": 4,
            "title": "Title",
            "user": { "login": "octocat" },
            "head": { "ref": "topic", "sha": "head" },
            "base": { "ref": "main", "sha": "base" },
            "state": "open",
            "html_url": "https://github.com/o/r/pull/4",
            "updated_at": "2026-01-01",
            "draft": false
        });
        let request = map_github_request(github.as_object().expect("object"));
        assert_eq!(request.iid, 4);
        assert_eq!(request.state, "opened");
        assert_eq!(request.source_branch, "topic");
    }
}

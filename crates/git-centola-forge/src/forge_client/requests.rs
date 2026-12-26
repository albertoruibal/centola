use super::*;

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
    let mut requests = Vec::new();
    for page in 1..=20 {
        let path = match account.kind {
            ForgeKind::GitLab => format!(
                "/api/v4/projects/{}/merge_requests?state=opened&order_by=updated_at&per_page=50&page={page}",
                encode_component(project)
            ),
            ForgeKind::GitHub => format!(
                "/repos/{}/pulls?state=open&sort=updated&direction=desc&per_page=50&page={page}",
                encode_repo(project)
            ),
        };
        let raw = request(account, Method::GET, &path, None, cancel).await?;
        let Some(entries) = raw.as_array() else {
            break;
        };
        let count = entries.len();
        requests.extend(entries.iter().filter_map(Value::as_object).map(
            |raw| match account.kind {
                ForgeKind::GitLab => map_gitlab_request(raw),
                ForgeKind::GitHub => map_github_request(raw),
            },
        ));
        if count < 50 {
            break;
        }
    }
    fill_approvals(account, &mut requests, cancel).await;
    Ok(requests)
}

pub(super) struct ApprovalInfo {
    approved: bool,
    approvals: u32,
    approvals_required: u32,
}

pub(super) async fn fill_approvals(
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

pub(super) async fn fetch_approval(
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

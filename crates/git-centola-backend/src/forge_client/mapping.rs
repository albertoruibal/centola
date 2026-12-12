use super::*;

pub(super) fn string_value(raw: &Value, key: &str) -> Option<String> {
    match raw.get(key) {
        Some(Value::String(value)) => Some(value.clone()),
        Some(Value::Number(value)) => Some(value.to_string()),
        _ => None,
    }
}

pub(super) async fn fetch_github_files(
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

pub(super) fn map_gitlab_request(raw: &serde_json::Map<String, Value>) -> ReviewRequest {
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

pub(super) fn map_gitlab_file(raw: &serde_json::Map<String, Value>) -> ReviewFile {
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

pub(super) fn map_github_request(raw: &serde_json::Map<String, Value>) -> ReviewRequest {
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

pub(super) fn string_field(raw: &serde_json::Map<String, Value>, key: &str) -> String {
    raw.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

pub(super) fn number_field(raw: &serde_json::Map<String, Value>, key: &str) -> u64 {
    raw.get(key).and_then(Value::as_u64).unwrap_or(0)
}

pub(super) fn bool_field(raw: &serde_json::Map<String, Value>, key: &str) -> bool {
    raw.get(key).and_then(Value::as_bool).unwrap_or(false)
}

pub(super) fn nested_string_field(
    raw: &serde_json::Map<String, Value>,
    parent: &str,
    key: &str,
) -> String {
    raw.get(parent)
        .and_then(Value::as_object)
        .map(|raw| string_field(raw, key))
        .unwrap_or_default()
}

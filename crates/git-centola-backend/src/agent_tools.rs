use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use git_centola_types::{AgentOption, AgentTodo, AgentTodoStatus};

use crate::agent_docker::DockerSandbox;
use crate::agent_workspace::AgentWorkspace;
use crate::error::BackendError;
use crate::exec::{run_git, run_git_checked};
use crate::review_tools::{
    ToolCall, ToolDefinition, glob_matches, missing_path_result, safe_repo_path, truncate_head_tail,
};

/// Everything a tool call needs from the running job.
pub struct AgentToolContext<'a> {
    pub workspace: &'a AgentWorkspace,
    pub sandbox: Option<&'a DockerSandbox>,
    pub exec_timeout_ms: u64,
    pub tool_result_chars: usize,
}

/// A request to ask the human a question; the job loop fills in the persisted
/// ids when it parks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskUserRequest {
    pub prompt: String,
    pub options: Vec<AgentOption>,
    pub allow_free_text: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentToolOutcome {
    Result(String),
    Finish { summary: String },
    AskUser(AskUserRequest),
    UpdateTodos(Vec<AgentTodo>),
}

pub fn tool_definitions() -> Vec<ToolDefinition> {
    let tool = |name: &str, description: &str, parameters: Value| ToolDefinition {
        name: name.to_owned(),
        description: description.to_owned(),
        parameters,
    };
    vec![
        tool(
            "list_files",
            "List files in the scratch worktree (tracked and untracked, respecting .gitignore).",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "Optional glob like \"src/**/*.rs\"." }
                },
                "required": []
            }),
        ),
        tool(
            "read_file",
            "Read a text file from the worktree, including uncommitted edits. Optionally return a 1-based line range.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Worktree-relative path." },
                    "startLine": { "type": "integer", "description": "First line to return (1-based)." },
                    "endLine": { "type": "integer", "description": "Last line to return (inclusive)." }
                },
                "required": ["path"]
            }),
        ),
        tool(
            "search_code",
            "Search the worktree contents (including untracked files) with git grep.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "Regular expression (or literal with fixedStrings)." },
                    "glob": { "type": "string", "description": "Optional pathspec to limit the search." },
                    "ignoreCase": { "type": "boolean" },
                    "fixedStrings": { "type": "boolean" },
                    "word": { "type": "boolean" },
                    "context": { "type": "integer", "description": "Lines of context (0-10)." },
                    "filesOnly": { "type": "boolean", "description": "Return only matching file names." },
                    "maxResults": { "type": "integer", "description": "Maximum lines to return (default 200)." }
                },
                "required": ["pattern"]
            }),
        ),
        tool(
            "git_log",
            "Recent commit history of the worktree, optionally limited to a path.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "max": { "type": "integer", "description": "Maximum commits (default 20)." }
                },
                "required": []
            }),
        ),
        tool(
            "show_commit",
            "Show a commit message, metadata, and changed files.",
            json!({
                "type": "object",
                "properties": { "sha": { "type": "string" } },
                "required": ["sha"]
            }),
        ),
        tool(
            "write_file",
            "Create or overwrite a worktree file.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["path", "content"]
            }),
        ),
        tool(
            "edit_file",
            "Replace one exact occurrence of old_string with new_string in a worktree file.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "old_string": { "type": "string" },
                    "new_string": { "type": "string" }
                },
                "required": ["path", "old_string", "new_string"]
            }),
        ),
        tool(
            "bash",
            "Run a command inside the per-run docker container. Only /workspace (the repo) and /tmp exist. \
             git is unavailable by default (if this run enabled it, git is read-only — use scratch_commit, \
             not git commit). Network is disabled unless the session granted it. Do not install anything unless asked.",
            json!({
                "type": "object",
                "properties": { "command": { "type": "string" } },
                "required": ["command"]
            }),
        ),
        tool(
            "scratch_commit",
            "Commit all worktree changes on the scratch branch. The artifact is only visible to the human after a commit.",
            json!({
                "type": "object",
                "properties": { "message": { "type": "string" } },
                "required": ["message"]
            }),
        ),
        tool(
            "todo_write",
            "Replace the visible todo list (1-20 items). Use it to plan and track multi-step work.",
            json!({
                "type": "object",
                "properties": {
                    "items": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 20,
                        "items": {
                            "type": "object",
                            "properties": {
                                "text": { "type": "string" },
                                "status": { "type": "string", "enum": ["pending", "in_progress", "done"] }
                            },
                            "required": ["text", "status"]
                        }
                    }
                },
                "required": ["items"]
            }),
        ),
        tool(
            "ask_user",
            "Ask the human a single-choice question with options. Ask only when genuinely blocked \
             (ambiguous requirement, a destructive/irreversible choice, missing credential); never ask for \
             permission when the task is already clear. Put the safest/recommended option first.",
            json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string" },
                    "options": {
                        "type": "array",
                        "minItems": 2,
                        "maxItems": 5,
                        "items": {
                            "type": "object",
                            "properties": {
                                "label": { "type": "string" },
                                "description": { "type": "string" }
                            },
                            "required": ["label"]
                        }
                    },
                    "allow_free_text": { "type": "boolean", "description": "Allow a typed answer (default true)." }
                },
                "required": ["question", "options"]
            }),
        ),
        tool(
            "finish",
            "Finish the run. State what was implemented, which tests/checks were run and their result, and any remaining risk.",
            json!({
                "type": "object",
                "properties": { "summary": { "type": "string" } },
                "required": ["summary"]
            }),
        ),
    ]
}

pub async fn execute(
    context: &AgentToolContext<'_>,
    call: &ToolCall,
    cancel: &CancellationToken,
) -> Result<AgentToolOutcome, BackendError> {
    match call.name.as_str() {
        "finish" => {
            let summary = non_empty_string(&call.args, "summary")?;
            return Ok(AgentToolOutcome::Finish {
                summary: summary.to_owned(),
            });
        }
        "ask_user" => return ask_user(&call.args),
        "todo_write" => return todo_write(&call.args),
        _ => {}
    }

    let text = match call.name.as_str() {
        "list_files" => list_files(context, &call.args, cancel).await?,
        "read_file" => read_file(context, &call.args, cancel).await?,
        "search_code" => search_code(context, &call.args, cancel).await?,
        "git_log" => git_log(context, &call.args, cancel).await?,
        "show_commit" => show_commit(context, &call.args, cancel).await?,
        "write_file" => write_file(context, &call.args)?,
        "edit_file" => edit_file(context, &call.args)?,
        "bash" => bash(context, &call.args).await?,
        "scratch_commit" => {
            let message = non_empty_string(&call.args, "message")?;
            match context.workspace.commit_all(message).await? {
                Some(sha) => format!("committed {sha}"),
                None => "nothing to commit".to_owned(),
            }
        }
        other => format!("(unknown tool: {other})"),
    };
    Ok(AgentToolOutcome::Result(truncate_head_tail(
        &text,
        context.tool_result_chars,
    )))
}

async fn list_files(
    context: &AgentToolContext<'_>,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let files = list_worktree_files(&context.workspace.root, cancel).await?;
    let Some(pattern) = args
        .get("pattern")
        .and_then(Value::as_str)
        .filter(|pattern| !pattern.is_empty())
    else {
        return Ok(if files.is_empty() {
            "(no files)".to_owned()
        } else {
            files.join("\n")
        });
    };
    let matched: Vec<&str> = files
        .iter()
        .map(String::as_str)
        .filter(|file| glob_matches(pattern, file))
        .collect();
    Ok(if matched.is_empty() {
        format!("(no files match {pattern})")
    } else {
        matched.join("\n")
    })
}

async fn read_file(
    context: &AgentToolContext<'_>,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let root = &context.workspace.root;
    let rel = safe_repo_path(non_empty_string(args, "path")?)?;
    let root_canon = root.canonicalize()?;
    let candidate = root_canon.join(&rel);
    ensure_existing_ancestor_under(&root_canon, &candidate)?;

    let resolved = match candidate.canonicalize() {
        Ok(resolved) => resolved,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let files = list_worktree_files(root, cancel).await.unwrap_or_default();
            return Ok(missing_path_result(&files, "the worktree", &rel, ""));
        }
        Err(error) => return Err(error.into()),
    };
    if !resolved.starts_with(&root_canon) {
        return Err(BackendError::InvalidInput(format!(
            "path outside repository: {rel}"
        )));
    }

    let text = read_no_follow(&resolved)?;
    let start = usize_field(args, "startLine");
    let end = usize_field(args, "endLine");
    if start.is_none() && end.is_none() {
        return Ok(text);
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let from = start.unwrap_or(1).max(1);
    let to = end.unwrap_or(lines.len()).min(lines.len());
    if from > to {
        return Ok(String::new());
    }
    Ok(lines[from - 1..to]
        .iter()
        .enumerate()
        .map(|(offset, line)| format!("{}: {line}", from + offset))
        .collect::<Vec<_>>()
        .join("\n"))
}

async fn search_code(
    context: &AgentToolContext<'_>,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let pattern = non_empty_string(args, "pattern")?;
    let mut git_args = vec![
        "grep".to_owned(),
        "--untracked".to_owned(),
        "-I".to_owned(),
        "-n".to_owned(),
    ];
    if bool_field(args, "ignoreCase") {
        git_args.push("-i".to_owned());
    }
    if bool_field(args, "word") {
        git_args.push("-w".to_owned());
    }
    if bool_field(args, "fixedStrings") {
        git_args.push("-F".to_owned());
    }
    if bool_field(args, "filesOnly") {
        git_args.push("-l".to_owned());
    }
    let context_lines = usize_field(args, "context").unwrap_or(0).min(10);
    if context_lines > 0 {
        git_args.push("-C".to_owned());
        git_args.push(context_lines.to_string());
    }
    git_args.push("-e".to_owned());
    git_args.push(pattern.to_owned());
    if let Some(glob) = args
        .get("glob")
        .and_then(Value::as_str)
        .filter(|glob| !glob.is_empty())
    {
        git_args.push("--".to_owned());
        git_args.push(glob.to_owned());
    }

    let output = run_git(&context.workspace.root, &git_args, cancel).await?;
    if output.status.code() == Some(1) {
        return Ok(format!("(no matches for {pattern})"));
    }
    if !output.status.success() {
        let message = output
            .stderr
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("git grep failed")
            .trim();
        return Err(BackendError::InvalidInput(message.to_owned()));
    }
    let max = usize_field(args, "maxResults").unwrap_or(200);
    let text = output
        .stdout
        .lines()
        .take(max)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(if text.is_empty() {
        format!("(no matches for {pattern})")
    } else {
        text
    })
}

async fn git_log(
    context: &AgentToolContext<'_>,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let max = usize_field(args, "max").unwrap_or(20);
    let mut git_args = vec![
        "log".to_owned(),
        "--oneline".to_owned(),
        "-n".to_owned(),
        max.to_string(),
    ];
    if let Some(path) = args
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
    {
        git_args.push("--".to_owned());
        git_args.push(safe_repo_path(path)?);
    }
    let output = run_git_checked(&context.workspace.root, &git_args, cancel).await?;
    Ok(output.stdout)
}

async fn show_commit(
    context: &AgentToolContext<'_>,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let sha = non_empty_string(args, "sha")?;
    if sha.starts_with('-') {
        return Err(BackendError::InvalidInput(format!(
            "invalid commit: {sha:?}"
        )));
    }
    let output = run_git_checked(
        &context.workspace.root,
        &["show".to_owned(), "--stat".to_owned(), sha.to_owned()],
        cancel,
    )
    .await?;
    Ok(output.stdout)
}

fn write_file(context: &AgentToolContext<'_>, args: &Value) -> Result<String, BackendError> {
    let rel = non_empty_string(args, "path")?;
    let content = string_field(args, "content")?;
    let (rel, candidate) = prepare_write_path(&context.workspace.root, rel)?;
    write_no_follow(&candidate, content)?;
    let resolved = candidate.canonicalize()?;
    let root_canon = context.workspace.root.canonicalize()?;
    if !resolved.starts_with(&root_canon) {
        return Err(BackendError::InvalidInput(format!(
            "path outside repository: {rel}"
        )));
    }
    Ok(format!("wrote {rel} ({} bytes)", content.len()))
}

fn edit_file(context: &AgentToolContext<'_>, args: &Value) -> Result<String, BackendError> {
    let rel = non_empty_string(args, "path")?;
    let old_string = non_empty_string(args, "old_string")?;
    let new_string = string_field(args, "new_string")?;
    let (rel, resolved) = resolve_existing(&context.workspace.root, rel)?;

    let text = read_no_follow(&resolved)?;
    let count = text.matches(old_string).count();
    if count == 0 {
        return Ok(format!(
            "old_string not found in {rel}. Read the file again (exact bytes)."
        ));
    }
    if count > 1 {
        return Ok(format!(
            "old_string matches {count} times; include more surrounding context to make it unique."
        ));
    }
    write_no_follow(&resolved, &text.replacen(old_string, new_string, 1))?;
    Ok(format!(
        "{rel}: applied edit ({} -> {} bytes)",
        old_string.len(),
        new_string.len()
    ))
}

async fn bash(context: &AgentToolContext<'_>, args: &Value) -> Result<String, BackendError> {
    let command = non_empty_string(args, "command")?;
    match context.sandbox {
        Some(sandbox) => Ok(sandbox
            .exec(command, context.exec_timeout_ms, context.tool_result_chars)
            .await?
            .render()),
        None => Ok(
            "bash is unavailable in this run (the docker sandbox is not enabled); use the structured file tools."
                .to_owned(),
        ),
    }
}

fn todo_write(args: &Value) -> Result<AgentToolOutcome, BackendError> {
    let items = args
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| BackendError::InvalidInput("missing items".to_owned()))?;
    if items.is_empty() || items.len() > 20 {
        return Err(BackendError::InvalidInput(
            "todo_write needs 1..=20 items".to_owned(),
        ));
    }
    let mut todos = Vec::with_capacity(items.len());
    for item in items {
        let text = non_empty_string(item, "text")?;
        let status = match item.get("status").and_then(Value::as_str) {
            Some("pending") => AgentTodoStatus::Pending,
            Some("in_progress") => AgentTodoStatus::InProgress,
            Some("done") => AgentTodoStatus::Done,
            Some(other) => {
                return Err(BackendError::InvalidInput(format!(
                    "unknown todo status {other:?}"
                )));
            }
            None => {
                return Err(BackendError::InvalidInput(
                    "todo item is missing status".to_owned(),
                ));
            }
        };
        todos.push(AgentTodo {
            text: text.to_owned(),
            status,
        });
    }
    Ok(AgentToolOutcome::UpdateTodos(todos))
}

fn ask_user(args: &Value) -> Result<AgentToolOutcome, BackendError> {
    let prompt = non_empty_string(args, "question")?;
    let options = args
        .get("options")
        .and_then(Value::as_array)
        .ok_or_else(|| BackendError::InvalidInput("missing options".to_owned()))?;
    if !(2..=5).contains(&options.len()) {
        return Err(BackendError::InvalidInput(
            "ask_user needs 2..=5 options".to_owned(),
        ));
    }
    let mut labels = HashSet::new();
    let mut parsed = Vec::with_capacity(options.len());
    for option in options {
        let label = non_empty_string(option, "label")?;
        if !labels.insert(label.to_owned()) {
            return Err(BackendError::InvalidInput(format!(
                "duplicate option label {label:?}"
            )));
        }
        let description = option
            .get("description")
            .and_then(Value::as_str)
            .filter(|description| !description.trim().is_empty())
            .map(ToOwned::to_owned);
        parsed.push(AgentOption {
            label: label.to_owned(),
            description,
        });
    }
    let allow_free_text = args
        .get("allow_free_text")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    Ok(AgentToolOutcome::AskUser(AskUserRequest {
        prompt: prompt.to_owned(),
        options: parsed,
        allow_free_text,
    }))
}

async fn list_worktree_files(
    root: &Path,
    cancel: &CancellationToken,
) -> Result<Vec<String>, BackendError> {
    let output = run_git_checked(
        root,
        &[
            "ls-files".to_owned(),
            "-z".to_owned(),
            "--cached".to_owned(),
            "--others".to_owned(),
            "--exclude-standard".to_owned(),
        ],
        cancel,
    )
    .await?;
    let mut files: Vec<String> = output
        .stdout
        .split('\0')
        .filter(|path| !path.is_empty())
        .filter(|path| root.join(path).symlink_metadata().is_ok())
        .map(ToOwned::to_owned)
        .collect();
    files.sort();
    Ok(files)
}

fn resolve_existing(root: &Path, rel: &str) -> Result<(String, PathBuf), BackendError> {
    let rel = safe_repo_path(rel)?;
    let root_canon = root.canonicalize()?;
    let candidate = root_canon.join(&rel);
    ensure_existing_ancestor_under(&root_canon, &candidate)?;
    let resolved = candidate.canonicalize().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            BackendError::InvalidInput(format!("{rel} does not exist in the worktree"))
        } else {
            BackendError::Io(error)
        }
    })?;
    if !resolved.starts_with(&root_canon) {
        return Err(BackendError::InvalidInput(format!(
            "path outside repository: {rel}"
        )));
    }
    Ok((rel, resolved))
}

fn prepare_write_path(root: &Path, rel: &str) -> Result<(String, PathBuf), BackendError> {
    let rel = safe_repo_path(rel)?;
    let root_canon = root.canonicalize()?;
    let candidate = root_canon.join(&rel);
    if let Ok(metadata) = candidate.symlink_metadata()
        && metadata.file_type().is_symlink()
    {
        return Err(BackendError::InvalidInput(format!(
            "refusing to write through symlink: {rel}"
        )));
    }
    ensure_existing_ancestor_under(&root_canon, &candidate)?;

    let parent = candidate
        .parent()
        .ok_or_else(|| BackendError::InvalidInput(format!("path has no parent: {rel}")))?;
    std::fs::create_dir_all(parent)?;
    let parent_canon = parent.canonicalize()?;
    if !parent_canon.starts_with(&root_canon) {
        return Err(BackendError::InvalidInput(format!(
            "path outside repository: {rel}"
        )));
    }
    Ok((rel, candidate))
}

/// Ensure the nearest existing ancestor of `candidate` resolves under `root`,
/// so a symlinked directory cannot redirect host-side file tools outside the
/// worktree.
fn ensure_existing_ancestor_under(root: &Path, candidate: &Path) -> Result<(), BackendError> {
    let mut ancestor = candidate;
    loop {
        if ancestor.exists() {
            let resolved = ancestor.canonicalize()?;
            if !resolved.starts_with(root) {
                return Err(BackendError::InvalidInput(format!(
                    "path outside repository: {}",
                    candidate.display()
                )));
            }
            return Ok(());
        }
        ancestor = ancestor.parent().ok_or_else(|| {
            BackendError::InvalidInput(format!("path outside repository: {}", candidate.display()))
        })?;
    }
}

#[cfg(unix)]
fn read_no_follow(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(text)
}

#[cfg(not(unix))]
fn read_no_follow(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

#[cfg(unix)]
fn write_no_follow(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    file.write_all(content.as_bytes())
}

#[cfg(not(unix))]
fn write_no_follow(path: &Path, content: &str) -> std::io::Result<()> {
    std::fs::write(path, content)
}

fn string_field<'a>(args: &'a Value, key: &str) -> Result<&'a str, BackendError> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| BackendError::InvalidInput(format!("missing string field {key:?}")))
}

fn non_empty_string<'a>(args: &'a Value, key: &str) -> Result<&'a str, BackendError> {
    string_field(args, key).and_then(|value| {
        if value.trim().is_empty() {
            Err(BackendError::InvalidInput(format!(
                "{key:?} must not be empty"
            )))
        } else {
            Ok(value)
        }
    })
}

fn usize_field(args: &Value, key: &str) -> Option<usize> {
    args.get(key)
        .and_then(Value::as_u64)
        .map(|value| value as usize)
}

fn bool_field(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;

    async fn fixture() -> (tempfile::TempDir, tempfile::TempDir, AgentWorkspace) {
        let repo = tempfile::tempdir().expect("repo");
        git(repo.path(), &["init", "-q"]).await;
        git(repo.path(), &["config", "user.email", "test@example.com"]).await;
        git(repo.path(), &["config", "user.name", "Test"]).await;
        fs::write(repo.path().join("tracked.txt"), "tracked\n").expect("file");
        git(repo.path(), &["add", "-A"]).await;
        git(repo.path(), &["commit", "-qm", "init"]).await;

        let parent = tempfile::tempdir().expect("worktree parent");
        let workspace =
            AgentWorkspace::provision(repo.path(), "HEAD", "tools", Some(parent.path()))
                .await
                .expect("workspace");
        (repo, parent, workspace)
    }

    async fn git(repo: &Path, args: &[&str]) {
        let cancel = CancellationToken::new();
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        run_git_checked(repo, &args, &cancel)
            .await
            .expect("git command");
    }

    fn call(name: &str, args: Value) -> ToolCall {
        ToolCall {
            id: "call-1".to_owned(),
            name: name.to_owned(),
            args,
        }
    }

    async fn run(
        context: &AgentToolContext<'_>,
        name: &str,
        args: Value,
    ) -> Result<AgentToolOutcome, BackendError> {
        execute(context, &call(name, args), &CancellationToken::new()).await
    }

    #[tokio::test]
    async fn writes_reads_and_edits_inside_the_worktree() {
        let (_repo, _parent, workspace) = fixture().await;
        let context = AgentToolContext {
            workspace: &workspace,
            sandbox: None,
            exec_timeout_ms: 120_000,
            tool_result_chars: 10_000,
        };

        let outcome = run(
            &context,
            "write_file",
            json!({ "path": "src/new.rs", "content": "fn a() {}\n" }),
        )
        .await
        .expect("write");
        assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("src/new.rs")));
        assert_eq!(
            fs::read_to_string(workspace.root.join("src/new.rs")).expect("file"),
            "fn a() {}\n"
        );

        let outcome = run(&context, "read_file", json!({ "path": "src/new.rs" }))
            .await
            .expect("read");
        assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("fn a()")));

        let outcome = run(
            &context,
            "edit_file",
            json!({
                "path": "src/new.rs",
                "old_string": "fn a()",
                "new_string": "fn b()"
            }),
        )
        .await
        .expect("edit");
        assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("applied edit")));
        assert_eq!(
            fs::read_to_string(workspace.root.join("src/new.rs")).expect("file"),
            "fn b() {}\n"
        );

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn reads_see_uncommitted_edits_and_list_includes_untracked() {
        let (_repo, _parent, workspace) = fixture().await;
        let context = AgentToolContext {
            workspace: &workspace,
            sandbox: None,
            exec_timeout_ms: 120_000,
            tool_result_chars: 10_000,
        };

        run(
            &context,
            "write_file",
            json!({ "path": "fresh.txt", "content": "needle\n" }),
        )
        .await
        .expect("write");

        let outcome = run(&context, "read_file", json!({ "path": "fresh.txt" }))
            .await
            .expect("read");
        assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("needle")));

        let outcome = run(&context, "list_files", json!({})).await.expect("list");
        assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("fresh.txt")));

        let outcome = run(&context, "search_code", json!({ "pattern": "needle" }))
            .await
            .expect("search");
        assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("fresh.txt")));

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn rejects_paths_outside_the_worktree() {
        let (_repo, _parent, workspace) = fixture().await;
        let context = AgentToolContext {
            workspace: &workspace,
            sandbox: None,
            exec_timeout_ms: 120_000,
            tool_result_chars: 10_000,
        };

        let error = run(
            &context,
            "write_file",
            json!({ "path": "../evil.txt", "content": "x" }),
        )
        .await
        .expect_err("outside path");
        assert!(error.to_string().contains("outside"));

        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().expect("outside");
            std::os::unix::fs::symlink(outside.path(), workspace.root.join("escape"))
                .expect("symlink");
            let error = run(
                &context,
                "write_file",
                json!({ "path": "escape/evil.txt", "content": "x" }),
            )
            .await
            .expect_err("symlink escape");
            assert!(error.to_string().contains("outside"));
            assert!(!outside.path().join("evil.txt").exists());
        }

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn edit_requires_a_unique_match() {
        let (_repo, _parent, workspace) = fixture().await;
        let context = AgentToolContext {
            workspace: &workspace,
            sandbox: None,
            exec_timeout_ms: 120_000,
            tool_result_chars: 10_000,
        };

        run(
            &context,
            "write_file",
            json!({ "path": "dup.txt", "content": "aa\naa\n" }),
        )
        .await
        .expect("write");

        let outcome = run(
            &context,
            "edit_file",
            json!({ "path": "dup.txt", "old_string": "aa", "new_string": "bb" }),
        )
        .await
        .expect("edit");
        assert!(
            matches!(outcome, AgentToolOutcome::Result(text) if text.contains("matches 2 times"))
        );

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn todo_ask_and_finish_are_control_outcomes() {
        let (_repo, _parent, workspace) = fixture().await;
        let context = AgentToolContext {
            workspace: &workspace,
            sandbox: None,
            exec_timeout_ms: 120_000,
            tool_result_chars: 10_000,
        };

        let outcome = run(
            &context,
            "todo_write",
            json!({ "items": [
                { "text": "a", "status": "pending" },
                { "text": "b", "status": "in_progress" },
                { "text": "c", "status": "done" }
            ] }),
        )
        .await
        .expect("todo");
        assert!(matches!(outcome, AgentToolOutcome::UpdateTodos(items) if items.len() == 3));

        let outcome = run(
            &context,
            "ask_user",
            json!({ "question": "pick", "options": [{ "label": "a" }, { "label": "b" }] }),
        )
        .await
        .expect("ask");
        assert!(
            matches!(outcome, AgentToolOutcome::AskUser(request) if request.options.len() == 2)
        );

        let error = run(
            &context,
            "ask_user",
            json!({ "question": "pick", "options": [{ "label": "a" }] }),
        )
        .await
        .expect_err("one option");
        assert!(error.to_string().contains("2..=5"));

        let outcome = run(&context, "finish", json!({ "summary": "done" }))
            .await
            .expect("finish");
        assert!(matches!(outcome, AgentToolOutcome::Finish { summary } if summary == "done"));

        workspace.discard().await.expect("discard");
    }

    #[tokio::test]
    async fn scratch_commit_commits_and_bash_degrades_without_sandbox() {
        let (_repo, _parent, workspace) = fixture().await;
        let context = AgentToolContext {
            workspace: &workspace,
            sandbox: None,
            exec_timeout_ms: 120_000,
            tool_result_chars: 10_000,
        };

        run(
            &context,
            "write_file",
            json!({ "path": "file.txt", "content": "changed\n" }),
        )
        .await
        .expect("write");
        let outcome = run(&context, "scratch_commit", json!({ "message": "change" }))
            .await
            .expect("commit");
        assert!(
            matches!(outcome, AgentToolOutcome::Result(text) if text.starts_with("committed "))
        );
        assert_eq!(workspace.commits().await.expect("commits").len(), 1);

        let outcome = run(&context, "bash", json!({ "command": "echo hi" }))
            .await
            .expect("bash");
        assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("unavailable")));

        workspace.discard().await.expect("discard");
    }
}

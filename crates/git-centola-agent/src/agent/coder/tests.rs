use std::fs;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::timeout;

use super::*;

use crate::agent::plugins::FunctionPlugins;
use crate::agent::sandbox::SandboxRuntime;

struct Fixture {
    _repo: tempfile::TempDir,
    _parent: tempfile::TempDir,
    _sessions: tempfile::TempDir,
    workspace: AgentWorkspace,
    handle: Arc<AgentHandle>,
}

/// The plugin set a default install resolves: `ask_user` is enabled unless the
/// user turns it off in Settings.
fn ask_user_plugins() -> FunctionPlugins {
    let settings = crate::config::Settings::default();
    let dir = std::env::temp_dir().join("centola-coder-ask-user-plugin-tests");
    FunctionPlugins::resolve_lenient(&settings, false, &dir)
}

fn tool_response(calls: Vec<(&str, Value)>) -> Value {
    let calls: Vec<Value> = calls
        .into_iter()
        .enumerate()
        .map(|(index, (name, args))| {
            json!({
                "id": format!("call_{index}"),
                "type": "function",
                "function": { "name": name, "arguments": args.to_string() }
            })
        })
        .collect();
    json!({
        "choices": [{
            "message": { "content": "", "tool_calls": calls },
            "finish_reason": "tool_calls"
        }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
    })
}

fn finish_response(summary: &str) -> Value {
    tool_response(vec![("finish", json!({ "summary": summary }))])
}

fn finish_response_with_content(summary: &str, content: &str) -> Value {
    let mut response = finish_response(summary);
    response["choices"][0]["message"]["content"] = json!(content);
    response
}

async fn scripted_server(responses: Vec<Value>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let mut index = 0usize;
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = vec![0u8; 65536];
            let _ = socket.read(&mut buffer).await;
            let body = responses
                .get(index)
                .or_else(|| responses.last())
                .cloned()
                .unwrap_or_else(|| finish_response("done"))
                .to_string();
            index += 1;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    format!("http://{address}")
}

/// Like `scripted_server`, but also records every request body so a test can
/// assert what the model actually saw on each call.
async fn recording_server(responses: Vec<Value>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    let requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = requests.clone();
    tokio::spawn(async move {
        let mut index = 0usize;
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let request = read_request(&mut socket).await;
            recorded.lock().unwrap().push(request);
            let body = responses
                .get(index)
                .or_else(|| responses.last())
                .cloned()
                .unwrap_or_else(|| finish_response("done"))
                .to_string();
            index += 1;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    (format!("http://{address}"), requests)
}

/// Like `recording_server`, but holds the first response until the gate is
/// signalled, so a test can switch the mode while the loop is mid-run.
async fn gated_server(
    responses: Vec<Value>,
    gate: tokio::sync::oneshot::Receiver<()>,
) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    let requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = requests.clone();
    tokio::spawn(async move {
        let mut gate = Some(gate);
        let mut index = 0usize;
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let request = read_request(&mut socket).await;
            recorded.lock().unwrap().push(request);
            if let Some(receiver) = gate.take() {
                let _ = receiver.await;
            }
            let body = responses
                .get(index)
                .or_else(|| responses.last())
                .cloned()
                .unwrap_or_else(|| finish_response("done"))
                .to_string();
            index += 1;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    (format!("http://{address}"), requests)
}

/// Read one whole HTTP request: headers plus the body announced by
/// `Content-Length`. A single `read` is not enough because a long agent history
/// exceeds one socket buffer.
async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut data: Vec<u8> = Vec::new();
    let mut expected: Option<usize> = None;
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let read = socket.read(&mut chunk).await.unwrap_or(0);
        if read == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..read]);
        if expected.is_none()
            && let Some(position) = data.windows(4).position(|window| window == b"\r\n\r\n")
        {
            let head = String::from_utf8_lossy(&data[..position]).to_lowercase();
            let length = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            expected = Some(position + 4 + length);
        }
        if let Some(total) = expected
            && data.len() >= total
        {
            break;
        }
    }
    String::from_utf8_lossy(&data).to_string()
}

/// Serve every connection concurrently, delaying the first response so a
/// prompt queued mid-request can interrupt it.
async fn delayed_first_server(
    responses: Vec<Value>,
    delay: Duration,
) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    let requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = requests.clone();
    tokio::spawn(async move {
        let mut index = 0usize;
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let request = read_request(&mut socket).await;
            recorded.lock().unwrap().push(request);
            let position = index;
            index += 1;
            let body = responses
                .get(position)
                .or_else(|| responses.last())
                .cloned()
                .unwrap_or_else(|| finish_response("done"))
                .to_string();
            tokio::spawn(async move {
                if position == 0 {
                    tokio::time::sleep(delay).await;
                }
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });
    (format!("http://{address}"), requests)
}

async fn status_server(responses: Vec<(u16, Value)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let mut index = 0usize;
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = vec![0u8; 2 * 1024 * 1024];
            let _ = socket.read(&mut buffer).await;
            let (status, body) = responses
                .get(index)
                .cloned()
                .unwrap_or_else(|| (200, finish_response("done")));
            index += 1;
            let reason = if status == 200 { "OK" } else { "Bad Request" };
            let body = body.to_string();
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    format!("http://{address}")
}

async fn git(repo: &std::path::Path, args: &[&str]) {
    let cancel = CancellationToken::new();
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    crate::exec::run_git_checked(repo, &args, &cancel)
        .await
        .expect("git command");
}

async fn git_out(repo: &std::path::Path, args: &[&str]) -> String {
    let cancel = CancellationToken::new();
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    crate::exec::run_git_checked(repo, &args, &cancel)
        .await
        .expect("git command")
        .stdout
        .trim()
        .to_owned()
}

async fn setup(
    responses: Vec<Value>,
    task: &str,
    mode: AgentTaskMode,
    limits: AgentLimits,
) -> (Fixture, tokio::task::JoinHandle<AgentJobState>) {
    setup_seeded(responses, task, mode, limits, |_| {}).await
}

/// Setup with the `ask_user` plugin enabled.
async fn setup_ask_user(
    responses: Vec<Value>,
    task: &str,
    mode: AgentTaskMode,
) -> (Fixture, tokio::task::JoinHandle<AgentJobState>) {
    setup_with_plugins(
        responses,
        task,
        mode,
        AgentLimits::default(),
        65_536,
        None,
        ask_user_plugins(),
        |_| {},
    )
    .await
}

async fn setup_seeded(
    responses: Vec<Value>,
    task: &str,
    mode: AgentTaskMode,
    limits: AgentLimits,
    seed: impl FnOnce(&AgentWorkspace),
) -> (Fixture, tokio::task::JoinHandle<AgentJobState>) {
    setup_seeded_with_context(responses, task, mode, limits, 65_536, None, seed).await
}

async fn setup_seeded_with_context(
    responses: Vec<Value>,
    task: &str,
    mode: AgentTaskMode,
    limits: AgentLimits,
    context_window: u32,
    test_command: Option<&str>,
    seed: impl FnOnce(&AgentWorkspace),
) -> (Fixture, tokio::task::JoinHandle<AgentJobState>) {
    setup_with_plugins(
        responses,
        task,
        mode,
        limits,
        context_window,
        test_command,
        ask_user_plugins(),
        seed,
    )
    .await
}

/// Like `setup_seeded_with_context`, with an explicit plugin set so the
/// `ask_user` plugin can be switched on for question tests.
#[allow(clippy::too_many_arguments)]
async fn setup_with_plugins(
    responses: Vec<Value>,
    task: &str,
    mode: AgentTaskMode,
    limits: AgentLimits,
    context_window: u32,
    test_command: Option<&str>,
    plugins: FunctionPlugins,
    seed: impl FnOnce(&AgentWorkspace),
) -> (Fixture, tokio::task::JoinHandle<AgentJobState>) {
    let repo = tempfile::tempdir().expect("repo");
    git(repo.path(), &["init", "-q"]).await;
    git(repo.path(), &["config", "user.email", "test@example.com"]).await;
    git(repo.path(), &["config", "user.name", "Test"]).await;
    fs::write(repo.path().join("tracked.txt"), "tracked\n").expect("fixture");
    git(repo.path(), &["add", "-A"]).await;
    git(repo.path(), &["commit", "-qm", "init"]).await;

    let parent = tempfile::tempdir().expect("parent");
    let workspace = AgentWorkspace::provision(repo.path(), "HEAD", "job", Some(parent.path()))
        .await
        .expect("workspace");
    seed(&workspace);

    let base_url = scripted_server(responses).await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let config = AgentRunConfig {
        job_id: "job".to_owned(),
        repo: repo.path().to_path_buf(),
        base_ref: workspace.base_ref.clone(),
        base_ref_spec: Some("HEAD".to_owned()),
        mode,
        task: task.to_owned(),
        images: Vec::new(),
        worktree_root: Some(parent.path().to_path_buf()),
        dockerfile: String::new(),
        network_allowed: false,
        use_docker: false,
        live: false,
        main_worktree: false,
        conflict_fix: false,
        runtime: SandboxRuntime::Docker,
        memory_mb: 4096,
        cpus: 2,
        tmpfs_mb: 512,
        gpu: false,
        docker_in_docker: false,
        vnc_enabled: false,
        exec_timeout_ms: 5_000,
        tool_result_chars: 4096,
        test_command: test_command.map(str::to_owned),
        question_timeout_ms: 0,
        context_budget_percent: 50,
        include_instructions: true,
        provider_id: None,
        model: None,
        merge_on_finish: false,
        limits,
    };
    let sessions = tempfile::tempdir().expect("sessions");
    let job = AgentJob {
        id: config.job_id.clone(),
        title: String::new(),
        mode,
        state: AgentJobState::Running,
        todos: Vec::new(),
        commits: Vec::new(),
        resumable: false,
        prompt_count: 0,
        history_count: 0,
        llm_duration_ms: 0,
        trace: Vec::new(),
        diff_bytes: 0,
        diff_preview: String::new(),
        error: None,
        context_usage: None,
        merged: false,
        live: false,
        main_worktree: false,
        merge_on_finish: false,
        merge_in_progress: false,
        vnc_port: None,
    };
    let handle = Arc::new(AgentHandle::new(
        job,
        config.clone(),
        workspace.clone(),
        sessions.path().to_path_buf(),
    ));
    let deps = AgentDeps {
        config: config.clone(),
        provider: provider.clone(),
        api_key: String::new(),
        workspace: workspace.clone(),
        sandbox: None,
        checkpoint: None,
        handle: handle.clone(),
        plugins,
    };
    let task = tokio::spawn(run_agent_job(deps));
    (
        Fixture {
            _repo: repo,
            _parent: parent,
            _sessions: sessions,
            workspace,
            handle,
        },
        task,
    )
}

/// Like `setup`, but takes the provider directly so the caller can also keep
/// the request recorder.
async fn fixture_with(
    provider: StoredProvider,
    task: &str,
    mode: AgentTaskMode,
    images: Vec<AgentImage>,
    seed: impl FnOnce(&AgentWorkspace),
) -> (Fixture, tokio::task::JoinHandle<AgentJobState>) {
    let repo = tempfile::tempdir().expect("repo");
    git(repo.path(), &["init", "-q"]).await;
    git(repo.path(), &["config", "user.email", "test@example.com"]).await;
    git(repo.path(), &["config", "user.name", "Test"]).await;
    fs::write(repo.path().join("tracked.txt"), "tracked\n").expect("fixture");
    git(repo.path(), &["add", "-A"]).await;
    git(repo.path(), &["commit", "-qm", "init"]).await;
    let parent = tempfile::tempdir().expect("parent");
    let workspace = AgentWorkspace::provision(repo.path(), "HEAD", "job", Some(parent.path()))
        .await
        .expect("workspace");
    seed(&workspace);
    let config = AgentRunConfig {
        job_id: "job".to_owned(),
        repo: repo.path().to_path_buf(),
        base_ref: workspace.base_ref.clone(),
        base_ref_spec: Some("HEAD".to_owned()),
        mode,
        task: task.to_owned(),
        images,
        worktree_root: Some(parent.path().to_path_buf()),
        dockerfile: String::new(),
        network_allowed: false,
        use_docker: false,
        live: false,
        main_worktree: false,
        conflict_fix: false,
        runtime: SandboxRuntime::Docker,
        memory_mb: 4096,
        cpus: 2,
        tmpfs_mb: 512,
        gpu: false,
        docker_in_docker: false,
        vnc_enabled: false,
        exec_timeout_ms: 5_000,
        tool_result_chars: 4096,
        test_command: None,
        question_timeout_ms: 0,
        context_budget_percent: 50,
        include_instructions: true,
        provider_id: None,
        model: None,
        merge_on_finish: false,
        limits: AgentLimits::default(),
    };
    let sessions = tempfile::tempdir().expect("sessions");
    let job = AgentJob {
        id: config.job_id.clone(),
        title: String::new(),
        mode,
        state: AgentJobState::Running,
        todos: Vec::new(),
        commits: Vec::new(),
        resumable: false,
        prompt_count: 0,
        history_count: 0,
        llm_duration_ms: 0,
        trace: Vec::new(),
        diff_bytes: 0,
        diff_preview: String::new(),
        error: None,
        context_usage: None,
        merged: false,
        live: false,
        main_worktree: false,
        merge_on_finish: false,
        merge_in_progress: false,
        vnc_port: None,
    };
    let handle = Arc::new(AgentHandle::new(
        job,
        config.clone(),
        workspace.clone(),
        sessions.path().to_path_buf(),
    ));
    let deps = AgentDeps {
        config,
        provider,
        api_key: String::new(),
        workspace: workspace.clone(),
        sandbox: None,
        checkpoint: None,
        handle: handle.clone(),
        plugins: ask_user_plugins(),
    };
    let task = tokio::spawn(run_agent_job(deps));
    (
        Fixture {
            _repo: repo,
            _parent: parent,
            _sessions: sessions,
            workspace,
            handle,
        },
        task,
    )
}

async fn wait_done(task: tokio::task::JoinHandle<AgentJobState>) -> AgentJobState {
    timeout(Duration::from_secs(10), task)
        .await
        .expect("agent job timed out")
        .expect("agent task panicked")
}

#[tokio::test]
async fn repository_instruction_files_are_included_in_the_system_prompt() {
    let (base_url, requests) = recording_server(vec![finish_response("done")]).await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let (_fixture, task) = fixture_with(
        provider,
        "do the task",
        AgentTaskMode::Build,
        Vec::new(),
        |workspace| {
            fs::write(
                workspace.root.join("AGENTS.md"),
                "follow the agents rules\n",
            )
            .expect("AGENTS.md");
            fs::write(
                workspace.root.join("CLAUDE.md"),
                "follow the claude rules\n",
            )
            .expect("CLAUDE.md");
        },
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    let requests = requests.lock().unwrap();
    let raw = requests.first().expect("request");
    let body = raw
        .split_once("\r\n\r\n")
        .map_or(raw.as_str(), |(_, body)| body);
    let body: Value = serde_json::from_str(body).expect("request json");
    let system = body["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|message| message["role"] == "system")
        .expect("system message");
    let content = system["content"].as_str().expect("system content");
    assert!(content.contains("--- AGENTS.md ---"), "{content}");
    assert!(content.contains("follow the agents rules"), "{content}");
    assert!(content.contains("--- CLAUDE.md ---"), "{content}");
    assert!(content.contains("follow the claude rules"), "{content}");
}

#[test]
fn repository_instructions_respect_the_setting() {
    let root = tempfile::tempdir().expect("root");
    fs::write(root.path().join("AGENTS.md"), "rules\n").expect("AGENTS.md");
    let workspace = AgentWorkspace::live(root.path(), "HEAD", "job");
    let config = AgentRunConfig {
        job_id: "job".to_owned(),
        repo: root.path().to_path_buf(),
        base_ref: "HEAD".to_owned(),
        base_ref_spec: None,
        mode: AgentTaskMode::Build,
        task: "task".to_owned(),
        images: Vec::new(),
        worktree_root: None,
        dockerfile: String::new(),
        network_allowed: false,
        use_docker: false,
        live: true,
        main_worktree: false,
        conflict_fix: false,
        runtime: SandboxRuntime::Docker,
        memory_mb: 4096,
        cpus: 2,
        tmpfs_mb: 512,
        gpu: false,
        docker_in_docker: false,
        vnc_enabled: false,
        exec_timeout_ms: 5_000,
        tool_result_chars: 4096,
        test_command: None,
        question_timeout_ms: 0,
        context_budget_percent: 50,
        include_instructions: true,
        provider_id: None,
        model: None,
        merge_on_finish: false,
        limits: AgentLimits::default(),
    };
    let enabled = repository_instructions(&config, &workspace).expect("instructions");
    assert!(enabled.contains("--- AGENTS.md ---"), "{enabled}");
    assert!(enabled.contains("rules"), "{enabled}");
    let mut disabled = config;
    disabled.include_instructions = false;
    assert!(repository_instructions(&disabled, &workspace).is_none());
}

#[tokio::test]
async fn attached_images_are_sent_with_the_prompt() {
    let (base_url, requests) = recording_server(vec![finish_response("described")]).await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let image = AgentImage {
        media_type: "image/png".to_owned(),
        data: "Zm9v".to_owned(),
    };
    let (fixture, task) = fixture_with(
        provider,
        "what is in this image?",
        AgentTaskMode::Ask,
        vec![image.clone()],
        |_| {},
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    let requests = requests.lock().unwrap();
    let raw = requests.first().expect("request");
    let body = raw
        .split_once("\r\n\r\n")
        .map_or(raw.as_str(), |(_, body)| body);
    let body: Value = serde_json::from_str(body).expect("request json");
    let message = body["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|message| message["role"] == "user")
        .expect("user message");
    let parts = message["content"].as_array().expect("content parts");
    assert_eq!(parts[0]["type"], "text");
    assert_eq!(parts[0]["text"], "what is in this image?");
    assert_eq!(parts[1]["type"], "image_url");
    assert_eq!(parts[1]["image_url"]["url"], "data:image/png;base64,Zm9v");

    // The transcript turn records the attachment for the UI preview.
    let history = fixture.handle.history();
    let user_turn = history
        .iter()
        .find(|turn| turn.role == AgentTurnRole::User)
        .expect("user turn");
    assert_eq!(user_turn.images, vec![image]);
}

#[tokio::test]
async fn writes_edit_and_finishes() {
    let responses = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "src/a.rs", "content": "fn a() {}\n" }),
        )]),
        tool_response(vec![(
            "edit_file",
            json!({ "path": "src/a.rs", "old_string": "fn a", "new_string": "fn b" }),
        )]),
        tool_response(vec![("scratch_commit", json!({ "message": "edit" }))]),
        finish_response("implemented"),
    ];
    let (fixture, task) = setup(
        responses,
        "add src/a.rs",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;

    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert_eq!(fixture.handle.status().commits.len(), 1);
    let diff = fixture.workspace.diff().await.expect("diff");
    assert!(diff.contains("src/a.rs"));
    assert!(diff.contains("fn b"));
    let status = fixture.handle.status();
    assert!(status.diff_bytes > 0);
    assert!(status.diff_preview.contains("src/a.rs"));
    assert!(status.diff_preview.chars().count() <= DIFF_PREVIEW_CHARS + 32);
    assert_eq!(fixture.handle.prompts().len(), 4);
    assert_eq!(status.trace.len(), 4);
    assert!(
        status.trace.iter().any(|trace| {
            trace.tool == "write_file" && trace.arg.as_deref() == Some("src/a.rs")
        })
    );
    assert!(status.trace.iter().any(|trace| trace.tool == "finish"));
}

#[tokio::test]
async fn journals_prompts_and_restores_them_after_restart() {
    let responses = vec![finish_response("done")];
    let (fixture, task) = setup(
        responses,
        "finish quickly",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    let sessions = fixture._sessions.path();
    fixture.handle.set_context_window(32_768);
    fixture.handle.persist();
    let raw = fs::read_to_string(sessions.join("job.json")).expect("session file");
    assert!(
        !raw.contains("\"prompts\""),
        "prompts must live in the shared journal"
    );
    assert!(sessions.join("job.prompts.jsonl").exists());

    let saved_window = fixture
        .handle
        .status()
        .context_usage
        .expect("context usage")
        .window;
    let manager = AgentManager::new(sessions.to_path_buf());
    manager.restore().expect("restore");
    let prompt = manager.log("job", 0).expect("restored prompt");
    assert!(!prompt.text.is_empty());
    assert_eq!(
        manager
            .status("job")
            .expect("restored job")
            .context_usage
            .expect("restored usage")
            .window,
        saved_window,
        "restoring must not re-apply the context budget fraction"
    );

    let summaries = manager.summaries_for_repo(fixture._repo.path());
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].kind, git_centola_types::SessionKind::Coder);
    assert_eq!(summaries[0].title, "finish quickly");
    assert!(summaries[0].updated_at > 0);
}

#[tokio::test]
async fn rebase_onto_head_updates_base_commits_and_diff() {
    let responses = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "coder.txt", "content": "coder\n" }),
        )]),
        finish_response("done"),
    ];
    let (fixture, task) = setup(
        responses,
        "add coder.txt",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    let original_commit = fixture.handle.status().commits[0].clone();

    fs::write(fixture._repo.path().join("host.txt"), "host\n").expect("host file");
    git(fixture._repo.path(), &["add", "-A"]).await;
    git(fixture._repo.path(), &["commit", "-qm", "host change"]).await;

    let manager = AgentManager::new(fixture._sessions.path().to_path_buf());
    manager.restore().expect("restore");
    let cancel = CancellationToken::new();
    let job = manager
        .rebase_onto_head("job", &cancel)
        .await
        .expect("rebase");
    assert!(matches!(job.state, AgentJobState::Done { .. }));
    assert_eq!(job.commits.len(), 1);
    assert_ne!(job.commits[0], original_commit);
    assert!(fixture.workspace.root.join("host.txt").is_file());
    let diff = manager.diff("job").await.expect("diff");
    assert!(diff.contains("coder.txt"), "{diff}");
    assert!(!diff.contains("host.txt"), "{diff}");

    manager.discard("job").await.expect("discard");
}

#[tokio::test]
async fn rebase_rejects_a_dirty_worktree_without_rewriting_history() {
    let responses = vec![finish_response("done")];
    let (fixture, task) = setup(
        responses,
        "finish quickly",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    let manager = AgentManager::new(fixture._sessions.path().to_path_buf());
    manager.restore().expect("restore");
    fs::write(fixture.workspace.root.join("dirty.txt"), "dirty\n").expect("dirty");
    let cancel = CancellationToken::new();
    let error = manager
        .rebase_onto_head("job", &cancel)
        .await
        .expect_err("dirty worktree");
    assert!(matches!(error, BackendError::Conflict(_)), "{error:?}");
    manager.discard("job").await.expect("discard");
}

#[tokio::test]
async fn rebase_conflict_fix_resumes_the_same_session_and_finishes() {
    let responses = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "tracked.txt", "content": "coder\n" }),
        )]),
        finish_response("done"),
    ];
    let (fixture, task) = setup(
        responses,
        "edit tracked.txt",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    fs::write(fixture._repo.path().join("tracked.txt"), "host\n").expect("host edit");
    git(fixture._repo.path(), &["add", "-A"]).await;
    git(fixture._repo.path(), &["commit", "-qm", "host edit"]).await;

    let sessions = fixture._sessions.path().to_path_buf();
    let manager = AgentManager::new(sessions.clone());
    manager.restore().expect("restore");
    let cancel = CancellationToken::new();
    let error = manager
        .rebase_onto_head("job", &cancel)
        .await
        .expect_err("conflict");
    assert!(
        matches!(error, BackendError::RebaseConflict(_)),
        "{error:?}"
    );
    assert!(
        !fixture
            .workspace
            .rebase_in_progress()
            .await
            .expect("status")
    );

    let pending = manager
        .begin_rebase_conflict_fix("job", &cancel)
        .await
        .expect("begin")
        .expect("conflict pending");
    assert_eq!(pending.id, "job");
    assert!(
        fixture
            .workspace
            .rebase_in_progress()
            .await
            .expect("status")
    );

    let base_url = scripted_server(vec![
        tool_response(vec![
            ("finish", json!({ "summary": "premature" })),
            ("scratch_commit", json!({ "message": "premature" })),
        ]),
        tool_response(vec![(
            "write_file",
            json!({ "path": "tracked.txt", "content": "merged\n" }),
        )]),
        tool_response(vec![("rebase_continue", json!({}))]),
        finish_response("resolved conflict"),
    ])
    .await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let running = manager
        .send_prompt(
            "job",
            REBASE_CONFLICT_PROMPT.to_owned(),
            Vec::new(),
            None,
            None,
            provider,
            String::new(),
            FunctionPlugins::default(),
        )
        .await
        .expect("send conflict prompt");
    assert!(matches!(running.state, AgentJobState::Running));

    let finished = timeout(Duration::from_secs(10), async {
        loop {
            let job = manager.status("job").expect("job");
            if matches!(
                job.state,
                AgentJobState::Done { .. } | AgentJobState::Failed { .. }
            ) {
                break job;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("conflict fix timed out");
    assert!(
        matches!(finished.state, AgentJobState::Done { .. }),
        "{finished:?}"
    );
    assert!(
        !fixture
            .workspace
            .rebase_in_progress()
            .await
            .expect("status")
    );
    assert!(
        manager
            .history("job")
            .iter()
            .any(|turn| turn.text == REBASE_CONFLICT_PROMPT)
    );
    let trace = manager.status("job").expect("status").trace;
    let full_trace = manager.export("job").expect("export").trace;
    let full_result = |index: u32| {
        full_trace
            .get(index as usize)
            .map(|step| step.result.clone())
            .unwrap_or_default()
    };
    assert!(trace.iter().any(|step| {
        step.tool == "finish" && full_result(step.index).contains("rebase is still in progress")
    }));
    assert!(trace.iter().any(|step| {
        step.tool == "scratch_commit" && full_result(step.index).contains("rebase is in progress")
    }));
    let diff = manager.diff("job").await.expect("diff");
    assert!(diff.contains("+merged"), "{diff}");
    assert!(!diff.contains("+host"), "{diff}");

    let restored = AgentManager::new(sessions);
    restored.restore().expect("restore");
    let restored_diff = restored.diff("job").await.expect("restored diff");
    assert!(restored_diff.contains("+merged"), "{restored_diff}");
    restored.discard("job").await.expect("discard");
}

#[tokio::test]
async fn rebase_and_merge_rebases_then_fast_forwards_and_cleans_up() {
    let responses = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "coder.txt", "content": "coder\n" }),
        )]),
        finish_response("done"),
    ];
    let (fixture, task) = setup(
        responses,
        "add coder.txt",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    fs::write(fixture._repo.path().join("host.txt"), "host\n").expect("host file");
    git(fixture._repo.path(), &["add", "-A"]).await;
    git(fixture._repo.path(), &["commit", "-qm", "host change"]).await;

    let sessions = fixture._sessions.path().to_path_buf();
    let manager = AgentManager::new(sessions.clone());
    manager.restore().expect("restore");
    let provider = StoredProvider {
        base_url: "http://127.0.0.1:9/v1".to_owned(),
        model: "test".to_owned(),
        ..StoredProvider::default()
    };
    let outcome = manager
        .rebase_and_merge(
            "job",
            provider,
            String::new(),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("merge");
    assert!(matches!(outcome, RebaseMergeStart::Merged), "{outcome:?}");
    assert!(
        fixture._repo.path().join("coder.txt").is_file(),
        "merged result must be on the host checkout"
    );
    assert!(
        !fixture.workspace.root.exists(),
        "merged scratch worktree must be removed"
    );
    assert!(
        sessions::read(&sessions, "job").is_some(),
        "merged saved session must be kept"
    );
    let statuses = git_out(fixture._repo.path(), &["status", "--porcelain"]).await;
    assert!(statuses.is_empty(), "worktree must be clean: {statuses}");
    let job = manager.status("job").expect("merged job stays listed");
    assert!(job.merged);
    assert!(
        manager
            .history("job")
            .iter()
            .any(|turn| turn.role == AgentTurnRole::Assistant && turn.text == MERGED_MESSAGE),
        "the merge must be shown in the chat"
    );
}

#[tokio::test]
async fn rebase_and_merge_resolves_conflicts_with_the_same_session() {
    let responses = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "tracked.txt", "content": "coder\n" }),
        )]),
        finish_response("done"),
    ];
    let (fixture, task) = setup(
        responses,
        "edit tracked.txt",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    fs::write(fixture._repo.path().join("tracked.txt"), "host\n").expect("host edit");
    git(fixture._repo.path(), &["add", "-A"]).await;
    git(fixture._repo.path(), &["commit", "-qm", "host edit"]).await;

    let sessions = fixture._sessions.path().to_path_buf();
    let manager = AgentManager::new(sessions.clone());
    manager.restore().expect("restore");
    let base_url = scripted_server(vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "tracked.txt", "content": "merged\n" }),
        )]),
        tool_response(vec![("rebase_continue", json!({}))]),
        finish_response("resolved conflict"),
    ])
    .await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let outcome = manager
        .rebase_and_merge(
            "job",
            provider,
            String::new(),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("merge");
    assert!(
        matches!(outcome, RebaseMergeStart::FixingConflicts(_)),
        "{outcome:?}"
    );

    timeout(Duration::from_secs(10), async {
        loop {
            let finished = manager
                .status("job")
                .is_some_and(|job| job.merged || matches!(job.state, AgentJobState::Failed { .. }));
            if finished && fixture._repo.path().join("tracked.txt").is_file() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("merge after conflict fix timed out");
    assert_eq!(
        fs::read_to_string(fixture._repo.path().join("tracked.txt")).expect("merged file"),
        "merged\n"
    );
    assert!(
        !fixture.workspace.root.exists(),
        "merged scratch worktree must be removed"
    );
    assert!(
        sessions::read(&sessions, "job").is_some(),
        "merged saved session must be kept"
    );
    assert!(manager.status("job").is_some_and(|job| job.merged));
}

#[tokio::test]
async fn rebase_and_merge_stops_after_five_attempts() {
    let first = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "tracked.txt", "content": "coder\n" }),
        )]),
        finish_response("done"),
    ];
    let mut responses = Vec::new();
    for _ in 0..5 {
        responses.push(finish_response("still conflicted"));
    }
    let (fixture, task) = setup(
        first,
        "edit tracked.txt",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    fs::write(fixture._repo.path().join("tracked.txt"), "host\n").expect("host edit");
    git(fixture._repo.path(), &["add", "-A"]).await;
    git(fixture._repo.path(), &["commit", "-qm", "host edit"]).await;

    let sessions = fixture._sessions.path().to_path_buf();
    let manager = AgentManager::new(sessions);
    manager.restore().expect("restore");
    let base_url = scripted_server(responses).await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let outcome = manager
        .rebase_and_merge(
            "job",
            provider,
            String::new(),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await;
    // First attempt conflicts and starts a fix turn.
    assert!(
        matches!(outcome, Ok(RebaseMergeStart::FixingConflicts(_))),
        "{outcome:?}"
    );
    timeout(Duration::from_secs(10), async {
        loop {
            let finished = manager.status("job").is_some_and(|job| {
                !job.merge_in_progress
                    && (job.error.is_some() || matches!(job.state, AgentJobState::Failed { .. }))
            });
            if finished {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("five merge attempts timed out");
    let job = manager.status("job").expect("job kept");
    assert!(
        !job.merged,
        "unresolvable conflicts must not merge the worktree"
    );
    assert!(
        !fixture._repo.path().join("tracked.txt").is_file()
            || fs::read_to_string(fixture._repo.path().join("tracked.txt"))
                .is_ok_and(|text| text == "host\n"),
        "host checkout must not receive the unresolved change"
    );
    assert!(
        fixture.workspace.root.exists(),
        "unmerged worktree must be kept for recovery"
    );
    let error = job
        .error
        .expect("exhausted attempts must explain the failure");
    assert!(error.contains("5 attempt"), "{error}");
}

#[tokio::test]
async fn merge_on_finish_merges_the_result_without_a_manual_action() {
    let responses = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "auto.txt", "content": "auto\n" }),
        )]),
        finish_response("done"),
    ];
    let (fixture, task) = setup_then(responses, "auto merge", AgentTaskMode::Build, |config| {
        config.merge_on_finish = true
    })
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert!(
        fixture._repo.path().join("auto.txt").is_file(),
        "merge on finish must fast-forward the host checkout"
    );
    assert!(
        !fixture.workspace.root.exists(),
        "merged scratch worktree must be removed"
    );
    assert!(
        sessions::read(fixture._sessions.path(), "job").is_some(),
        "merged saved session must be kept"
    );
    let job = fixture.handle.status();
    assert!(
        job.merged,
        "the finished job must report its result as merged"
    );
    assert!(
        !job.merge_in_progress,
        "merge on finish must clear the merge flag once merged"
    );
}

#[tokio::test]
async fn merge_on_finish_merges_a_prose_finish_reply() {
    // A model that answers with plain text (no `finish` tool call) still ends
    // the run through the finish path, so merge on finish must apply too.
    let responses = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "auto.txt", "content": "auto\n" }),
        )]),
        json!({
            "choices": [{
                "message": { "content": "Done." },
                "finish_reason": "stop"
            }],
            "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
        }),
    ];
    let (fixture, task) = setup_then(responses, "auto merge", AgentTaskMode::Build, |config| {
        config.merge_on_finish = true
    })
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert!(
        fixture._repo.path().join("auto.txt").is_file(),
        "merge on finish must fast-forward the host checkout"
    );
    assert!(
        !fixture.workspace.root.exists(),
        "merged scratch worktree must be removed"
    );
}

#[tokio::test]
async fn bare_merge_command_rebases_and_merges_without_a_prompt() {
    let responses = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "auto.txt", "content": "auto\n" }),
        )]),
        finish_response("done"),
    ];
    let (fixture, task) = setup(
        responses,
        "add auto.txt",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    let manager = AgentManager::new(fixture._sessions.path().to_path_buf());
    manager.restore().expect("restore");
    let provider = StoredProvider {
        base_url: "http://127.0.0.1:9/v1".to_owned(),
        model: "test".to_owned(),
        ..StoredProvider::default()
    };
    let job = manager
        .send_prompt(
            "job",
            "/merge".to_owned(),
            Vec::new(),
            None,
            None,
            provider,
            String::new(),
            FunctionPlugins::default(),
        )
        .await
        .expect("bare merge command");
    assert!(job.merged, "bare /merge must merge the finished worktree");
    assert!(
        fixture._repo.path().join("auto.txt").is_file(),
        "bare /merge must fast-forward the host checkout"
    );
    assert!(
        !fixture.workspace.root.exists(),
        "merged scratch worktree must be removed"
    );
}

#[tokio::test]
async fn follow_up_after_rebase_and_merge_recreates_the_worktree_and_merges_again() {
    let responses = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "first.txt", "content": "first\n" }),
        )]),
        finish_response("first"),
    ];
    let (fixture, task) = setup(
        responses,
        "add first.txt",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    let sessions = fixture._sessions.path().to_path_buf();
    let manager = AgentManager::new(sessions.clone());
    manager.restore().expect("restore");
    let provider = StoredProvider {
        base_url: "http://127.0.0.1:9/v1".to_owned(),
        model: "test".to_owned(),
        ..StoredProvider::default()
    };
    let outcome = manager
        .rebase_and_merge(
            "job",
            provider,
            String::new(),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("merge");
    assert!(matches!(outcome, RebaseMergeStart::Merged), "{outcome:?}");
    assert!(fixture._repo.path().join("first.txt").is_file());
    assert!(!fixture.workspace.root.exists());
    let merged_head = git_out(fixture._repo.path(), &["rev-parse", "HEAD"]).await;

    // A new prompt recreates the scratch worktree from the merged commit.
    let base_url = scripted_server(vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "second.txt", "content": "second\n" }),
        )]),
        finish_response("second"),
    ])
    .await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    manager
        .send_prompt(
            "job",
            "add second.txt".to_owned(),
            Vec::new(),
            None,
            None,
            provider,
            String::new(),
            FunctionPlugins::default(),
        )
        .await
        .expect("follow-up after merge");
    timeout(Duration::from_secs(10), async {
        loop {
            if let Some(job) = manager.status("job")
                && matches!(job.state, AgentJobState::Done { .. })
                && !job.merged
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("follow-up timed out");
    assert!(
        manager.status("job").is_some(),
        "the session must stay listed after a second merge"
    );
    let second_head = git_out(&fixture.workspace.root, &["rev-parse", "HEAD"]).await;
    assert_ne!(second_head, merged_head, "second commit sits on top");
    assert_eq!(
        git_out(&fixture.workspace.root, &["rev-parse", "HEAD^"]).await,
        merged_head,
        "the recreated worktree starts from the merged commit"
    );

    // Merge again after the follow-up.
    let provider = StoredProvider {
        base_url: "http://127.0.0.1:9/v1".to_owned(),
        model: "test".to_owned(),
        ..StoredProvider::default()
    };
    let outcome = manager
        .rebase_and_merge(
            "job",
            provider,
            String::new(),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("second merge");
    assert!(matches!(outcome, RebaseMergeStart::Merged), "{outcome:?}");
    assert!(fixture._repo.path().join("second.txt").is_file());
    assert!(fixture._repo.path().join("first.txt").is_file());
    assert!(sessions::read(&sessions, "job").is_some());
    assert!(!fixture.workspace.root.exists());
}

async fn setup_then(
    responses: Vec<Value>,
    task: &str,
    mode: AgentTaskMode,
    tune: impl FnOnce(&mut AgentRunConfig),
) -> (Fixture, tokio::task::JoinHandle<AgentJobState>) {
    let repo = tempfile::tempdir().expect("repo");
    git(repo.path(), &["init", "-q"]).await;
    git(repo.path(), &["config", "user.email", "test@example.com"]).await;
    git(repo.path(), &["config", "user.name", "Test"]).await;
    fs::write(repo.path().join("tracked.txt"), "tracked\n").expect("fixture");
    git(repo.path(), &["add", "-A"]).await;
    git(repo.path(), &["commit", "-qm", "init"]).await;
    let parent = tempfile::tempdir().expect("parent");
    let workspace = AgentWorkspace::provision(repo.path(), "HEAD", "job", Some(parent.path()))
        .await
        .expect("workspace");
    let base_url = scripted_server(responses).await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let mut config = AgentRunConfig {
        job_id: "job".to_owned(),
        repo: repo.path().to_path_buf(),
        base_ref: workspace.base_ref.clone(),
        base_ref_spec: Some("HEAD".to_owned()),
        mode,
        task: task.to_owned(),
        images: Vec::new(),
        worktree_root: Some(parent.path().to_path_buf()),
        dockerfile: String::new(),
        network_allowed: false,
        use_docker: false,
        live: false,
        main_worktree: false,
        conflict_fix: false,
        runtime: SandboxRuntime::Docker,
        memory_mb: 4096,
        cpus: 2,
        tmpfs_mb: 512,
        gpu: false,
        docker_in_docker: false,
        vnc_enabled: false,
        exec_timeout_ms: 5_000,
        tool_result_chars: 4096,
        test_command: None,
        question_timeout_ms: 0,
        context_budget_percent: 50,
        include_instructions: true,
        provider_id: None,
        model: None,
        merge_on_finish: false,
        limits: AgentLimits::default(),
    };
    tune(&mut config);
    let sessions = tempfile::tempdir().expect("sessions");
    let job = AgentJob {
        id: config.job_id.clone(),
        title: String::new(),
        mode,
        state: AgentJobState::Running,
        todos: Vec::new(),
        commits: Vec::new(),
        resumable: false,
        prompt_count: 0,
        history_count: 0,
        llm_duration_ms: 0,
        trace: Vec::new(),
        diff_bytes: 0,
        diff_preview: String::new(),
        error: None,
        context_usage: None,
        merged: false,
        live: false,
        main_worktree: false,
        merge_on_finish: config.merge_on_finish,
        merge_in_progress: false,
        vnc_port: None,
    };
    let handle = Arc::new(AgentHandle::new(
        job,
        config.clone(),
        workspace.clone(),
        sessions.path().to_path_buf(),
    ));
    let deps = AgentDeps {
        config,
        provider,
        api_key: String::new(),
        workspace: workspace.clone(),
        sandbox: None,
        checkpoint: None,
        handle: handle.clone(),
        plugins: FunctionPlugins::default(),
    };
    let task = tokio::spawn(run_agent_job(deps));
    (
        Fixture {
            _repo: repo,
            _parent: parent,
            _sessions: sessions,
            workspace,
            handle,
        },
        task,
    )
}

#[tokio::test]
async fn discard_removes_the_saved_agent_session_and_journal() {
    let responses = vec![finish_response("done")];
    let (fixture, task) = setup(
        responses,
        "finish quickly",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    let sessions = fixture._sessions.path();
    let manager = AgentManager::new(sessions.to_path_buf());
    manager.restore().expect("restore");
    assert!(manager.status("job").is_some());
    manager.discard("job").await.expect("discard");
    assert!(!sessions.join("job.json").exists());
    assert!(!sessions.join("job.prompts.jsonl").exists());
}

#[tokio::test]
async fn finish_snapshots_dirty_edits() {
    let responses = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "dirty.txt", "content": "dirty\n" }),
        )]),
        finish_response("done"),
    ];
    let (fixture, task) = setup(
        responses,
        "write dirty.txt",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;

    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert_eq!(fixture.handle.status().commits.len(), 1);
    let diff = fixture.workspace.diff().await.expect("diff");
    assert!(diff.contains("dirty.txt"));
    assert!(diff.contains("+dirty"));
    let cancel = CancellationToken::new();
    let message = crate::exec::run_git_checked(
        &fixture.workspace.root,
        &["log".to_owned(), "-1".to_owned(), "--format=%s".to_owned()],
        &cancel,
    )
    .await
    .expect("commit message");
    assert_eq!(message.stdout.trim(), "done");

    let author = crate::exec::run_git_checked(
        &fixture.workspace.root,
        &[
            "log".to_owned(),
            "-1".to_owned(),
            "--format=%an%n%ae".to_owned(),
        ],
        &cancel,
    )
    .await
    .expect("commit author");
    assert_eq!(
        author.stdout.lines().collect::<Vec<_>>(),
        ["Test", "test@example.com"]
    );
}

#[test]
fn plan_mode_exposes_inspection_and_shell_tools() {
    let names = |mode| {
        native_tools(mode, &FunctionPlugins::default())
            .into_iter()
            .filter_map(|tool| tool["function"]["name"].as_str().map(ToOwned::to_owned))
            .collect::<Vec<_>>()
    };
    let plan = names(AgentTaskMode::Plan);
    for expected in [
        "list_files",
        "read_file",
        "search_code",
        "git_log",
        "show_commit",
        "bash",
        "todo_write",
        "finish",
    ] {
        assert!(plan.iter().any(|name| name == expected), "{plan:?}");
    }
    assert!(
        !plan.iter().any(|name| name == "ask_user"),
        "ask_user is a plugin and must be absent when disabled: {plan:?}"
    );
    let plan_with_plugin = native_tools(AgentTaskMode::Plan, &ask_user_plugins())
        .into_iter()
        .filter_map(|tool| tool["function"]["name"].as_str().map(ToOwned::to_owned))
        .collect::<Vec<_>>();
    assert!(
        plan_with_plugin.iter().any(|name| name == "ask_user"),
        "{plan_with_plugin:?}"
    );
    for forbidden in ["write_file", "edit_file", "scratch_commit"] {
        assert!(!plan.iter().any(|name| name == forbidden), "{plan:?}");
    }
    let build = names(AgentTaskMode::Build);
    for expected in ["write_file", "edit_file", "bash", "scratch_commit"] {
        assert!(build.iter().any(|name| name == expected), "{build:?}");
    }
}

#[tokio::test]
async fn plan_mode_refuses_writes_and_finishes() {
    let responses = vec![
        tool_response(vec![
            (
                "write_file",
                json!({ "path": "plan.txt", "content": "should not exist" }),
            ),
            ("bash", json!({ "command": "touch plan.txt" })),
        ]),
        finish_response("plan"),
    ];
    let (fixture, task) = setup(
        responses,
        "plan a change",
        AgentTaskMode::Plan,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert!(!fixture.workspace.root.join("plan.txt").exists());
    let trace = fixture.handle.status().trace;
    let write = trace
        .iter()
        .find(|step| step.tool == "write_file")
        .expect("write_file trace");
    let write_result = fixture
        .handle
        .trace_step(write.index as usize)
        .expect("write_file step");
    assert!(
        write_result
            .result_summary
            .contains("does not allow file writes"),
        "{trace:?}"
    );
    let bash = trace
        .iter()
        .find(|step| step.tool == "bash")
        .expect("bash trace");
    let bash_result = fixture
        .handle
        .trace_step(bash.index as usize)
        .expect("bash step");
    assert!(
        !bash_result.result_summary.contains("does not allow"),
        "{trace:?}"
    );
    let diff = fixture.workspace.diff().await.expect("diff");
    assert!(diff.is_empty(), "{diff}");
}

#[tokio::test]
async fn plan_mode_finish_leaves_dirty_worktree_uncommitted() {
    let responses = vec![finish_response("plan")];
    let (fixture, task) = setup_seeded(
        responses,
        "plan a change",
        AgentTaskMode::Plan,
        AgentLimits::default(),
        |workspace| {
            fs::write(workspace.root.join("dirty.txt"), "dirty\n").expect("dirty file");
        },
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert_eq!(fixture.handle.status().commits, Vec::<String>::new());
    assert!(
        fixture
            .workspace
            .commits()
            .await
            .expect("commits")
            .is_empty()
    );
    let diff = fixture.workspace.diff().await.expect("diff");
    assert!(diff.contains("dirty.txt"), "{diff}");
    assert!(diff.contains("+dirty"), "{diff}");
    assert!(fixture.workspace.root.join("dirty.txt").exists());
}

#[test]
fn ask_mode_exposes_inspection_and_shell_tools() {
    let names = |mode| {
        native_tools(mode, &FunctionPlugins::default())
            .into_iter()
            .filter_map(|tool| tool["function"]["name"].as_str().map(ToOwned::to_owned))
            .collect::<Vec<_>>()
    };
    let ask = names(AgentTaskMode::Ask);
    for expected in [
        "list_files",
        "read_file",
        "search_code",
        "git_log",
        "show_commit",
        "bash",
        "todo_write",
        "finish",
    ] {
        assert!(ask.iter().any(|name| name == expected), "{ask:?}");
    }
    assert!(
        !ask.iter().any(|name| name == "ask_user"),
        "ask_user is a plugin and must be absent when disabled: {ask:?}"
    );
    for forbidden in ["write_file", "edit_file", "scratch_commit"] {
        assert!(!ask.iter().any(|name| name == forbidden), "{ask:?}");
    }
}

#[tokio::test]
async fn ask_mode_refuses_writes_and_answers() {
    let responses = vec![
        tool_response(vec![
            (
                "write_file",
                json!({ "path": "answer.txt", "content": "should not exist" }),
            ),
            ("bash", json!({ "command": "touch answer.txt" })),
            ("bash", json!({ "command": "cargo test --offline" })),
        ]),
        finish_response("the answer is 42"),
    ];
    let (fixture, task) = setup(
        responses,
        "where is the answer defined?",
        AgentTaskMode::Ask,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert!(!fixture.workspace.root.join("answer.txt").exists());
    let trace = fixture.handle.status().trace;
    let write = trace
        .iter()
        .find(|step| step.tool == "write_file")
        .expect("write_file trace");
    let write_result = fixture
        .handle
        .trace_step(write.index as usize)
        .expect("write_file step");
    assert!(
        write_result
            .result_summary
            .contains("call finish with the answer"),
        "{trace:?}"
    );
    let heavy = trace
        .iter()
        .find(|step| {
            fixture
                .handle
                .trace_step(step.index as usize)
                .is_some_and(|full| full.result.contains("ask mode is inspection-only"))
        })
        .expect("heavy bash refusal");
    let heavy_result = fixture
        .handle
        .trace_step(heavy.index as usize)
        .expect("heavy step");
    assert!(
        heavy_result.result.contains("call finish with the answer"),
        "{heavy_result:?}"
    );
    let diff = fixture.workspace.diff().await.expect("diff");
    assert!(diff.is_empty(), "{diff}");
    let history = fixture.handle.history();
    assert_eq!(history.last().expect("history").text, "the answer is 42");
}

#[tokio::test]
async fn ask_mode_finish_leaves_dirty_worktree_uncommitted() {
    let responses = vec![finish_response("an answer")];
    let (fixture, task) = setup_seeded(
        responses,
        "why is dirty.txt here?",
        AgentTaskMode::Ask,
        AgentLimits::default(),
        |workspace| {
            fs::write(workspace.root.join("dirty.txt"), "dirty\n").expect("dirty file");
        },
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert_eq!(fixture.handle.status().commits, Vec::<String>::new());
    assert!(
        fixture
            .workspace
            .commits()
            .await
            .expect("commits")
            .is_empty()
    );
    assert!(fixture.workspace.root.join("dirty.txt").exists());
}

#[tokio::test]
async fn ask_mode_wraps_up_at_its_own_round_limit() {
    let mut responses: Vec<Value> = (0..24)
        .map(|index| {
            tool_response(vec![(
                "bash",
                json!({ "command": format!("echo {index}") }),
            )])
        })
        .collect();
    responses.push(finish_response("the answer"));
    let (fixture, task) = setup(
        responses,
        "answer a question",
        AgentTaskMode::Ask,
        AgentLimits::default(),
    )
    .await;

    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert!(
        fixture.handle.messages().iter().any(|message| message
            .content
            .contains("answer reached its round or time limit")),
        "ask-specific wrap-up nudge must be sent"
    );
    let history = fixture.handle.history();
    assert_eq!(history.last().expect("history").text, "the answer");
}

#[tokio::test]
async fn ask_user_pauses_and_resumes() {
    let responses = vec![
        tool_response(vec![(
            "ask_user",
            json!({
                "question": "which option?",
                "options": [{ "label": "a" }, { "label": "b" }]
            }),
        )]),
        finish_response("answered"),
    ];
    let (fixture, task) = setup_ask_user(responses, "ambiguous task", AgentTaskMode::Build).await;

    // Wait until the loop parks on the question.
    timeout(Duration::from_secs(5), async {
        loop {
            if matches!(
                fixture.handle.status().state,
                AgentJobState::AwaitingInput { .. }
            ) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("waiting for question");

    let history = fixture.handle.history();
    assert_eq!(history.len(), 2, "{history:?}");
    assert_eq!(history[1].role, AgentTurnRole::Question);
    assert!(history[1].text.contains("which option?"));
    assert!(history[1].text.contains("- a"));

    assert!(!fixture.handle.answer(AgentAnswer {
        option: Some("not-an-option".to_owned()),
        free_text: None,
    }));
    assert!(fixture.handle.answer(AgentAnswer {
        option: Some("b".to_owned()),
        free_text: None,
    }));

    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert_eq!(fixture.handle.prompts().len(), 2);
    let history = fixture.handle.history();
    assert_eq!(history.len(), 4, "{history:?}");
    assert_eq!(history[2].role, AgentTurnRole::Answer);
    assert_eq!(history[2].text, "selected: b");
    assert_eq!(history[3].role, AgentTurnRole::Assistant);
    assert_eq!(history[3].text, "answered");
}

#[tokio::test]
async fn cap_round_refuses_everything_but_finish() {
    let responses = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "a.txt", "content": "a\n" }),
        )]),
        tool_response(vec![
            ("bash", json!({ "command": "echo hi" })),
            ("finish", json!({ "summary": "capped" })),
        ]),
    ];
    let limits = AgentLimits {
        max_rounds: 1,
        ..AgentLimits::default()
    };
    let (fixture, task) = setup(responses, "do work", AgentTaskMode::Build, limits).await;

    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    let messages = fixture.handle.messages();
    assert!(
        messages
            .iter()
            .any(|message| message.content.contains("round limit: only finish")),
        "the bash call must be refused, not executed"
    );
    assert!(
        !messages
            .iter()
            .any(|message| message.content.contains("bash is unavailable")),
        "bash must never reach the tool layer during a capped round"
    );
}

#[tokio::test]
async fn repeat_signature_pauses() {
    let responses = vec![tool_response(vec![(
        "read_file",
        json!({ "path": "tracked.txt" }),
    )])];
    let (fixture, task) = setup(
        responses,
        "keep reading",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;

    let state = wait_done(task).await;
    match state {
        AgentJobState::Paused { reason, .. } => assert!(reason.contains("loop"), "{reason}"),
        other => panic!("expected Paused, got {other:?}"),
    }
    assert!(fixture.handle.checkpoint().is_some());
}

#[tokio::test]
async fn oversized_prompt_pauses_with_checkpoint_and_resumes() {
    let oversized = "x".repeat(8_000);
    let (fixture, task) = setup_seeded_with_context(
        Vec::new(),
        "finish after raising context",
        AgentTaskMode::Build,
        AgentLimits::default(),
        512,
        Some(&oversized),
        |_| {},
    )
    .await;
    let state = wait_done(task).await;
    match &state {
        AgentJobState::Paused { reason, .. } => {
            assert!(reason.contains("too large"), "{reason}");
        }
        other => panic!("expected Paused, got {other:?}"),
    }
    let status = fixture.handle.status();
    assert!(status.resumable);
    let checkpoint = fixture.handle.checkpoint().expect("checkpoint preserved");
    assert!(checkpoint.messages.len() >= 2);
    assert!(checkpoint.messages[0].content.contains(&oversized));

    let manager = AgentManager::new(fixture._sessions.path().to_path_buf());
    manager.restore().expect("restore");
    let restored = manager.status("job").expect("restored job");
    assert!(matches!(restored.state, AgentJobState::Paused { .. }));
    assert!(restored.resumable);

    let base_url = scripted_server(vec![finish_response("resumed")]).await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let resumed = manager
        .resume("job", provider, String::new(), FunctionPlugins::default())
        .await
        .expect("resume");
    assert!(matches!(resumed.state, AgentJobState::Running));

    let finished = timeout(Duration::from_secs(10), async {
        loop {
            let job = manager.status("job").expect("job");
            if matches!(
                job.state,
                AgentJobState::Done { .. }
                    | AgentJobState::Paused { .. }
                    | AgentJobState::Failed { .. }
            ) {
                break job;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("resume timed out");
    assert!(
        matches!(finished.state, AgentJobState::Done { .. }),
        "{finished:?}"
    );
}

#[tokio::test]
async fn feature_mode_plans_commits_and_finishes() {
    let responses = vec![
        tool_response(vec![(
            "todo_write",
            json!({ "items": [
                    { "text": "write a", "status": "in_progress" },
                    { "text": "write b", "status": "pending" },
                    { "text": "test", "status": "pending" }
                ] }),
        )]),
        tool_response(vec![(
            "write_file",
            json!({ "path": "a.txt", "content": "a\n" }),
        )]),
        tool_response(vec![("scratch_commit", json!({ "message": "add a" }))]),
        tool_response(vec![(
            "write_file",
            json!({ "path": "b.txt", "content": "b\n" }),
        )]),
        tool_response(vec![("scratch_commit", json!({ "message": "add b" }))]),
        tool_response(vec![(
            "todo_write",
            json!({ "items": [
                    { "text": "write a", "status": "done" },
                    { "text": "write b", "status": "done" },
                    { "text": "test", "status": "done" }
                ] }),
        )]),
        finish_response("feature done"),
    ];
    let (fixture, task) = setup(
        responses,
        "add a and b",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;

    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    let status = fixture.handle.status();
    assert_eq!(status.commits.len(), 2);
    assert_eq!(status.todos.len(), 3);
    assert!(
        status
            .todos
            .iter()
            .all(|todo| todo.status == git_centola_types::AgentTodoStatus::Done)
    );
    let diff = fixture.workspace.diff().await.expect("diff");
    assert!(diff.contains("a.txt"));
    assert!(diff.contains("b.txt"));
}

#[tokio::test]
async fn finish_marks_remaining_todos_done() {
    let responses = vec![
        tool_response(vec![(
            "todo_write",
            json!({ "items": [
                    { "text": "write a", "status": "done" },
                    { "text": "write b", "status": "in_progress" },
                    { "text": "test", "status": "pending" }
                ] }),
        )]),
        finish_response("done anyway"),
    ];
    let (fixture, task) = setup(
        responses,
        "do work",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;

    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    let status = fixture.handle.status();
    assert_eq!(status.todos.len(), 3);
    assert!(
        status
            .todos
            .iter()
            .all(|todo| todo.status == AgentTodoStatus::Done),
        "{:?}",
        status.todos
    );
    let checkpoint = fixture.handle.checkpoint().expect("checkpoint");
    assert!(
        checkpoint
            .todos
            .iter()
            .all(|todo| todo.status == AgentTodoStatus::Done),
        "{:?}",
        checkpoint.todos
    );
}

#[tokio::test]
async fn plan_follow_up_can_switch_to_implementation_mode() {
    let responses = vec![finish_response("plan")];
    let (fixture, task) = setup(
        responses,
        "plan the change",
        AgentTaskMode::Plan,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    let manager = AgentManager::new(fixture._sessions.path().to_path_buf());
    manager.restore().expect("restore");
    let base_url = scripted_server(vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "implemented.txt", "content": "done" }),
        )]),
        finish_response("implemented"),
    ])
    .await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    manager
        .send_prompt(
            "job",
            "implement it".to_owned(),
            Vec::new(),
            Some(AgentTaskMode::Build),
            None,
            provider,
            String::new(),
            FunctionPlugins::default(),
        )
        .await
        .expect("implement plan");

    timeout(Duration::from_secs(10), async {
        loop {
            if let Some(job) = manager.status("job")
                && matches!(job.state, AgentJobState::Done { .. })
                && job.mode == AgentTaskMode::Build
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("plan follow-up timed out");

    assert!(fixture.workspace.root.join("implemented.txt").is_file());
    let diff = fixture.workspace.diff().await.expect("diff");
    assert!(diff.contains("implemented.txt"), "{diff}");
}

#[tokio::test]
async fn plan_finish_summary_is_persisted_as_an_assistant_turn() {
    let plan = "# Plan\n\n- update coder";
    let responses = vec![finish_response(plan)];
    let (fixture, task) = setup(
        responses,
        "plan the coder change",
        AgentTaskMode::Plan,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(
        matches!(&state, AgentJobState::Done { commits } if commits.is_empty()),
        "{state:?}"
    );
    let history = fixture.handle.history();
    assert_eq!(history.len(), 2, "{history:?}");
    assert_eq!(history[0].role, AgentTurnRole::User);
    assert_eq!(history[1].role, AgentTurnRole::Assistant);
    assert_eq!(history[1].text, plan);
}

#[tokio::test]
async fn identical_finish_content_and_summary_are_not_duplicated() {
    let reply = "# Plan\n\n- update coder";
    let responses = vec![finish_response_with_content(reply, reply)];
    let (fixture, task) = setup(
        responses,
        "plan the coder change",
        AgentTaskMode::Plan,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    let history = fixture.handle.history();
    assert_eq!(history.len(), 2, "{history:?}");
    assert_eq!(history[1].role, AgentTurnRole::Assistant);
    assert_eq!(history[1].text, reply);
}

#[tokio::test]
async fn follow_up_after_done_continues_and_keeps_history() {
    let responses = vec![finish_response_with_content("first", "first reply")];
    let (fixture, task) = setup(
        responses,
        "first task",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    let manager = AgentManager::new(fixture._sessions.path().to_path_buf());
    manager.restore().expect("restore");
    let before = manager.history("job");
    assert_eq!(before.len(), 3, "{before:?}");
    assert_eq!(before[0].role, AgentTurnRole::User);
    assert_eq!(before[0].text, "first task");
    assert_eq!(before[1].role, AgentTurnRole::Assistant);
    assert_eq!(before[1].text, "first reply");
    assert_eq!(before[2].role, AgentTurnRole::Assistant);
    assert_eq!(before[2].text, "first");
    let history_len_before = before.len();

    let base_url =
        scripted_server(vec![finish_response_with_content("second", "second reply")]).await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let queued = manager
        .send_prompt(
            "job",
            "do more".to_owned(),
            Vec::new(),
            None,
            None,
            provider,
            String::new(),
            FunctionPlugins::default(),
        )
        .await
        .expect("send follow-up");
    // The prompt is visible in the conversation as soon as send_prompt
    // returns, before the worktree sync and sandbox start finish.
    assert!(matches!(queued.state, AgentJobState::Running), "{queued:?}");
    assert_eq!(queued.history_count as usize, history_len_before + 1);
    let history = manager.history("job");
    assert_eq!(history.last().expect("user turn").text, "do more");

    timeout(Duration::from_secs(10), async {
        loop {
            if let Some(job) = manager.status("job")
                && matches!(job.state, AgentJobState::Done { .. })
                && manager.history("job").len() >= 6
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("follow-up timed out");

    let history = manager.history("job");
    assert_eq!(history.len(), 6, "{history:?}");
    assert_eq!(history[3].role, AgentTurnRole::User);
    assert_eq!(history[3].text, "do more");
    assert_eq!(history[4].role, AgentTurnRole::Assistant);
    assert_eq!(history[4].text, "second reply");
    assert_eq!(history[5].role, AgentTurnRole::Assistant);
    assert_eq!(history[5].text, "second");
}

#[tokio::test]
async fn follow_up_rebases_worktree_onto_the_advanced_base() {
    let responses = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "coder.txt", "content": "coder\n" }),
        )]),
        tool_response(vec![("scratch_commit", json!({ "message": "coder work" }))]),
        finish_response("first"),
    ];
    let (fixture, task) = setup(
        responses,
        "add coder.txt",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    let repo = fixture._repo.path().to_path_buf();
    fs::write(repo.join("host.txt"), "host\n").expect("host file");
    git(&repo, &["add", "-A"]).await;
    git(&repo, &["commit", "-qm", "host change"]).await;
    let host_tip = git_out(&repo, &["rev-parse", "HEAD"]).await;

    let manager = AgentManager::new(fixture._sessions.path().to_path_buf());
    manager.restore().expect("restore");
    let base_url = scripted_server(vec![
        tool_response(vec![("read_file", json!({ "path": "host.txt" }))]),
        finish_response("second"),
    ])
    .await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    manager
        .send_prompt(
            "job",
            "do more".to_owned(),
            Vec::new(),
            None,
            None,
            provider,
            String::new(),
            FunctionPlugins::default(),
        )
        .await
        .expect("send follow-up");

    timeout(Duration::from_secs(10), async {
        loop {
            if let Some(job) = manager.status("job")
                && matches!(job.state, AgentJobState::Done { .. })
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("follow-up timed out");

    // The worktree carries the host tip before the session implements again,
    // so the coder's own commit now sits on top of the host change.
    let worktree_head = git_out(&fixture.workspace.root, &["rev-parse", "HEAD"]).await;
    assert_ne!(worktree_head, host_tip, "the coder commit must stay on top");
    let parent = git_out(&fixture.workspace.root, &["rev-parse", "HEAD^"]).await;
    assert_eq!(parent, host_tip, "base must be the current host tip");
    assert!(fixture.workspace.root.join("host.txt").is_file());
    let diff = manager.diff("job").await.expect("diff");
    assert!(diff.contains("+coder"), "{diff}");
    assert!(!diff.contains("+host"), "{diff}");
    manager.discard("job").await.expect("discard");
}

#[tokio::test]
async fn follow_up_rejected_for_cancelled_job() {
    let responses = vec![tool_response(vec![(
        "read_file",
        json!({ "path": "tracked.txt" }),
    )])];
    let (fixture, task) = setup(
        responses,
        "cancel me",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    fixture.handle.cancel();
    let state = wait_done(task).await;
    assert!(
        matches!(state, AgentJobState::Cancelled { .. }),
        "{state:?}"
    );

    let manager = AgentManager::new(fixture._sessions.path().to_path_buf());
    manager.restore().expect("restore");
    let provider = StoredProvider {
        base_url: "http://127.0.0.1:9/v1".to_owned(),
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let error = manager
        .send_prompt(
            "job",
            "continue".to_owned(),
            Vec::new(),
            None,
            None,
            provider,
            String::new(),
            FunctionPlugins::default(),
        )
        .await
        .expect_err("cancelled jobs cannot continue");
    assert!(error.to_string().contains("cannot continue"), "{error}");
}

#[tokio::test]
async fn agent_prompt_output_is_journaled_for_the_model_log() {
    let responses = vec![finish_response_with_content("done", "visible reply")];
    let (fixture, task) = setup(
        responses,
        "show output",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    let prompt = fixture.handle.log(0).expect("prompt");
    assert!(
        prompt
            .segments
            .iter()
            .any(|segment| matches!(segment.kind, ReviewOutputKind::Content)
                && segment.text == "visible reply"),
        "{:?}",
        prompt.segments
    );
}

#[tokio::test]
async fn resume_after_restart_finishes() {
    let responses = vec![tool_response(vec![(
        "read_file",
        json!({ "path": "tracked.txt" }),
    )])];
    let (fixture, task) = setup(
        responses,
        "keep reading",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Paused { .. }), "{state:?}");

    let manager = AgentManager::new(fixture._sessions.path().to_path_buf());
    manager.restore().expect("restore");
    let restored = manager.status("job").expect("restored job");
    assert!(matches!(restored.state, AgentJobState::Paused { .. }));
    assert!(restored.resumable);

    let base_url = scripted_server(vec![finish_response("resumed")]).await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    manager
        .resume("job", provider, String::new(), FunctionPlugins::default())
        .await
        .expect("resume");

    timeout(Duration::from_secs(10), async {
        loop {
            if let Some(job) = manager.status("job")
                && matches!(job.state, AgentJobState::Done { .. })
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("resumed job timed out");
}
#[tokio::test]
async fn prose_reply_finishes_without_an_extra_nudge_round() {
    let responses = vec![json!({
        "choices": [{
            "message": { "content": "Implemented and verified the change." },
            "finish_reason": "stop"
        }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
    })];
    let (fixture, task) = setup(
        responses.clone(),
        "finish with prose",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert_eq!(fixture.handle.prompts().len(), 1);
    let history = fixture.handle.history();
    assert!(
        history
            .iter()
            .any(|turn| turn.text == "Implemented and verified the change."),
        "{history:?}"
    );
}

#[tokio::test]
async fn parallel_read_only_tools_return_ordered_results() {
    let responses = vec![
        tool_response(vec![
            ("read_file", json!({ "path": "tracked.txt" })),
            ("list_files", json!({})),
        ]),
        finish_response("done"),
    ];
    let (fixture, task) = setup(
        responses,
        "inspect files",
        AgentTaskMode::Plan,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    let trace = fixture.handle.status().trace;
    assert_eq!(trace[0].tool, "read_file");
    assert!(
        fixture
            .handle
            .trace_step(trace[0].index as usize)
            .expect("read_file step")
            .result
            .contains("1: tracked"),
        "{trace:?}"
    );
    assert_eq!(trace[1].tool, "list_files");
    assert!(
        fixture
            .handle
            .trace_step(trace[1].index as usize)
            .expect("list_files step")
            .result
            .contains("tracked.txt"),
        "{trace:?}"
    );
}

#[test]
fn coder_requests_stream_by_default() {
    let provider = StoredProvider {
        model: "test".to_owned(),
        ..StoredProvider::default()
    };
    let streaming = build_request(
        &provider,
        &[],
        false,
        AgentTaskMode::Build,
        true,
        &FunctionPlugins::default(),
    );
    assert_eq!(streaming["stream"], json!(true));
    assert_eq!(streaming["stream_options"]["include_usage"], json!(true));
    let fallback = build_request(
        &provider,
        &[],
        false,
        AgentTaskMode::Build,
        false,
        &FunctionPlugins::default(),
    );
    assert!(fallback.get("stream").is_none());
}

#[tokio::test]
#[ignore = "requires a live local AI service and a docker-visible worktree root"]
async fn live_agent_smoke() {
    let base_url = std::env::var("CENTOLA_LIVE_BASE_URL")
        .unwrap_or_else(|_| "http://centola-live-llama:11434/v1".to_owned());
    let shared_root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/live-worktrees");
    std::fs::create_dir_all(&shared_root).expect("shared root");

    let repo = tempfile::tempdir().expect("repo");
    git(repo.path(), &["init", "-q"]).await;
    git(repo.path(), &["config", "user.email", "test@example.com"]).await;
    git(repo.path(), &["config", "user.name", "Test"]).await;
    fs::create_dir_all(repo.path().join("src")).expect("src");
    fs::write(
            repo.path().join("Cargo.toml"),
            "[package]\nname = \"live-smoke\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        )
        .expect("cargo");
    fs::write(
            repo.path().join("src/lib.rs"),
            "pub fn add(a: i32, b: i32) -> i32 { a - b }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() { assert_eq!(super::add(2, 2), 4); }\n}\n",
        )
        .expect("lib");
    git(repo.path(), &["add", "-A"]).await;
    git(repo.path(), &["commit", "-qm", "init"]).await;

    let workspace = AgentWorkspace::provision(repo.path(), "HEAD", "live", Some(&shared_root))
        .await
        .expect("workspace");
    let sandbox = Sandbox::start(
        SandboxRuntime::Docker,
        "live",
        &workspace.root,
        &repo.path().join(".git"),
        "rust:1-slim",
        false,
        false,
    )
    .await
    .expect("sandbox");
    let provider = StoredProvider {
        base_url,
        model: "local".to_owned(),
        context_window: 32_768,
        max_tokens: 8192,
        tool_result_chars: 8192,
        ..StoredProvider::default()
    };
    let config = AgentRunConfig {
            job_id: "live".to_owned(),
            repo: repo.path().to_path_buf(),
            base_ref: "HEAD".to_owned(),
            base_ref_spec: None,
            mode: AgentTaskMode::Build,
            task: "The test in this repository fails. Find the bug, fix it so `cargo test` passes, commit the change with a clear message, and call finish.".to_owned(),
            images: Vec::new(),
            worktree_root: Some(shared_root.clone()),
            dockerfile: "FROM rust:1-slim\n".to_owned(),
            network_allowed: false,
                use_docker: true,
                live: false,
                main_worktree: false,
                conflict_fix: false,
            runtime: SandboxRuntime::Docker,
            memory_mb: 4096,
            cpus: 2,
            tmpfs_mb: 512,
            gpu: false,
            docker_in_docker: false,
            vnc_enabled: false,
            exec_timeout_ms: 180_000,
            tool_result_chars: 8192,
            test_command: Some("cargo test".to_owned()),
            question_timeout_ms: 600_000,
            context_budget_percent: 50,
            include_instructions: true,
            provider_id: None,
            model: None,
            merge_on_finish: false,
            limits: AgentLimits::default(),
        };
    let sessions = tempfile::tempdir().expect("sessions");
    let job = AgentJob {
        id: "live".to_owned(),
        title: String::new(),
        mode: AgentTaskMode::Build,
        state: AgentJobState::Running,
        todos: Vec::new(),
        commits: Vec::new(),
        resumable: false,
        prompt_count: 0,
        history_count: 0,
        llm_duration_ms: 0,
        trace: Vec::new(),
        diff_bytes: 0,
        diff_preview: String::new(),
        error: None,
        context_usage: None,
        merged: false,
        live: false,
        main_worktree: false,
        merge_on_finish: false,
        merge_in_progress: false,
        vnc_port: None,
    };
    let handle = Arc::new(AgentHandle::new(
        job,
        config.clone(),
        workspace.clone(),
        sessions.path().to_path_buf(),
    ));
    let deps = AgentDeps {
        config,
        provider,
        api_key: String::new(),
        workspace: workspace.clone(),
        sandbox: Some(sandbox),
        checkpoint: None,
        handle: handle.clone(),
        plugins: FunctionPlugins::default(),
    };
    let mut task = tokio::spawn(run_agent_job(deps));
    let state = timeout(Duration::from_secs(1800), async {
        loop {
            tokio::select! {
                result = &mut task => break result.expect("join"),
                _ = tokio::time::sleep(Duration::from_millis(500)) => {
                    if let AgentJobState::AwaitingInput { question } = handle.status().state {
                        let answer = if let Some(option) = question.options.first() {
                            AgentAnswer {
                                option: Some(option.label.clone()),
                                free_text: None,
                            }
                        } else {
                            AgentAnswer {
                                option: None,
                                free_text: Some("Proceed with the safest option.".to_owned()),
                            }
                        };
                        let _ = handle.answer(answer);
                    }
                }
            }
        }
    })
    .await
    .expect("live agent timed out");
    eprintln!("live agent state: {state:?}");
    assert!(
        matches!(state, AgentJobState::Done { .. }),
        "live state: {state:?}\nlog: {:?}",
        handle.prompts()
    );
    let commits = workspace.commits().await.expect("commits");
    assert!(!commits.is_empty(), "the agent made no commits");
    let status = std::process::Command::new("git")
        .args([
            "-C",
            workspace.root.to_str().expect("utf8"),
            "status",
            "--porcelain",
        ])
        .output()
        .expect("git status");
    assert!(
        status.stdout.is_empty(),
        "worktree not clean: {}",
        String::from_utf8_lossy(&status.stdout)
    );
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let test = std::process::Command::new(cargo)
        .arg("test")
        .current_dir(&workspace.root)
        .status()
        .expect("cargo test");
    assert!(test.success(), "host-side cargo test failed");
    let ps = std::process::Command::new("docker")
        .args([
            "ps",
            "-a",
            "--filter",
            "name=centola-coder-live",
            "--format",
            "{{.Names}}",
        ])
        .output()
        .expect("docker ps");
    assert!(
        ps.stdout.is_empty(),
        "sandbox left running: {}",
        String::from_utf8_lossy(&ps.stdout)
    );
    workspace.discard().await.expect("discard");
}

#[tokio::test]
async fn retries_after_context_overflow_with_the_reported_context() {
    let repo = tempfile::tempdir().expect("repo");
    git(repo.path(), &["init", "-q"]).await;
    git(repo.path(), &["config", "user.email", "test@example.com"]).await;
    git(repo.path(), &["config", "user.name", "Test"]).await;
    fs::write(repo.path().join("tracked.txt"), "tracked\n").expect("fixture");
    git(repo.path(), &["add", "-A"]).await;
    git(repo.path(), &["commit", "-qm", "init"]).await;
    let parent = tempfile::tempdir().expect("parent");
    let workspace = AgentWorkspace::provision(repo.path(), "HEAD", "job", Some(parent.path()))
        .await
        .expect("workspace");
    let overflow = json!({
        "error": {
            "code": 400,
            "message": "request (9000 tokens) exceeds the available context size (8192 tokens), try increasing it",
            "type": "exceed_context_size_error",
            "n_prompt_tokens": 9000,
            "n_ctx": 8192
        }
    });
    let base_url = status_server(vec![(400, overflow), (200, finish_response("done"))]).await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 8192,
        max_tokens: 512,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let config = AgentRunConfig {
        job_id: "job".to_owned(),
        repo: repo.path().to_path_buf(),
        base_ref: workspace.base_ref.clone(),
        base_ref_spec: Some("HEAD".to_owned()),
        mode: AgentTaskMode::Build,
        task: "finish".to_owned(),
        images: Vec::new(),
        worktree_root: Some(parent.path().to_path_buf()),
        dockerfile: String::new(),
        network_allowed: false,
        use_docker: false,
        live: false,
        main_worktree: false,
        conflict_fix: false,
        runtime: SandboxRuntime::Docker,
        memory_mb: 4096,
        cpus: 2,
        tmpfs_mb: 512,
        gpu: false,
        docker_in_docker: false,
        vnc_enabled: false,
        exec_timeout_ms: 5_000,
        tool_result_chars: 4096,
        test_command: None,
        question_timeout_ms: 0,
        context_budget_percent: 50,
        include_instructions: true,
        provider_id: None,
        model: None,
        merge_on_finish: false,
        limits: AgentLimits::default(),
    };
    let sessions = tempfile::tempdir().expect("sessions");
    let job = AgentJob {
        id: config.job_id.clone(),
        title: String::new(),
        mode: AgentTaskMode::Build,
        state: AgentJobState::Running,
        todos: Vec::new(),
        commits: Vec::new(),
        resumable: false,
        prompt_count: 0,
        history_count: 0,
        llm_duration_ms: 0,
        trace: Vec::new(),
        diff_bytes: 0,
        diff_preview: String::new(),
        error: None,
        context_usage: None,
        merged: false,
        live: false,
        main_worktree: false,
        merge_on_finish: false,
        merge_in_progress: false,
        vnc_port: None,
    };
    let handle = Arc::new(AgentHandle::new(
        job,
        config.clone(),
        workspace.clone(),
        sessions.path().to_path_buf(),
    ));
    let state = run_agent_job(AgentDeps {
        config,
        provider,
        api_key: String::new(),
        workspace,
        sandbox: None,
        checkpoint: None,
        handle: handle.clone(),
        plugins: FunctionPlugins::default(),
    })
    .await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert!(
        handle
            .status()
            .trace
            .iter()
            .any(|step| step.tool == "finish")
    );
}

#[test]
fn system_prompt_mentions_ask_user_only_when_the_plugin_is_enabled() {
    let config = AgentRunConfig {
        job_id: "job".to_owned(),
        repo: PathBuf::from("."),
        base_ref: "HEAD".to_owned(),
        base_ref_spec: None,
        mode: AgentTaskMode::Plan,
        task: "plan a change".to_owned(),
        images: Vec::new(),
        worktree_root: None,
        dockerfile: String::new(),
        network_allowed: false,
        use_docker: false,
        live: false,
        main_worktree: false,
        conflict_fix: false,
        runtime: SandboxRuntime::Docker,
        memory_mb: 4096,
        cpus: 2,
        tmpfs_mb: 512,
        gpu: false,
        docker_in_docker: false,
        vnc_enabled: false,
        exec_timeout_ms: 5_000,
        tool_result_chars: 4096,
        test_command: None,
        question_timeout_ms: 0,
        context_budget_percent: 50,
        include_instructions: true,
        provider_id: None,
        model: None,
        merge_on_finish: false,
        limits: AgentLimits::default(),
    };
    let disabled = system_prompt(&config, &FunctionPlugins::default());
    assert!(!disabled.contains("ask_user"), "{disabled}");
    for mode in [
        AgentTaskMode::Plan,
        AgentTaskMode::Ask,
        AgentTaskMode::Build,
    ] {
        let mut config = config.clone();
        config.mode = mode;
        let enabled = system_prompt(&config, &ask_user_plugins());
        assert!(
            enabled.contains("call ask_user"),
            "{mode:?} prompt must advertise ask_user: {enabled}"
        );
    }
}

#[test]
fn main_worktree_prompt_and_tools_advertise_writable_git() {
    let mut config = AgentRunConfig {
        job_id: "job".to_owned(),
        repo: PathBuf::from("."),
        base_ref: "HEAD".to_owned(),
        base_ref_spec: None,
        mode: AgentTaskMode::Build,
        task: "change it".to_owned(),
        images: Vec::new(),
        worktree_root: None,
        dockerfile: String::new(),
        network_allowed: false,
        use_docker: false,
        live: true,
        main_worktree: true,
        conflict_fix: false,
        runtime: SandboxRuntime::Docker,
        memory_mb: 4096,
        cpus: 2,
        tmpfs_mb: 512,
        gpu: false,
        docker_in_docker: false,
        vnc_enabled: false,
        exec_timeout_ms: 5_000,
        tool_result_chars: 4096,
        test_command: None,
        question_timeout_ms: 0,
        context_budget_percent: 50,
        include_instructions: true,
        provider_id: None,
        model: None,
        merge_on_finish: false,
        limits: AgentLimits::default(),
    };
    let prompt = system_prompt(&config, &FunctionPlugins::default());
    assert!(
        prompt.contains("main worktree with git write access"),
        "{prompt}"
    );
    assert!(prompt.contains("git is writable"), "{prompt}");
    assert!(!prompt.contains("git is read-only"), "{prompt}");

    let bash_writable = tool_definitions_with_git(AgentTaskMode::Build, true)
        .into_iter()
        .find(|tool| tool.name == "bash")
        .expect("bash tool");
    assert!(bash_writable.description.contains("git is writable"));
    assert!(
        !bash_writable
            .description
            .contains("git commit is unavailable")
    );
    assert!(
        tool_definitions_with_git(AgentTaskMode::Build, true)
            .iter()
            .all(|tool| tool.name != "scratch_commit"),
        "scratch_commit must not be advertised in the main worktree"
    );
    let commit_scratch = tool_definitions_with_git(AgentTaskMode::Build, false)
        .into_iter()
        .find(|tool| tool.name == "scratch_commit")
        .expect("scratch_commit");
    assert!(commit_scratch.description.contains("scratch branch"));

    config.main_worktree = false;
    config.live = false;
    let scratch = system_prompt(&config, &FunctionPlugins::default());
    assert!(scratch.contains("git is read-only"), "{scratch}");

    config.live = true;
    config.main_worktree = true;
    config.conflict_fix = true;
    let conflict = system_prompt(&config, &FunctionPlugins::default());
    assert!(
        conflict.contains("resolve every conflict and continue the operation"),
        "{conflict}"
    );
    assert!(conflict.contains("git is writable"), "{conflict}");
    assert!(
        !conflict.contains("implement on the checked-out branch"),
        "{conflict}"
    );
    let bash_readonly = tool_definitions_with_git(AgentTaskMode::Build, false)
        .into_iter()
        .find(|tool| tool.name == "bash")
        .expect("bash tool");
    assert!(
        bash_readonly
            .description
            .contains("git commit is unavailable")
    );
}

#[test]
fn round_limit_guard_still_executes_ask_user_when_the_plugin_is_enabled() {
    let disabled = FunctionPlugins::default();
    let enabled = ask_user_plugins();
    assert!(allowed_at_round_limit("finish", &disabled));
    assert!(allowed_at_round_limit("finish", &enabled));
    assert!(!allowed_at_round_limit("read_file", &disabled));
    assert!(!allowed_at_round_limit("ask_user", &disabled));
    assert!(allowed_at_round_limit("ask_user", &enabled));
}

#[tokio::test]
async fn plan_mode_can_ask_the_user_at_its_round_limit() {
    let mut responses: Vec<Value> = (0..24)
        .map(|index| {
            tool_response(vec![(
                "bash",
                json!({ "command": format!("echo {index}") }),
            )])
        })
        .collect();
    responses.push(tool_response(vec![(
        "ask_user",
        json!({
            "question": "which option?",
            "options": [{ "label": "keep" }, { "label": "drop" }]
        }),
    )]));
    responses.push(finish_response("implementation plan"));
    let (fixture, task) = setup_with_plugins(
        responses,
        "plan a change",
        AgentTaskMode::Plan,
        AgentLimits::default(),
        65_536,
        None,
        ask_user_plugins(),
        |_| {},
    )
    .await;

    timeout(Duration::from_secs(10), async {
        loop {
            if matches!(
                fixture.handle.status().state,
                AgentJobState::AwaitingInput { .. }
            ) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the plan must be able to ask the user after its round limit");
    assert!(fixture.handle.answer(AgentAnswer {
        option: Some("keep".to_owned()),
        free_text: None,
    }));
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    let history = fixture.handle.history();
    assert!(
        history
            .iter()
            .any(|turn| turn.role == AgentTurnRole::Question),
        "{history:?}"
    );
    assert_eq!(history.last().expect("history").text, "implementation plan");
}

#[test]
fn plan_mode_tool_descriptions_reflect_plan_behavior() {
    let plan = native_tools(AgentTaskMode::Plan, &FunctionPlugins::default());
    let find = |tools: &[Value], name: &str| {
        tools
            .iter()
            .find(|tool| tool["function"]["name"] == name)
            .and_then(|tool| tool["function"]["description"].as_str())
            .expect("tool description")
            .to_owned()
    };
    assert!(find(&plan, "finish").contains("implementation plan"));
    assert!(find(&plan, "bash").contains("refused"));

    let ask = native_tools(AgentTaskMode::Ask, &FunctionPlugins::default());
    assert!(find(&ask, "finish").contains("answer to the question"));
    assert!(find(&ask, "bash").contains("Ask mode"));
    assert!(find(&ask, "bash").contains("refused"));

    let build = native_tools(AgentTaskMode::Build, &FunctionPlugins::default());
    assert!(find(&build, "finish").contains("implemented"));
}

#[tokio::test]
async fn plan_mode_wraps_up_at_its_own_round_limit() {
    let mut responses: Vec<Value> = (0..24)
        .map(|index| {
            tool_response(vec![(
                "bash",
                json!({ "command": format!("echo {index}") }),
            )])
        })
        .collect();
    responses.push(finish_response("implementation plan"));
    let (fixture, task) = setup(
        responses,
        "plan a change",
        AgentTaskMode::Plan,
        AgentLimits::default(),
    )
    .await;

    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert_eq!(fixture.handle.prompts().len(), 25);
    let trace = fixture.handle.status().trace;
    assert_eq!(
        trace.iter().filter(|step| step.tool == "bash").count(),
        24,
        "{trace:?}"
    );
    assert!(
        fixture.handle.messages().iter().any(|message| message
            .content
            .contains("plan reached its round or time limit")),
        "plan-specific wrap-up nudge must be sent"
    );
    let history = fixture.handle.history();
    assert_eq!(history.last().expect("history").text, "implementation plan");
}

#[test]
fn repeated_timeouts_and_polling_are_flagged_for_plan_mode() {
    let timeout_call = crate::agent::tools::ToolCall {
        id: "c1".to_owned(),
        name: "bash".to_owned(),
        args: json!({ "command": "sleep 5; tail -3 /tmp/check.log" }),
    };
    let poll_call = crate::agent::tools::ToolCall {
        id: "c2".to_owned(),
        name: "bash".to_owned(),
        args: json!({ "command": "tail -3 /tmp/check.log" }),
    };
    let mut timeouts = 0usize;
    let mut polls = 0usize;
    let timed_out = adjust_bash_result(
        &timeout_call,
        "command timed out after 120s".to_owned(),
        AgentTaskMode::Plan,
        &mut timeouts,
        &mut polls,
    );
    assert_eq!((timeouts, polls), (1, 1));
    assert!(timed_out.contains("do not background commands"));
    assert!(timed_out.contains("Plan mode: do not background"));

    let polled = adjust_bash_result(
        &poll_call,
        "still compiling".to_owned(),
        AgentTaskMode::Plan,
        &mut timeouts,
        &mut polls,
    );
    assert_eq!((timeouts, polls), (1, 2));
    assert!(polled.contains("Plan mode: do not background"));
    assert!(polls >= 2, "repeated polling trips the plan wrap-up guard");
}

#[test]
fn repeated_timeouts_and_polling_are_flagged_for_build_mode() {
    let poll_call = crate::agent::tools::ToolCall {
        id: "c1".to_owned(),
        name: "bash".to_owned(),
        args: json!({ "command": "sleep 3; tail -3 /tmp/check.log" }),
    };
    let mut timeouts = 0usize;
    let mut polls = 0usize;
    let timed_out = adjust_bash_result(
        &poll_call,
        "command timed out after 600s".to_owned(),
        AgentTaskMode::Build,
        &mut timeouts,
        &mut polls,
    );
    assert_eq!((timeouts, polls), (1, 1));
    assert!(timed_out.contains("bounded foreground command"));
    assert!(timed_out.contains("Build mode: do not background"));
}

#[test]
fn repeated_build_commands_are_nudged_and_slow_commands_report_elapsed_time() {
    let call = crate::agent::tools::ToolCall {
        id: "c1".to_owned(),
        name: "bash".to_owned(),
        args: json!({ "command": "cargo test -p git-centola-ui --lib empty_state" }),
    };
    let mut runs = 0usize;
    for index in 1..=6 {
        let mut text = "test failed".to_owned();
        note_bash_result(&call, &mut text, 0, &mut runs);
        if index < 6 {
            assert!(
                !text.contains("build guard"),
                "unexpected early nudge: {text}"
            );
        } else {
            assert!(text.contains("build guard"), "{text}");
            assert!(text.contains("6 build/test commands"), "{text}");
        }
    }
    let mut slow = "finished".to_owned();
    note_bash_result(&call, &mut slow, 367_958, &mut runs);
    assert!(slow.contains("took 6m 07s"), "{slow}");
    assert!(slow.contains("avoid rerunning"), "{slow}");

    let read_call = crate::agent::tools::ToolCall {
        id: "c2".to_owned(),
        name: "bash".to_owned(),
        args: json!({ "command": "sed -n 1,20p src/lib.rs" }),
    };
    let mut runs = 0usize;
    let mut text = "file".to_owned();
    note_bash_result(&read_call, &mut text, 0, &mut runs);
    assert_eq!(runs, 0);
    assert_eq!(text, "file");
}

#[test]
fn build_prompt_encourages_batching_edits_and_avoiding_debug_probes() {
    let config = AgentRunConfig {
        job_id: "job".to_owned(),
        repo: PathBuf::from("."),
        base_ref: "HEAD".to_owned(),
        base_ref_spec: None,
        mode: AgentTaskMode::Build,
        task: "change it".to_owned(),
        images: Vec::new(),
        worktree_root: None,
        dockerfile: String::new(),
        network_allowed: false,
        use_docker: false,
        live: false,
        main_worktree: false,
        conflict_fix: false,
        runtime: SandboxRuntime::Docker,
        memory_mb: 4096,
        cpus: 2,
        tmpfs_mb: 512,
        gpu: false,
        docker_in_docker: false,
        vnc_enabled: false,
        exec_timeout_ms: 5_000,
        tool_result_chars: 4096,
        test_command: None,
        question_timeout_ms: 0,
        context_budget_percent: 50,
        include_instructions: true,
        provider_id: None,
        model: None,
        merge_on_finish: false,
        limits: AgentLimits::default(),
    };
    let prompt = system_prompt(&config, &FunctionPlugins::default());
    assert!(prompt.contains("edit_file/write_file"), "{prompt}");
    assert!(
        prompt.contains("settle the design before editing"),
        "{prompt}"
    );
    assert!(
        prompt.contains("do not restate a settled design across steps"),
        "{prompt}"
    );
    assert!(prompt.contains("re-read that exact block"), "{prompt}");
    assert!(
        prompt.contains("batch all edits before verifying"),
        "{prompt}"
    );
    assert!(
        prompt.contains("do not add temporary debug prints"),
        "{prompt}"
    );
    assert!(prompt.contains("clippy, or fmt at most once"), "{prompt}");
}

#[tokio::test]
async fn build_mode_blocks_background_polling_after_repeated_timeouts() {
    let responses = vec![
        tool_response(vec![(
            "bash",
            json!({ "command": "nohup cargo check > /tmp/check.log 2>&1 &" }),
        )]),
        tool_response(vec![(
            "bash",
            json!({ "command": "sleep 3; tail -2 /tmp/check.log" }),
        )]),
        tool_response(vec![(
            "bash",
            json!({ "command": "sleep 3; tail -3 /tmp/check.log" }),
        )]),
        finish_response("done"),
    ];
    let (fixture, task) = setup(
        responses,
        "fix the bug",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;

    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert!(
        fixture
            .handle
            .messages()
            .iter()
            .any(|message| message.content == BUILD_POLL_GUARD_NUDGE),
        "the build guard nudge must be sent"
    );
    let trace = fixture.handle.status().trace;
    assert!(
        trace.iter().any(|step| {
            fixture
                .handle
                .trace_step(step.index as usize)
                .is_some_and(|full| full.result.contains("build guard"))
        }),
        "the poll command after the guard must be refused: {trace:?}"
    );
}

#[tokio::test]
async fn build_mode_nudges_after_prolonged_read_only_exploration() {
    let mut responses: Vec<Value> = (0..BUILD_PROGRESS_ROUNDS)
        .map(|index| {
            tool_response(vec![(
                "bash",
                json!({ "command": format!("echo {index}") }),
            )])
        })
        .collect();
    responses.push(finish_response("done"));
    let (fixture, task) = setup(
        responses,
        "fix the bug",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;

    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert!(
        fixture
            .handle
            .messages()
            .iter()
            .any(|message| message.content == BUILD_PROGRESS_NUDGE),
        "the build progress nudge must be sent"
    );
}

#[test]
fn coder_prompt_budget_is_capped_by_the_configured_window_fraction() {
    let large = StoredProvider {
        context_window: 1_000_000,
        ..StoredProvider::default()
    };
    assert_eq!(coder_prompt_budget(&large, 1_000, 50), 500_000);
    assert_eq!(
        coder_prompt_budget(&large, 1_000, 100),
        1_000_000 - 250_000 - 1_000 - 512
    );

    let medium = StoredProvider {
        context_window: 32_768,
        ..StoredProvider::default()
    };
    assert_eq!(coder_prompt_budget(&medium, 1_000, 50), 16_384);

    let small = StoredProvider {
        context_window: 8_192,
        ..StoredProvider::default()
    };
    assert_eq!(coder_prompt_budget(&small, 300, 50), 8_192 / 2);
}

#[test]
fn coder_context_window_matches_the_effective_prompt_budget() {
    let large = StoredProvider {
        context_window: 1_048_576,
        ..StoredProvider::default()
    };
    assert_eq!(coder_context_window(&large, 1_000, 50), 524_288);

    let medium = StoredProvider {
        context_window: 32_768,
        ..StoredProvider::default()
    };
    assert_eq!(coder_context_window(&medium, 1_000, 50), 16_384);

    let small = StoredProvider {
        context_window: 8_192,
        ..StoredProvider::default()
    };
    assert_eq!(coder_context_window(&small, 300, 50), 4_096);

    let tiny = StoredProvider {
        context_window: 512,
        ..StoredProvider::default()
    };
    assert_eq!(coder_context_window(&tiny, 0, 50), 512);
}

#[test]
fn build_progress_limits_scale_with_context_window() {
    let small = StoredProvider {
        context_window: 8_192,
        ..StoredProvider::default()
    };
    assert_eq!(build_progress_limits(&small), (12, 90_000));

    let medium = StoredProvider {
        context_window: 32_768,
        ..StoredProvider::default()
    };
    assert_eq!(build_progress_limits(&medium), (16, 120_000));

    let large = StoredProvider {
        context_window: 65_536,
        ..StoredProvider::default()
    };
    assert_eq!(
        build_progress_limits(&large),
        (BUILD_PROGRESS_ROUNDS, BUILD_PROGRESS_LLM_MS)
    );
}

#[tokio::test]
async fn exported_log_records_the_effective_shell_timeout() {
    let responses = vec![finish_response("done")];
    let (fixture, task) = setup(
        responses,
        "fix the bug",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;

    wait_done(task).await;
    assert_eq!(fixture.handle.export().exec_timeout_ms, 5_000);
}

#[test]
fn build_tool_schema_stays_compact() {
    let tools = tool_catalogue(AgentTaskMode::Build, &FunctionPlugins::default());
    assert!(
        tools.tokens() <= 1_400,
        "build tool schema is {} tokens",
        tools.tokens()
    );
}

#[test]
fn bash_file_reads_get_a_structured_tool_hint() {
    let call = crate::agent::tools::ToolCall {
        id: "c1".to_owned(),
        name: "bash".to_owned(),
        args: json!({ "command": "sed -n 1,80p src/lib.rs" }),
    };
    let mut timeouts = 0usize;
    let mut polls = 0usize;
    let result = adjust_bash_result(
        &call,
        "file contents".to_owned(),
        AgentTaskMode::Build,
        &mut timeouts,
        &mut polls,
    );
    assert!(result.contains("use read_file/search_code"));
    assert_eq!((timeouts, polls), (0, 0));
}

#[tokio::test]
async fn build_mode_escalates_to_a_mutation_phase_after_second_nudge() {
    let mut responses: Vec<Value> = (0..36)
        .map(|index| {
            tool_response(vec![(
                "bash",
                json!({ "command": format!("echo {index}") }),
            )])
        })
        .collect();
    responses.push(tool_response(vec![(
        "read_file",
        json!({ "path": "tracked.txt" }),
    )]));
    responses.push(finish_response("done"));
    let (fixture, task) = setup(
        responses,
        "fix the bug",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;

    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert!(
        fixture
            .handle
            .messages()
            .iter()
            .any(|message| message.content == BUILD_MUTATION_NUDGE),
        "the mutation-phase nudge must be sent"
    );
    let trace = fixture.handle.status().trace;
    assert!(
        trace.iter().any(|step| {
            step.tool == "read_file"
                && fixture
                    .handle
                    .trace_step(step.index as usize)
                    .is_some_and(|full| full.result.contains("mutation phase"))
        }),
        "read-only tools must be refused in the mutation phase: {trace:?}"
    );
}

#[test]
fn stale_turn_guard_nudges_are_stripped_before_a_follow_up_prompt() {
    let refusal =
        "(round limit: only finish is executable — call finish with the implementation plan.)";
    let mut messages = vec![
        ChatMessage::user("plan a change"),
        ChatMessage::user(PLAN_ROUND_LIMIT_NUDGE),
        ChatMessage::tool("call_0".to_owned(), refusal.to_owned()),
        ChatMessage::user("go ahead and implement it"),
    ];

    strip_stale_turn_guards(&mut messages);

    assert!(
        !messages
            .iter()
            .any(|message| message.content == PLAN_ROUND_LIMIT_NUDGE),
        "the one-shot plan nudge must not survive into the next turn"
    );
    assert!(
        messages
            .iter()
            .any(|message| message.content == "plan a change"),
        "real user turns must be kept: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|message| message.content == "go ahead and implement it"),
        "the new prompt must be kept: {messages:?}"
    );
    let tool = messages
        .iter()
        .find(|message| message.role == "tool")
        .expect("tool result stays paired with its call");
    assert!(
        tool.content.contains("retry it now"),
        "stale refusals must be neutralised: {}",
        tool.content
    );
    assert!(
        !tool.content.contains("only finish is executable"),
        "{}",
        tool.content
    );
}

#[tokio::test]
async fn plan_round_limit_nudge_does_not_leak_into_a_follow_up_prompt() {
    let mut responses: Vec<Value> = (0..24)
        .map(|index| {
            tool_response(vec![(
                "bash",
                json!({ "command": format!("echo {index}") }),
            )])
        })
        .collect();
    responses.push(finish_response("implementation plan"));
    let (fixture, task) = setup(
        responses,
        "plan a change",
        AgentTaskMode::Plan,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert!(
        fixture.handle.messages().iter().any(|message| message
            .content
            .contains("plan reached its round or time limit")),
        "precondition: the plan run must have been wrapped up by its round limit"
    );

    let manager = AgentManager::new(fixture._sessions.path().to_path_buf());
    manager.restore().expect("restore");
    let (base_url, requests) = recording_server(vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "implemented.txt", "content": "done" }),
        )]),
        finish_response("implemented"),
    ])
    .await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    manager
        .send_prompt(
            "job",
            "GO".to_owned(),
            Vec::new(),
            Some(AgentTaskMode::Build),
            None,
            provider,
            String::new(),
            FunctionPlugins::default(),
        )
        .await
        .expect("send follow-up");

    timeout(Duration::from_secs(10), async {
        loop {
            let done = manager
                .status("job")
                .is_some_and(|job| matches!(job.state, AgentJobState::Done { .. }));
            if done && fixture.workspace.root.join("implemented.txt").is_file() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("follow-up timed out");

    let requests = requests.lock().unwrap();
    let first = requests.first().expect("follow-up request");
    assert!(
        first.contains("GO"),
        "the follow-up prompt must reach the model: {first}"
    );
    assert!(
        !first.contains("only finish is executable"),
        "the previous turn's round-limit guard must not leak into the follow-up: {first}"
    );
    assert!(
        !first.contains("plan reached its round or time limit"),
        "the previous turn's wrap-up nudge must not leak into the follow-up: {first}"
    );
    assert!(fixture.workspace.root.join("implemented.txt").is_file());
}

#[tokio::test]
async fn switching_mode_mid_run_applies_to_the_next_request() {
    let responses = vec![
        tool_response(vec![(
            "ask_user",
            json!({
                "question": "which option?",
                "options": [{ "label": "a" }, { "label": "b" }]
            }),
        )]),
        tool_response(vec![(
            "write_file",
            json!({ "path": "live.txt", "content": "written" }),
        )]),
        finish_response("done"),
    ];
    let (fixture, task) = setup(
        responses,
        "ambiguous task",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;

    // Wait until the loop parks on the question, then switch to Plan.
    timeout(Duration::from_secs(5), async {
        loop {
            if matches!(
                fixture.handle.status().state,
                AgentJobState::AwaitingInput { .. }
            ) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("waiting for question");

    fixture.handle.set_mode(AgentTaskMode::Plan);
    assert_eq!(fixture.handle.status().mode, AgentTaskMode::Plan);

    assert!(fixture.handle.answer(AgentAnswer {
        option: Some("b".to_owned()),
        free_text: None,
    }));
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    // The write was refused because Plan took effect, and the system prompt
    // and tool catalogue were refreshed.
    assert!(!fixture.workspace.root.join("live.txt").exists());
    let trace = fixture.handle.status().trace;
    let write = trace
        .iter()
        .find(|step| step.tool == "write_file")
        .expect("write_file trace");
    let write_result = fixture
        .handle
        .trace_step(write.index as usize)
        .expect("write_file step");
    assert!(
        write_result
            .result_summary
            .contains("does not allow file writes"),
        "{trace:?}"
    );
    let messages = fixture.handle.messages();
    let system = messages.first().expect("system message");
    assert!(
        system.content.contains("Plan mode:"),
        "system prompt must follow the new mode: {}",
        system.content
    );
}

#[tokio::test]
async fn queued_prompt_can_switch_mode_mid_run() {
    let responses = vec![
        tool_response(vec![
            ("read_file", json!({ "path": "tracked.txt" })),
            ("bash", json!({ "command": "touch refused.txt" })),
        ]),
        tool_response(vec![(
            "write_file",
            json!({ "path": "queued.txt", "content": "written" }),
        )]),
        finish_response("done"),
    ];
    let (gate_tx, gate_rx) = tokio::sync::oneshot::channel::<()>();
    let (base_url, requests) = gated_server(responses, gate_rx).await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let (fixture, task) = fixture_with(
        provider,
        "plan the change",
        AgentTaskMode::Plan,
        Vec::new(),
        |_| {},
    )
    .await;

    // Wait until the loop is parked on the first model request, then switch
    // the mode and queue a prompt while the run is live.
    timeout(Duration::from_secs(5), async {
        loop {
            if !requests.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("first request");
    {
        let requests = requests.lock().unwrap();
        let first = requests.first().expect("first request");
        assert!(
            first.contains("Plan mode:") && first.contains("\"name\":\"ask_user\""),
            "the first request must use the Plan catalogue: {first}"
        );
        assert!(
            !first.contains("\"name\":\"write_file\""),
            "Plan must not offer write_file: {first}"
        );
    }
    fixture.handle.set_mode(AgentTaskMode::Build);
    fixture
        .handle
        .append_user_turn("implement it".to_owned(), 1);
    fixture
        .handle
        .enqueue_prompt(AgentPrompt::text("implement it"));
    fixture.handle.persist();
    let _ = gate_tx.send(());

    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    assert_eq!(fixture.handle.status().mode, AgentTaskMode::Build);
    assert!(fixture.workspace.root.join("queued.txt").is_file());
    assert!(!fixture.workspace.root.join("refused.txt").exists());

    let requests = requests.lock().unwrap();
    let second = requests.get(1).expect("second request");
    assert!(
        second.contains("implement it"),
        "the queued prompt must reach the next request: {second}"
    );
    assert!(
        second.contains("Build mode:"),
        "the system prompt must follow the new mode: {second}"
    );
    assert!(
        second.contains("\"name\":\"write_file\""),
        "Build must offer write_file: {second}"
    );
}

#[tokio::test]
async fn prompt_sent_to_a_running_session_pauses_the_turn_and_continues_with_it() {
    let (base_url, requests) = delayed_first_server(
        vec![
            finish_response("interrupted"),
            finish_response_with_content("second", "second reply"),
        ],
        Duration::from_secs(5),
    )
    .await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let (fixture, task) = fixture_with(
        provider,
        "first task",
        AgentTaskMode::Build,
        Vec::new(),
        |_| {},
    )
    .await;

    // Wait until the loop is parked on the first model request, then send a
    // follow-up while that request is still in flight.
    timeout(Duration::from_secs(5), async {
        loop {
            if !requests.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("first request");
    fixture.handle.append_user_turn("follow up".to_owned(), 1);
    fixture
        .handle
        .enqueue_prompt(AgentPrompt::text("follow up"));

    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");
    let requests = requests.lock().unwrap();
    let second = requests
        .get(1)
        .expect("the interrupted turn must be retried with the new prompt");
    assert!(
        second.contains("follow up"),
        "the new prompt must reach the next request: {second}"
    );
    assert!(
        !fixture
            .handle
            .history()
            .iter()
            .any(|turn| turn.text == "interrupted"),
        "the in-flight turn must be dropped rather than finishing first"
    );
}

#[tokio::test]
async fn set_mode_accepts_any_live_or_finished_state_and_rejects_ended_runs() {
    let responses = vec![finish_response("ready")];
    let (fixture, task) = setup(
        responses,
        "do work",
        AgentTaskMode::Build,
        AgentLimits::default(),
    )
    .await;
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Done { .. }), "{state:?}");

    let manager = AgentManager::new(fixture._sessions.path().to_path_buf());
    manager.restore().expect("restore");
    let job = manager
        .set_mode("job", AgentTaskMode::Plan)
        .expect("switch to plan");
    assert_eq!(job.mode, AgentTaskMode::Plan);
    let job = manager
        .set_mode("job", AgentTaskMode::Ask)
        .expect("switch to ask");
    assert_eq!(job.mode, AgentTaskMode::Ask);
    let job = manager
        .set_mode("job", AgentTaskMode::Build)
        .expect("switch back to build");
    assert_eq!(job.mode, AgentTaskMode::Build);

    let restore = AgentManager::new(fixture._sessions.path().to_path_buf());
    restore.restore().expect("restore");
    assert_eq!(
        restore.status("job").expect("restored").mode,
        AgentTaskMode::Build
    );

    manager.cancel("job");
    let error = manager
        .set_mode("job", AgentTaskMode::Plan)
        .expect_err("cancelled runs cannot switch");
    assert!(matches!(error, BackendError::InvalidInput(_)), "{error:?}");
    let error = manager
        .set_mode("missing", AgentTaskMode::Plan)
        .expect_err("unknown jobs are rejected");
    assert!(matches!(error, BackendError::InvalidInput(_)), "{error:?}");
}

#[tokio::test]
async fn pause_reports_paused_while_waiting_for_an_answer() {
    let responses = vec![
        tool_response(vec![(
            "ask_user",
            json!({
                "question": "which option?",
                "options": [{ "label": "a" }, { "label": "b" }]
            }),
        )]),
        finish_response("answered"),
    ];
    let (fixture, task) = setup_ask_user(responses, "ambiguous task", AgentTaskMode::Build).await;

    timeout(Duration::from_secs(5), async {
        loop {
            if matches!(
                fixture.handle.status().state,
                AgentJobState::AwaitingInput { .. }
            ) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("waiting for question");

    // A pause must be visible on the very next status poll instead of leaving
    // the job parked in AwaitingInput.
    assert!(fixture.handle.pause());
    let status = fixture.handle.status();
    match status.state {
        AgentJobState::Paused { ref reason, .. } => assert_eq!(reason, "paused by user"),
        other => panic!("expected Paused right after pause(), got {other:?}"),
    }
    assert!(status.resumable, "a paused job must stay resumable");
    assert!(fixture.handle.checkpoint().is_some());

    // Pausing twice is a no-op, and the loop winds down as paused rather than
    // cancelled.
    assert!(!fixture.handle.pause());
    let state = wait_done(task).await;
    assert!(matches!(state, AgentJobState::Paused { .. }), "{state:?}");
}

/// A live session resolves every conflicted file of an interrupted
/// cherry-pick in the repository's own checkout and continues the operation.
/// It must not leave a snapshot commit behind, must be refused `finish` while
/// the cherry-pick is still in progress, and must not be discarded.
#[tokio::test]
async fn a_live_session_resolves_every_conflicted_file_and_continues_the_cherry_pick() {
    let repo = tempfile::tempdir().expect("repo");
    git(repo.path(), &["init", "-q"]).await;
    git(repo.path(), &["config", "user.email", "test@example.com"]).await;
    git(repo.path(), &["config", "user.name", "Test"]).await;
    fs::write(repo.path().join("a.txt"), "base a\n").expect("a");
    fs::write(repo.path().join("b.txt"), "base b\n").expect("b");
    git(repo.path(), &["add", "-A"]).await;
    git(repo.path(), &["commit", "-qm", "init"]).await;

    // A feature commit that touches both files.
    git(repo.path(), &["checkout", "-q", "-b", "feature"]).await;
    fs::write(repo.path().join("a.txt"), "feature a\n").expect("feature a");
    fs::write(repo.path().join("b.txt"), "feature b\n").expect("feature b");
    git(repo.path(), &["add", "-A"]).await;
    git(repo.path(), &["commit", "-qm", "feature"]).await;
    let picked = git_out(repo.path(), &["rev-parse", "feature"]).await;

    // A main-line commit that conflicts with both files.
    git(repo.path(), &["checkout", "-q", "-"]).await;
    fs::write(repo.path().join("a.txt"), "main a\n").expect("main a");
    fs::write(repo.path().join("b.txt"), "main b\n").expect("main b");
    git(repo.path(), &["add", "-A"]).await;
    git(repo.path(), &["commit", "-qm", "main"]).await;

    let cancel = CancellationToken::new();
    let conflict = crate::exec::run_git(repo.path(), &["cherry-pick".to_owned(), picked], &cancel)
        .await
        .expect("cherry-pick");
    assert!(!conflict.status.success(), "cherry-pick must conflict");

    let workspace = AgentWorkspace::live(repo.path(), "HEAD", "live");
    assert_eq!(
        workspace.conflicted_paths().await.expect("conflicts"),
        vec!["a.txt".to_owned(), "b.txt".to_owned()]
    );

    let responses = vec![
        // Premature finish and commit must be refused while the pick is open.
        tool_response(vec![
            ("finish", json!({ "summary": "premature" })),
            ("scratch_commit", json!({ "message": "premature" })),
        ]),
        tool_response(vec![
            (
                "write_file",
                json!({ "path": "a.txt", "content": "merged a\n" }),
            ),
            (
                "write_file",
                json!({ "path": "b.txt", "content": "merged b\n" }),
            ),
        ]),
        // `continue_operation` stages both unmerged files for the session.
        tool_response(vec![("continue_operation", json!({}))]),
        finish_response("resolved both files"),
    ];
    let base_url = scripted_server(responses).await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let sessions = tempfile::tempdir().expect("sessions");
    let config = AgentRunConfig {
        job_id: "live".to_owned(),
        repo: repo.path().to_path_buf(),
        base_ref: "HEAD".to_owned(),
        base_ref_spec: None,
        mode: AgentTaskMode::Build,
        task: conflict_fix_task(
            git_centola_types::OperationKind::CherryPick,
            &["a.txt".to_owned(), "b.txt".to_owned()],
        ),
        images: Vec::new(),
        worktree_root: None,
        dockerfile: String::new(),
        network_allowed: false,
        use_docker: false,
        live: true,
        main_worktree: true,
        conflict_fix: true,
        runtime: SandboxRuntime::Docker,
        memory_mb: 4096,
        cpus: 2,
        tmpfs_mb: 512,
        gpu: false,
        docker_in_docker: false,
        vnc_enabled: false,
        exec_timeout_ms: 5_000,
        tool_result_chars: 4096,
        test_command: None,
        question_timeout_ms: 0,
        context_budget_percent: 50,
        include_instructions: true,
        provider_id: None,
        model: None,
        merge_on_finish: false,
        limits: AgentLimits::default(),
    };
    let manager = AgentManager::new(sessions.path().to_path_buf());
    let job = manager
        .start(config, provider, String::new(), FunctionPlugins::default())
        .await
        .expect("start live session");
    let finished = timeout(Duration::from_secs(10), async {
        loop {
            let job = manager.status(&job.id).expect("job");
            if matches!(
                job.state,
                AgentJobState::Done { .. } | AgentJobState::Failed { .. }
            ) {
                break job;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("conflict fix timed out");
    assert!(
        matches!(finished.state, AgentJobState::Done { .. }),
        "{finished:?}"
    );
    assert!(finished.live && finished.main_worktree);

    // Both files resolved, the cherry-pick landed as the feature commit, and
    // the worktree is clean: the session did not snapshot-commit the fix.
    assert_eq!(
        fs::read_to_string(repo.path().join("a.txt")).expect("a"),
        "merged a\n"
    );
    assert_eq!(
        fs::read_to_string(repo.path().join("b.txt")).expect("b"),
        "merged b\n"
    );
    assert!(
        workspace
            .operation_in_progress()
            .await
            .expect("op")
            .is_none()
    );
    assert!(
        workspace
            .conflicted_paths()
            .await
            .expect("conflicts")
            .is_empty()
    );
    assert_eq!(
        git_out(repo.path(), &["log", "-1", "--format=%s"]).await,
        "feature"
    );
    let porcelain = git_out(repo.path(), &["status", "--porcelain"]).await;
    assert!(porcelain.is_empty(), "worktree must be clean: {porcelain}");

    let trace = finished.trace;
    assert!(trace.iter().any(|step| {
        step.tool == "finish"
            && manager
                .trace(&job.id, step.index as usize)
                .is_some_and(|full| full.result.contains("cherry-pick is still in progress"))
    }));
    assert!(trace.iter().any(|step| {
        step.tool == "scratch_commit"
            && manager
                .trace(&job.id, step.index as usize)
                .is_some_and(|full| {
                    full.result
                        .contains("scratch_commit is unavailable in the main worktree")
                })
    }));

    // Discarding the live session must leave the user's checkout intact.
    manager.discard(&job.id).await.expect("discard");
    assert!(repo.path().join("a.txt").is_file());
}

/// An opt-in main-worktree session writes in the repository checkout, refuses
/// `scratch_commit`, leaves edits uncommitted on finish, and is never rebased,
/// merged, or discarded.
#[tokio::test]
async fn a_main_worktree_session_writes_in_the_checkout_without_scratch_commit() {
    let repo = tempfile::tempdir().expect("repo");
    git(repo.path(), &["init", "-q"]).await;
    git(repo.path(), &["config", "user.email", "test@example.com"]).await;
    git(repo.path(), &["config", "user.name", "Test"]).await;
    fs::write(repo.path().join("tracked.txt"), "tracked\n").expect("fixture");
    git(repo.path(), &["add", "-A"]).await;
    git(repo.path(), &["commit", "-qm", "init"]).await;
    let initial = git_out(repo.path(), &["rev-parse", "HEAD"]).await;

    let responses = vec![
        tool_response(vec![(
            "write_file",
            json!({ "path": "first.txt", "content": "first\n" }),
        )]),
        tool_response(vec![("scratch_commit", json!({ "message": "main one" }))]),
        tool_response(vec![(
            "write_file",
            json!({ "path": "second.txt", "content": "second\n" }),
        )]),
        finish_response("done in main"),
    ];
    let base_url = scripted_server(responses).await;
    let provider = StoredProvider {
        base_url,
        model: "test".to_owned(),
        context_window: 65_536,
        max_tokens: 1024,
        tool_result_chars: 4096,
        ..StoredProvider::default()
    };
    let sessions = tempfile::tempdir().expect("sessions");
    let config = AgentRunConfig {
        job_id: "main".to_owned(),
        repo: repo.path().to_path_buf(),
        base_ref: "HEAD".to_owned(),
        base_ref_spec: None,
        mode: AgentTaskMode::Build,
        task: "write files".to_owned(),
        images: Vec::new(),
        worktree_root: None,
        dockerfile: String::new(),
        network_allowed: false,
        use_docker: false,
        live: true,
        main_worktree: true,
        conflict_fix: false,
        runtime: SandboxRuntime::Docker,
        memory_mb: 4096,
        cpus: 2,
        tmpfs_mb: 512,
        gpu: false,
        docker_in_docker: false,
        vnc_enabled: false,
        exec_timeout_ms: 5_000,
        tool_result_chars: 4096,
        test_command: None,
        question_timeout_ms: 0,
        context_budget_percent: 50,
        include_instructions: true,
        provider_id: None,
        model: None,
        merge_on_finish: true,
        limits: AgentLimits::default(),
    };
    let manager = AgentManager::new(sessions.path().to_path_buf());
    let job = manager
        .start(config, provider, String::new(), FunctionPlugins::default())
        .await
        .expect("start main-worktree session");
    assert!(job.live);
    assert!(job.main_worktree);
    assert!(!job.merge_on_finish, "main worktree sessions never merge");

    let finished = timeout(Duration::from_secs(10), async {
        loop {
            let job = manager.status(&job.id).expect("job");
            if matches!(
                job.state,
                AgentJobState::Done { .. } | AgentJobState::Failed { .. }
            ) {
                break job;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("main-worktree session timed out");
    assert!(
        matches!(finished.state, AgentJobState::Done { .. }),
        "{finished:?}"
    );
    assert!(finished.live);
    assert!(finished.main_worktree);

    assert_eq!(
        fs::read_to_string(repo.path().join("first.txt")).expect("first"),
        "first\n"
    );
    assert_eq!(
        git_out(repo.path(), &["rev-parse", "HEAD"]).await,
        initial,
        "scratch_commit must not commit in the main worktree"
    );
    assert!(finished.trace.iter().any(|step| {
        step.tool == "scratch_commit"
            && manager
                .trace(&job.id, step.index as usize)
                .is_some_and(|full| {
                    full.result
                        .contains("scratch_commit is unavailable in the main worktree")
                })
    }));
    // Edits stay in the checkout as uncommitted changes rather than becoming
    // an automatic snapshot commit.
    assert_eq!(
        fs::read_to_string(repo.path().join("second.txt")).expect("second"),
        "second\n"
    );
    let porcelain = git_out(repo.path(), &["status", "--porcelain"]).await;
    assert!(porcelain.contains("first.txt"), "{porcelain}");
    assert!(porcelain.contains("second.txt"), "{porcelain}");
    let diff = manager.diff(&job.id).await.expect("diff");
    assert!(diff.contains("first.txt"), "{diff}");
    assert!(diff.contains("second.txt"), "{diff}");

    assert!(
        manager.set_merge_on_finish(&job.id, true).is_err(),
        "a live session must not merge its work"
    );
    assert!(
        manager
            .rebase_onto_head(&job.id, &CancellationToken::new())
            .await
            .is_err()
    );

    manager.discard(&job.id).await.expect("discard");
    assert!(repo.path().join("first.txt").is_file());
    assert!(repo.path().join("second.txt").is_file());
}

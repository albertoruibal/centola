use super::*;
use crate::agent::plugins::FunctionPlugins;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::{Duration, timeout};

fn tool_call_response(calls: Vec<(&str, Value)>) -> Value {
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
                .unwrap_or_else(|| json!({}))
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

async fn git(repo: &Path, args: &[&str]) {
    let cancel = CancellationToken::new();
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    crate::exec::run_git_checked(repo, &args, &cancel)
        .await
        .expect("git command");
}

#[tokio::test]
async fn runs_a_read_only_audit_and_exports_findings() {
    let repo = tempfile::tempdir().expect("repo");
    git(repo.path(), &["init", "-q"]).await;
    git(repo.path(), &["config", "user.email", "test@example.com"]).await;
    git(repo.path(), &["config", "user.name", "Test"]).await;
    std::fs::write(
        repo.path().join("app.py"),
        "def login(user):\n    query = 'SELECT * FROM users WHERE name=' + user\n",
    )
    .expect("fixture");
    git(repo.path(), &["add", "-A"]).await;
    git(repo.path(), &["commit", "-qm", "init"]).await;
    let head = crate::exec::run_git_checked(
        repo.path(),
        &[
            "rev-parse".to_owned(),
            "--verify".to_owned(),
            "HEAD^{commit}".to_owned(),
        ],
        &CancellationToken::new(),
    )
    .await
    .expect("rev-parse")
    .stdout
    .trim()
    .to_owned();

    let base_url = scripted_server(vec![tool_call_response(vec![
        (
            "report_finding",
            json!({
                "title": "SQL injection in login",
                "severity": "high",
                "category": "injection",
                "cwe": "CWE-89",
                "filePath": "app.py",
                "lineStart": 2,
                "evidence": "query = 'SELECT * FROM users WHERE name=' + user",
                "impact": "An attacker can read or modify database rows.",
                "remediation": "Use parameterized queries.",
                "confidence": "high"
            }),
        ),
        ("finish_batch", json!({})),
    ])])
    .await;
    let provider = StoredProvider {
        id: "p1".to_owned(),
        base_url: format!("{base_url}/v1"),
        model: "test-model".to_owned(),
        context_window: 8192,
        max_tokens: 512,
        tool_result_chars: 2048,
        ..StoredProvider::default()
    };
    let sessions = tempfile::tempdir().expect("sessions");
    let worktrees = tempfile::tempdir().expect("worktrees");
    let manager = AuditManager::new(sessions.path().to_path_buf());
    let mut sandbox =
        crate::agent::engine::RunSandboxConfig::disabled(Some(worktrees.path().to_path_buf()));
    sandbox.enabled = false;
    let job = manager
        .start(
            repo.path().to_path_buf(),
            AuditScope::Repository {
                rev: "HEAD".to_owned(),
            },
            AuditTarget {
                head_sha: head,
                changes: None,
            },
            &provider,
            "",
            None,
            sandbox,
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start audit");

    let job = timeout(Duration::from_secs(10), async {
        loop {
            let status = manager.status(&job.id).expect("status");
            if matches!(status.state, AuditJobState::Done | AuditJobState::Error) {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("audit timed out");
    assert_eq!(job.state, AuditJobState::Done, "{:?}", job.error);
    assert_eq!(job.findings.len(), 1);
    let finding = &job.findings[0];
    assert_eq!(finding.severity, AuditSeverity::High);
    assert_eq!(finding.file_path, "app.py");
    assert_eq!(finding.line_start, Some(2));
    assert_eq!(finding.cwe.as_deref(), Some("CWE-89"));

    let markdown = manager
        .export_report(&job.id, AuditReportFormat::Markdown)
        .expect("markdown");
    assert!(markdown.contains("SQL injection in login"));
    assert!(markdown.contains("app.py:2"));
    let sarif = manager
        .export_report(&job.id, AuditReportFormat::Sarif)
        .expect("sarif");
    assert!(sarif.contains("\"version\": \"2.1.0\""));
    assert!(sarif.contains("CWE-89"));
    let json = manager
        .export_report(&job.id, AuditReportFormat::Json)
        .expect("json");
    assert!(json.contains("\"fingerprint\""));
}

#[test]
fn rejects_invalid_finding_locations() {
    let repo = tempfile::tempdir().expect("repo");
    let root = repo.path().join("repo");
    std::fs::create_dir_all(&root).expect("repo dir");
    let workspace = AgentWorkspace {
        root: root.clone(),
        repo: root,
        base_ref: "HEAD".to_owned(),
        branch: "centola/audit-test".to_owned(),
        run_id: "test".to_owned(),
    };
    std::fs::write(workspace.root.join("a.txt"), "one\n").expect("write");
    let base = json!({
        "title": "Issue",
        "severity": "high",
        "category": "injection",
        "filePath": "a.txt",
        "evidence": "x",
        "impact": "y",
        "remediation": "z"
    });
    assert!(finding_from_tool(&workspace, None, &base).is_ok());
    let mut missing = base.clone();
    missing["filePath"] = json!("missing.txt");
    assert!(finding_from_tool(&workspace, None, &missing).is_err());
    let mut out_of_range = base.clone();
    out_of_range["lineStart"] = json!(99);
    assert!(finding_from_tool(&workspace, None, &out_of_range).is_err());
    let mut traversal = base;
    traversal["filePath"] = json!("../escape.txt");
    assert!(finding_from_tool(&workspace, None, &traversal).is_err());
}

#[test]
fn restores_interrupted_audit_sessions_as_paused() {
    let sessions = tempfile::tempdir().expect("sessions");
    let repo = tempfile::tempdir().expect("repo");
    let session = StoredAuditSession {
        id: "aud1".to_owned(),
        repo_path: repo.path().to_path_buf(),
        created_at: 1,
        updated_at: 2,
        scope: AuditScope::default(),
        head_sha: "abc".to_owned(),
        changes: None,
        rule: AuditRule::default(),
        provider_id: Some("p1".to_owned()),
        model: None,
        batches: vec![vec![]],
        batch_index: 0,
        checkpoint: None,
        worktree: None,
        sandbox: None,
        job: AuditJob {
            id: "aud1".to_owned(),
            instructions: String::new(),
            scope: AuditScope::default(),
            state: AuditJobState::Running,
            batch_index: 1,
            batch_total: 1,
            batch_step: 0,
            trace: Vec::new(),
            prompts: Vec::new(),
            findings: Vec::new(),
            llm_duration_ms: 0,
            error: None,
            stalled_batch: None,
        },
    };
    let stored = to_stored_session(&session).expect("stored");
    write(sessions.path(), &stored).expect("write");
    crate::agent::sessions::mark_interrupted(sessions.path());
    let manager = AuditManager::new(sessions.path().to_path_buf());
    manager.restore().expect("restore");
    let job = manager.status("aud1").expect("status");
    assert_eq!(job.state, AuditJobState::Paused);
}

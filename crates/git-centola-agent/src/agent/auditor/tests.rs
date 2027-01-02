use super::*;
use crate::agent::plugins::FunctionPlugins;
use crate::agent::tools::estimate_tokens;
use git_centola_types::{DiffRefs, ForgeKind, ReviewFile, ReviewRequest};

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

async fn scripted_status_server(responses: Vec<(u16, String)>) -> String {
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
            let (status, body) = responses
                .get(index)
                .cloned()
                .unwrap_or_else(|| (200, finish_response()));
            index += 1;
            let reason = if status == 200 { "OK" } else { "Bad Request" };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    format!("http://{address}")
}

fn finish_response() -> String {
    tool_call_response(vec![("finish_batch", json!({}))]).to_string()
}

fn review_file(path: &str, diff: String) -> ReviewFile {
    ReviewFile {
        old_path: path.to_owned(),
        new_path: path.to_owned(),
        new_file: false,
        deleted_file: false,
        renamed_file: false,
        diff,
        binary: None,
        is_submodule: None,
    }
}

fn review_changes(files: Vec<ReviewFile>) -> ReviewChanges {
    ReviewChanges {
        forge: ForgeKind::GitLab,
        mr: ReviewRequest {
            iid: 1,
            title: "Audit fixture".to_owned(),
            author: "Ada".to_owned(),
            source_branch: "feature".to_owned(),
            target_branch: "main".to_owned(),
            state: "opened".to_owned(),
            web_url: String::new(),
            updated_at: String::new(),
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        },
        files,
        diff_refs: DiffRefs {
            base_sha: "base".to_owned(),
            head_sha: "head".to_owned(),
            start_sha: String::new(),
        },
        commit: None,
        compare: None,
    }
}

fn session_with(
    repo: &Path,
    changes: Option<ReviewChanges>,
    batches: Vec<Vec<String>>,
) -> StoredAuditSession {
    StoredAuditSession {
        id: "aud1".to_owned(),
        repo_path: repo.to_path_buf(),
        created_at: 1,
        updated_at: 2,
        scope: AuditScope::default(),
        head_sha: "abc".to_owned(),
        changes,
        rule: AuditRule::default(),
        provider_id: Some("p1".to_owned()),
        model: None,
        budget: 4096,
        token_drift: 1.0,
        batches,
        batch_index: 0,
        checkpoint: None,
        worktree: None,
        sandbox: None,
        trace: Vec::new(),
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
            context_usage: None,
        },
    }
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
        budget: 4096,
        token_drift: 1.0,
        batches: vec![vec![]],
        batch_index: 0,
        checkpoint: None,
        worktree: None,
        sandbox: None,
        trace: Vec::new(),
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
            context_usage: None,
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

#[test]
fn fits_audit_prompt_diffs_to_small_budget() {
    let repo = tempfile::tempdir().expect("repo");
    let changes = review_changes(vec![review_file("a.txt", "x".repeat(40_000))]);
    let session = session_with(repo.path(), Some(changes), vec![vec!["a.txt".to_owned()]]);
    let files = vec!["a.txt".to_owned()];
    let budget = 1500;
    let prompt = super::run::fit_system_prompt(&session, &files, 1, 1, budget);
    assert!(prompt.contains("a.txt"));
    assert!(prompt.contains("diff truncated"));
    assert!(
        estimate_tokens(&prompt) <= budget,
        "prompt {} tokens exceeds {budget}",
        estimate_tokens(&prompt)
    );

    let full = super::run::fit_system_prompt(&session, &files, 1, 1, 100_000);
    assert!(full.contains(&"x".repeat(20_000)));
}

#[tokio::test]
async fn audit_batches_follow_the_model_budget_and_setting() {
    let repo = tempfile::tempdir().expect("repo");
    let workspace = AgentWorkspace {
        root: repo.path().to_path_buf(),
        repo: repo.path().to_path_buf(),
        base_ref: "HEAD".to_owned(),
        branch: "centola/audit-test".to_owned(),
        run_id: "test".to_owned(),
    };
    let changes = review_changes(vec![
        review_file("a.txt", "x".repeat(2_000)),
        review_file("b.txt", "y".repeat(2_000)),
        review_file("c.txt", "z".repeat(2_000)),
    ]);
    let cancel = CancellationToken::new();
    let split = super::manager::build_batches(&workspace, Some(&changes), &[], &cancel, 500, true)
        .await
        .expect("batches");
    assert_eq!(split.len(), 3);
    assert!(split.iter().all(|batch| batch.len() == 1));

    let together =
        super::manager::build_batches(&workspace, Some(&changes), &[], &cancel, 500, false)
            .await
            .expect("single batch");
    assert_eq!(together.len(), 1);
    assert_eq!(together[0].len(), 3);

    let excluded = super::manager::build_batches(
        &workspace,
        Some(&changes),
        &["b.txt".to_owned()],
        &cancel,
        500,
        false,
    )
    .await
    .expect("filtered batch");
    assert_eq!(excluded.len(), 1);
    assert_eq!(excluded[0], vec!["a.txt".to_owned(), "c.txt".to_owned()]);
}

#[test]
fn old_audit_sessions_default_the_new_budget_fields() {
    let repo = tempfile::tempdir().expect("repo");
    let session = session_with(repo.path(), None, vec![vec![]]);
    let mut value = serde_json::to_value(&session).expect("json");
    let object = value.as_object_mut().expect("object");
    object.remove("budget");
    object.remove("tokenDrift");
    let parsed: StoredAuditSession = serde_json::from_value(value).expect("defaults");
    assert_eq!(parsed.budget, 4096);
    assert_eq!(parsed.token_drift, 1.0);
}

#[tokio::test]
async fn audit_retries_after_context_overflow() {
    let repo = tempfile::tempdir().expect("repo");
    git(repo.path(), &["init", "-q"]).await;
    git(repo.path(), &["config", "user.email", "test@example.com"]).await;
    git(repo.path(), &["config", "user.name", "Test"]).await;
    std::fs::write(repo.path().join("app.py"), "print('ok')\n").expect("fixture");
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

    let overflow = json!({
        "error": {
            "code": 400,
            "message": "request (9000 tokens) exceeds the available context size (8192 tokens), try increasing it",
            "type": "exceed_context_size_error",
            "n_prompt_tokens": 9000,
            "n_ctx": 8192
        }
    })
    .to_string();
    let base_url = scripted_status_server(vec![(400, overflow), (200, finish_response())]).await;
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
    let exported = manager.export(&job.id).expect("export");
    assert!(
        exported.token_drift > 1.0,
        "overflow should raise token drift, got {}",
        exported.token_drift
    );
}

#[tokio::test]
async fn resumes_an_audit_from_a_logged_step() {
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

    let base_url = scripted_server(vec![
        tool_call_response(vec![
            (
                "report_finding",
                json!({
                    "title": "SQL injection in login",
                    "severity": "high",
                    "category": "injection",
                    "filePath": "app.py",
                    "lineStart": 2,
                    "evidence": "query = 'SELECT * FROM users WHERE name=' + user",
                    "impact": "An attacker can read or modify database rows.",
                    "remediation": "Use parameterized queries.",
                    "confidence": "high"
                }),
            ),
            ("finish_batch", json!({})),
        ]),
        tool_call_response(vec![("finish_batch", json!({}))]),
    ])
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
    let resume_sandbox = sandbox.clone();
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
    let id = job.id.clone();
    let done = timeout(Duration::from_secs(10), async {
        loop {
            let status = manager.status(&id).expect("status");
            if matches!(status.state, AuditJobState::Done | AuditJobState::Error) {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("audit timed out");
    assert_eq!(done.state, AuditJobState::Done, "{:?}", done.error);
    assert_eq!(done.findings.len(), 1);
    assert!(!done.prompts.is_empty());

    let resumed = manager
        .resume_at_step(
            repo.path(),
            &id,
            0,
            &provider,
            "",
            resume_sandbox,
            FunctionPlugins::default(),
        )
        .await
        .expect("resume audit from step");
    assert_eq!(resumed.state, AuditJobState::Running);
    let done = timeout(Duration::from_secs(10), async {
        loop {
            let status = manager.status(&id).expect("status");
            if matches!(status.state, AuditJobState::Done | AuditJobState::Error) {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("resumed audit timed out");
    assert_eq!(done.state, AuditJobState::Done, "{:?}", done.error);
    assert_eq!(done.findings.len(), 1, "findings survive a step resume");
    assert!(done.prompts.iter().any(|prompt| prompt.step == 1));
}

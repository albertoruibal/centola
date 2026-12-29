use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use git_centola_core::Settings;
use git_centola_types::{
    ActivitySnapshot, AgentJob, AgentTurn, Command, CommandResult, Event, RepoId, RepoInfo,
};
use git_centola_web::{CommandBridge, WebBindConfig, WebNotice, WebServer};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_rustls::TlsConnector;

/// One shared certificate directory for every test server, like the desktop app
/// keeps a single identity across restarts.
fn cert_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("centola-web-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("cert dir");
        dir
    })
}

fn connector() -> TlsConnector {
    static CONNECTOR: OnceLock<TlsConnector> = OnceLock::new();
    CONNECTOR
        .get_or_init(|| {
            let mut roots = RootCertStore::empty();
            let ca = std::fs::read(cert_dir().join("web-ca.der")).expect("CA certificate");
            roots
                .add(rustls::pki_types::CertificateDer::from(ca))
                .expect("trust the generated CA");
            let config = ClientConfig::builder()
                .with_root_certificates(roots)
                .with_no_client_auth();
            TlsConnector::from(Arc::new(config))
        })
        .clone()
}

async fn tls_stream(addr: std::net::SocketAddr) -> tokio_rustls::client::TlsStream<TcpStream> {
    let stream = TcpStream::connect(addr).await.expect("connect");
    let name = ServerName::try_from("localhost").expect("server name");
    connector()
        .connect(name, stream)
        .await
        .expect("TLS handshake")
}

async fn raw_request(
    addr: std::net::SocketAddr,
    method: &str,
    target: &str,
    host: &str,
    extra_headers: &[(&str, &str)],
    body: Option<&str>,
) -> (u16, String, String) {
    let mut stream = tls_stream(addr).await;
    let body = body.unwrap_or("");
    let mut request =
        format!("{method} {target} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (name, value) in extra_headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    if !body.is_empty() {
        request.push_str("Content-Type: application/json\r\n");
        request.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    request.push_str("\r\n");
    request.push_str(body);
    stream.write_all(request.as_bytes()).await.expect("write");
    let mut response = Vec::new();
    // The server closes the TLS session without a close_notify, so read until
    // the response ends instead of requiring a clean TLS EOF.
    loop {
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk).await {
            Ok(0) => break,
            Ok(read) => response.extend_from_slice(&chunk[..read]),
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&response).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    (status, head.to_owned(), body.to_owned())
}

/// Attempt an HTTP/1.1 plaintext request, bypassing TLS.
async fn plain_http_request(addr: std::net::SocketAddr) -> String {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .expect("write");
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response).await;
    String::from_utf8_lossy(&response).into_owned()
}

fn sample_job(id: &str) -> AgentJob {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "title": "Fix the bug",
        "mode": "build",
        "state": "running",
        "resumable": true,
        "diffBytes": 0,
        "diffPreview": ""
    }))
    .expect("sample job")
}

async fn fake_bridge() -> (CommandBridge, tokio::task::JoinHandle<()>) {
    let (tx, mut rx) = mpsc::channel(32);
    let bridge = CommandBridge::new(tx);
    let responder = bridge.clone();
    let handle = tokio::spawn(async move {
        while let Some(envelope) = rx.recv().await {
            let result = match envelope.command {
                Command::GetSettings => CommandResult::SettingsLoaded {
                    settings: Settings::default().public(),
                },
                Command::ListRepos => CommandResult::RepoList {
                    repos: vec![RepoInfo {
                        id: RepoId(1),
                        path: "/repo".into(),
                        git_dir: "/repo/.git".into(),
                        name: "repo".to_owned(),
                    }],
                },
                Command::ListAgentSessions { .. } => CommandResult::AgentSessions {
                    sessions: vec![sample_job("agent-1")],
                },
                Command::StartAgentJob { .. } => CommandResult::AgentStarted {
                    job: sample_job("agent-new"),
                },
                Command::AgentStatus { job_id, .. } => CommandResult::AgentStatus {
                    job: sample_job(&job_id),
                },
                Command::AgentHistory { job_id, .. } => CommandResult::AgentHistory {
                    job_id,
                    turns: vec![AgentTurn {
                        role: git_centola_types::AgentTurnRole::User,
                        text: "hello".to_owned(),
                        step: 0,
                        at: 0,
                        images: Vec::new(),
                    }],
                },
                Command::SendAgentPrompt { .. } => CommandResult::AgentPromptQueued {
                    job: sample_job("agent-1"),
                },
                Command::SetAgentMode { job_id, .. } => CommandResult::AgentStatus {
                    job: sample_job(&job_id),
                },
                Command::SetAgentMergeOnFinish { job_id, .. } => CommandResult::AgentStatus {
                    job: sample_job(&job_id),
                },
                Command::PauseAgent { .. } => CommandResult::AgentPaused { paused: true },
                Command::ResumeAgent { job_id, .. } => CommandResult::AgentResumed {
                    job: sample_job(&job_id),
                },
                Command::CancelAgent { .. } => CommandResult::AgentCancelled { cancelled: true },
                Command::DiscardAgent { .. } => CommandResult::AgentDiscarded { discarded: true },
                Command::MergeAgentResult { .. } => CommandResult::AgentMerged { merged: true },
                Command::RebaseAndMergeAgent { .. } => CommandResult::AgentMerged { merged: true },
                Command::RebaseAgentWorktree { job_id, .. } => CommandResult::AgentRebased {
                    job: sample_job(&job_id),
                },
                Command::ContinueAgentRebase { job_id, .. } => {
                    CommandResult::AgentRebaseFixStarted {
                        job: sample_job(&job_id),
                    }
                }
                _ => CommandResult::Activity {
                    activity: ActivitySnapshot::default(),
                },
            };
            responder.publish(&Event::CommandCompleted {
                request_id: envelope.request_id,
                result,
            });
        }
    });
    (bridge, handle)
}

async fn start_server() -> (
    WebServer,
    std::net::SocketAddr,
    String,
    mpsc::UnboundedReceiver<WebNotice>,
) {
    let (bridge, _responder) = fake_bridge().await;
    let (notices_tx, notices_rx) = mpsc::unbounded_channel();
    let token = git_centola_web::generate_token().expect("token");
    let server = WebServer::start(
        WebBindConfig {
            bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 0,
        },
        token,
        bridge,
        Some(notices_tx),
        cert_dir(),
    )
    .await
    .expect("server starts");
    let addr = server.local_addr();
    let token = server.token().to_owned();
    (server, addr, token, notices_rx)
}

#[tokio::test]
async fn server_requires_a_non_empty_access_token() {
    let (bridge, _responder) = fake_bridge().await;
    let error = WebServer::start(
        WebBindConfig {
            bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 0,
        },
        "   ".to_owned(),
        bridge,
        None,
        cert_dir(),
    )
    .await
    .err()
    .expect("empty token is rejected");
    assert!(error.to_string().contains("access token"), "{error}");
}

#[tokio::test]
async fn a_persisted_token_is_kept_across_restarts() {
    let (bridge, _responder) = fake_bridge().await;
    let stored = "persisted-token".to_owned();
    let config = WebBindConfig {
        bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: 0,
    };
    let first = WebServer::start(config, stored.clone(), bridge.clone(), None, cert_dir())
        .await
        .expect("first server starts");
    assert_eq!(first.token(), stored);
    assert!(
        first.url().starts_with("https://127.0.0.1:"),
        "{}",
        first.url()
    );
    assert!(first.url().ends_with("?token=persisted-token"));
    // A graceful restart on the same address keeps the stored token.
    let config = WebBindConfig {
        bind_ip: first.config().bind_ip,
        port: first.config().port,
    };
    let mut first = first;
    first.shutdown();
    tokio::time::sleep(Duration::from_millis(50)).await;

    // A restart reuses the stored token instead of generating a new one.
    let (bridge, _responder) = fake_bridge().await;
    let second = WebServer::start(config, stored.clone(), bridge, None, cert_dir())
        .await
        .expect("second server starts");
    assert_eq!(second.token(), stored);
    let port = second.local_addr().port();
    let host = format!("127.0.0.1:{port}");
    let (status, _, _) = raw_request(
        second.local_addr(),
        "GET",
        "/api/repos",
        &host,
        &[("Authorization", &format!("Bearer {stored}"))],
        None,
    )
    .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn authentication_and_host_checks_protect_the_api() {
    let (_server, addr, token, _notices) = start_server().await;
    let port = addr.port();
    let host = format!("127.0.0.1:{port}");

    let (status, _, body) = raw_request(addr, "GET", "/", &host, &[], None).await;
    assert_eq!(status, 401);
    assert!(body.contains("Centola Coder"));
    assert!(!body.contains("changes when Centola restarts"));

    let (status, headers, body) =
        raw_request(addr, "GET", &format!("/?token={token}"), &host, &[], None).await;
    assert_eq!(status, 200);
    assert!(body.contains("Centola Coder"));
    assert!(
        headers
            .to_ascii_lowercase()
            .contains(&format!("set-cookie: centola_web={token}")),
        "{headers}"
    );

    let (status, _, _) = raw_request(addr, "GET", "/api/repos", &host, &[], None).await;
    assert_eq!(status, 401);

    let (status, _, body) = raw_request(
        addr,
        "GET",
        "/api/repos",
        &host,
        &[("Authorization", &format!("Bearer {token}"))],
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("repo_list"));

    let (status, _, _) = raw_request(
        addr,
        "GET",
        "/api/repos",
        &format!("evil.example:{port}"),
        &[("Authorization", &format!("Bearer {token}"))],
        None,
    )
    .await;
    assert_eq!(status, 400);

    // The web interface must not open repositories; they are opened in the
    // desktop app. An invalid Origin is still rejected before routing.
    let (status, _, _) = raw_request(
        addr,
        "POST",
        "/api/repos/open",
        &host,
        &[
            ("Authorization", &format!("Bearer {token}")),
            ("Origin", "http://evil.example"),
        ],
        Some(r#"{"path":"/repo"}"#),
    )
    .await;
    assert_eq!(status, 403);

    let (status, _, _) = raw_request(
        addr,
        "POST",
        "/api/repos/open",
        &host,
        &[
            ("Authorization", &format!("Bearer {token}")),
            ("Origin", &format!("https://{host}")),
        ],
        Some(r#"{"path":"/repo"}"#),
    )
    .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn coder_routes_bridge_commands_and_notify_the_desktop_ui() {
    let (_server, addr, token, mut notices) = start_server().await;
    let host = format!("127.0.0.1:{}", addr.port());
    let auth = format!("Bearer {token}");
    let headers = [("Authorization", auth.as_str())];

    let (status, _, body) = raw_request(addr, "GET", "/api/state", &host, &headers, None).await;
    assert_eq!(status, 200);
    assert!(body.contains("\"settings\""));
    assert!(body.contains("\"port\""));

    let (status, _, body) = raw_request(
        addr,
        "POST",
        "/api/repos/1/coder/sessions",
        &host,
        &headers,
        Some(r#"{"task":"Fix it","mode":"build","mergeOnFinish":true}"#),
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("agent_started"));
    assert!(body.contains("agent-new"));
    let notice = tokio::time::timeout(Duration::from_secs(2), notices.recv())
        .await
        .expect("notice timeout")
        .expect("notice");
    assert_eq!(notice, WebNotice::CoderSessionsChanged { repo: RepoId(1) });

    let (status, _, body) = raw_request(
        addr,
        "GET",
        "/api/repos/1/coder/sessions",
        &host,
        &headers,
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("agent_sessions"));

    let (status, _, body) = raw_request(
        addr,
        "GET",
        "/api/repos/1/coder/sessions/agent-1",
        &host,
        &headers,
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("agent_status"));

    let (status, _, body) = raw_request(
        addr,
        "GET",
        "/api/repos/1/coder/sessions/agent-1/history",
        &host,
        &headers,
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("hello"));

    let (status, _, body) = raw_request(
        addr,
        "POST",
        "/api/repos/1/coder/sessions/agent-1/tab",
        &host,
        &headers,
        Some(r#"{"open":true}"#),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let notice = tokio::time::timeout(Duration::from_secs(2), notices.recv())
        .await
        .expect("tab notice timeout")
        .expect("tab notice");
    assert_eq!(
        notice,
        WebNotice::CoderSessionTab {
            repo: RepoId(1),
            job_id: "agent-1".to_owned(),
            open: true,
        }
    );

    let (status, _, _) = raw_request(
        addr,
        "POST",
        "/api/repos/1/coder/sessions/agent-1/tab",
        &host,
        &headers,
        Some(r#"{"heartbeat":true}"#),
    )
    .await;
    assert_eq!(status, 200);

    let (status, _, _) = raw_request(
        addr,
        "POST",
        "/api/repos/1/coder/sessions/agent-1/tab",
        &host,
        &headers,
        Some(r#"{"open":false}"#),
    )
    .await;
    assert_eq!(status, 200);
    let notice = tokio::time::timeout(Duration::from_secs(2), notices.recv())
        .await
        .expect("close notice timeout")
        .expect("close notice");
    assert_eq!(
        notice,
        WebNotice::CoderSessionTab {
            repo: RepoId(1),
            job_id: "agent-1".to_owned(),
            open: false,
        }
    );

    let (status, _, body) = raw_request(
        addr,
        "POST",
        "/api/repos/1/coder/sessions/agent-1/prompt",
        &host,
        &headers,
        Some(r#"{"prompt":"Keep going"}"#),
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("agent_prompt_queued"));

    let (status, _, body) = raw_request(
        addr,
        "PATCH",
        "/api/repos/1/coder/sessions/agent-1/mode",
        &host,
        &headers,
        Some(r#"{"mode":"plan"}"#),
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("agent_status"));

    let (status, _, body) = raw_request(
        addr,
        "POST",
        "/api/repos/1/coder/sessions/agent-1/pause",
        &host,
        &headers,
        Some("{}"),
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("agent_paused"));

    let (status, _, _) = raw_request(
        addr,
        "GET",
        "/api/repos/1/coder/sessions/agent-1/unknown",
        &host,
        &headers,
        None,
    )
    .await;
    assert_eq!(status, 405);
}

#[tokio::test]
async fn static_assets_are_served_and_shutdown_stops_listening() {
    let (mut server, addr, _token, _notices) = start_server().await;
    let host = format!("127.0.0.1:{}", addr.port());
    let (status, headers, body) = raw_request(addr, "GET", "/app.js", &host, &[], None).await;
    assert_eq!(status, 200);
    assert!(headers.contains("text/javascript"));
    assert!(body.contains("/api/state"));
    // Chat features: markdown rendering, inline tool calls, active-session dots.
    assert!(body.contains("renderMarkdown"));
    // The web session has no plain "Merge" action; merging goes through
    // "Rebase & merge" and the merge-on-finish toggle.
    assert!(!body.contains("add(\"Merge\""));
    // A merged session has no scratch worktree left, so the merge and rebase
    // actions are hidden once `job.merged` is set (including after a conflict
    // resolution that ended in a merge).
    assert!(body.contains("!job.merged"));
    let rebase_block = body
        .split("Rebase & merge")
        .next()
        .and_then(|before| before.rsplit("if (").next())
        .expect("rebase merge button guard");
    assert!(
        rebase_block.contains("!job.merged"),
        "the Rebase & merge button must be hidden for merged sessions: {rebase_block}"
    );
    // Composer slash commands mirror the desktop sticky mode commands.
    assert!(body.contains("parsePromptCommands"));
    assert!(body.contains("/plan"));
    assert!(body.contains("/ask"));
    assert!(body.contains("/build"));
    assert!(body.contains("MERGE_COMMAND"));
    assert!(body.contains("renderToolCalls"));
    // The todo list is titled "TO-DO" and is only rebuilt when it changes,
    // so polling message updates does not make it blink.
    assert!(body.contains("\"TO-DO\""));
    assert!(!body.contains("el(\"strong\", null, \"Todo\")"));
    assert!(body.contains("lastTodosJson"));
    assert!(body.contains("session-dot"));
    assert!(body.contains("\"turn \" + role + (userTurn ? \" right\" : \"\")"));

    let (status, _, body) = raw_request(addr, "GET", "/styles.css", &host, &[], None).await;
    assert_eq!(status, 200);
    assert!(body.contains("--bg"));
    // Mobile-first: the narrow layout is the default and the sidebar grid is a
    // min-width media query.
    assert!(body.contains("@media (min-width: 820px)"));
    assert!(body.contains(".turn.right"));
    // Tool calls stay on a single ellipsized line like the desktop conversation.
    let tool_call_rule = body
        .split(".tool-call {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("tool-call rule");
    assert!(!tool_call_rule.contains("flex-wrap: wrap"));
    assert!(tool_call_rule.contains("white-space: nowrap"));
    let tool_arg_rule = body
        .split(".tool-arg {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("tool-arg rule");
    assert!(tool_arg_rule.contains("text-overflow: ellipsis"));
    assert!(tool_arg_rule.contains("white-space: nowrap"));
    assert!(tool_arg_rule.contains("min-width: 0"));
    // A long pasted prompt must scroll inside the composer instead of growing
    // the field and pushing the Start/Send buttons out of view.
    let composer_textarea_rule = body
        .split(".composer textarea {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("composer textarea rule");
    assert!(composer_textarea_rule.contains("max-height"));
    assert!(composer_textarea_rule.contains("overflow-y: auto"));

    let (status, _, body) =
        raw_request(addr, "GET", "/", &host, &[("Authorization", "x")], None).await;
    // Unauthenticated index still renders the login page, not the app shell.
    assert_eq!(status, 401);
    assert!(!body.contains("open-repo-form"));

    let (status, _, body) =
        raw_request(addr, "GET", &format!("/?token={_token}"), &host, &[], None).await;
    assert_eq!(status, 200);
    // The composer controls sit under the text input, and repositories cannot be
    // opened from the web interface.
    assert!(body.contains("composer-options"));
    assert!(!body.contains("open-repo-form"));
    assert!(body.contains("session-active-dot"));
    // The follow-up file picker and Send live in the composer-options row with
    // the mode select, so they share one line on wide screens.
    let options_index = body.find("composer-options").expect("composer options");
    let file_index = body
        .find("id=\"follow-up-images\"")
        .expect("follow-up file input");
    assert!(
        file_index > options_index,
        "file picker must follow the options row"
    );
    let send_index = body[file_index..]
        .find("Send")
        .map(|offset| file_index + offset)
        .expect("send button");
    let form_end = body[file_index..]
        .find("</form>")
        .map(|offset| file_index + offset)
        .expect("follow-up form end");
    assert!(
        send_index < form_end,
        "Send must follow the file picker in the same row"
    );
    // Each composer explains the mode slash commands.
    assert!(body.matches("/plan").count() >= 3);
    assert!(body.contains("/ask"));
    assert!(body.contains("/build"));
    let task_index = body.find("id=\"task-input\"").expect("task input");
    let mode_index = body.find("id=\"mode-select\"").expect("mode select");
    assert!(
        mode_index > task_index,
        "mode select must follow the text input"
    );
    let follow_up = body
        .find("id=\"follow-up-input\"")
        .expect("follow-up input");
    let session_mode = body
        .find("id=\"session-mode\"")
        .expect("session mode select");
    assert!(
        session_mode > follow_up,
        "session mode select must follow the follow-up input"
    );

    server.shutdown();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(TcpStream::connect(addr).await.is_err());
}

#[tokio::test]
async fn https_serves_the_self_signed_certificate_and_rejects_plain_http() {
    let (_server, addr, token, _notices) = start_server().await;
    let host = format!("127.0.0.1:{}", addr.port());

    // The certificate is signed by the generated local CA and names the host
    // the user typed, including the machine hostname.
    let ca = std::fs::read(cert_dir().join("web-ca.der")).expect("CA certificate");
    assert!(!ca.is_empty());
    let (status, headers, body) =
        raw_request(addr, "GET", &format!("/?token={token}"), &host, &[], None).await;
    assert_eq!(status, 200, "{body}");
    assert!(
        headers
            .to_ascii_lowercase()
            .contains("set-cookie: centola_web=")
            && headers.contains("Secure"),
        "{headers}"
    );

    // A hostname from the certificate (for example `mini`) is accepted.
    let names = std::fs::read_to_string(cert_dir().join("web-names.txt")).expect("names");
    let hostname = names
        .lines()
        .filter_map(|line| line.strip_prefix("dns:"))
        .find(|name| *name != "localhost");
    if let Some(hostname) = hostname {
        let (status, _, _) = raw_request(
            addr,
            "GET",
            "/api/repos",
            &format!("{hostname}:{}", addr.port()),
            &[("Authorization", &format!("Bearer {token}"))],
            None,
        )
        .await;
        assert_eq!(status, 200, "hostname {hostname} must be accepted");
    }

    // Plain HTTP does not get a response; the listener wants TLS.
    let plain = plain_http_request(addr).await;
    assert!(
        plain.is_empty() || !plain.starts_with("HTTP/1.1 200"),
        "{plain}"
    );
}

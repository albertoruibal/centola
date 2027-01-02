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
    // Windows checkouts materialize CSS/JS/HTML with CRLF, so normalize
    // asset bodies to LF to keep the text assertions platform-independent.
    let body = body.replace("\r\n", "\n");
    (status, head.to_owned(), body)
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

fn sample_coder_summary(id: &str) -> git_centola_types::SessionSummary {
    let job = sample_job(id);
    git_centola_types::SessionSummary {
        id: job.id.clone(),
        kind: git_centola_types::SessionKind::Coder,
        title: job.title.clone(),
        state: git_centola_types::SessionState::Running,
        updated_at: 1,
        review: None,
        coder: Some(job),
        auditor: None,
    }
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
                Command::ListSavedSessions { .. } => CommandResult::SavedSessions {
                    sessions: vec![sample_coder_summary("agent-1")],
                },
                Command::DeleteSavedSession { id, .. } => {
                    CommandResult::SavedSessionDeleted { id, deleted: true }
                }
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
                Command::AgentDiff { .. } => CommandResult::AgentDiff {
                    patch: "diff --git a/foo.rs b/foo.rs\n--- a/foo.rs\n+++ b/foo.rs\n@@ -1 +1 @@\n-old\n+new\n"
                        .to_owned(),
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

struct SilentBridge {
    _responder: tokio::task::JoinHandle<()>,
}

/// A bridge whose commands are accepted but never answered, like a backend
/// that stopped responding while the browser keeps polling.
async fn silent_bridge() -> (CommandBridge, SilentBridge) {
    let (tx, mut rx) = mpsc::channel(32);
    let bridge = CommandBridge::new(tx);
    let responder = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    (
        bridge,
        SilentBridge {
            _responder: responder,
        },
    )
}

#[tokio::test]
async fn a_stalled_backend_returns_an_error_instead_of_hanging_the_page() {
    let (bridge, _silent) = silent_bridge().await;
    let server = WebServer::start(
        WebBindConfig {
            bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 0,
        },
        git_centola_web::generate_token().expect("token"),
        bridge,
        None,
        cert_dir(),
    )
    .await
    .expect("server starts");
    server.set_api_read_timeout(Duration::from_millis(150));
    let addr = server.local_addr();
    let token = server.token().to_owned();
    let host = format!("127.0.0.1:{}", addr.port());
    let headers = [("Authorization", format!("Bearer {token}"))];
    let headers_refs: Vec<(&str, &str)> = headers
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();

    // A polling read against an unresponsive backend answers within the read
    // deadline with an error the browser can display, instead of holding the
    // request open for minutes.
    let timeout = Duration::from_secs(3);
    let (status, _, body) = tokio::time::timeout(
        timeout,
        raw_request(
            addr,
            "GET",
            "/api/repos/1/coder/sessions/agent-1",
            &host,
            &headers_refs,
            None,
        ),
    )
    .await
    .expect("the read answers instead of hanging");
    assert_eq!(status, 503, "{body}");
    assert!(body.contains("timed out"), "{body}");
    // The timeout is tagged so the browser can retry it quietly instead of
    // flashing "backend request timed out" while the backend is merely busy.
    assert!(body.contains("\"code\":\"timeout\""), "{body}");

    let (status, _, body) = tokio::time::timeout(
        timeout,
        raw_request(
            addr,
            "GET",
            "/api/repos/1/coder/sessions",
            &host,
            &headers_refs,
            None,
        ),
    )
    .await
    .expect("the session list answers instead of hanging");
    assert_eq!(status, 503, "{body}");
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
async fn theme_palette_is_served_and_versioned() {
    let (server, addr, token, _notices) = start_server().await;
    let host = format!("127.0.0.1:{}", addr.port());
    let auth = format!("Bearer {token}");
    let headers = [("Authorization", auth.as_str())];

    let (status, _, body) = raw_request(addr, "GET", "/api/theme", &host, &headers, None).await;
    assert_eq!(status, 200);
    let initial: serde_json::Value = serde_json::from_str(&body).expect("theme JSON");
    assert_eq!(initial["themeVersion"], 1);
    assert_eq!(initial["theme"]["dark"], true);

    let palette = git_centola_web::ThemePalette {
        dark: false,
        accent: git_centola_web::CssColor::rgb(1, 2, 3),
        ..Default::default()
    };
    server.set_theme_palette(palette);

    let (status, _, body) = raw_request(addr, "GET", "/api/theme", &host, &headers, None).await;
    assert_eq!(status, 200);
    let updated: serde_json::Value = serde_json::from_str(&body).expect("theme JSON");
    assert_eq!(updated["themeVersion"], 2);
    assert_eq!(updated["theme"]["dark"], false);
    assert_eq!(updated["theme"]["accent"]["r"], 1);

    let (status, response_headers, css) =
        raw_request(addr, "GET", "/theme.css", &host, &[], None).await;
    assert_eq!(status, 200);
    assert!(response_headers.contains("text/css"));
    assert!(css.contains("color-scheme: light;"));
    assert!(css.contains("--accent: #010203;"));

    // Publishing the same palette again does not churn the version browsers
    // watch to reload `/theme.css`.
    server.set_theme_palette(palette);
    let (status, _, body) = raw_request(addr, "GET", "/api/theme", &host, &headers, None).await;
    assert_eq!(status, 200);
    let repeated: serde_json::Value = serde_json::from_str(&body).expect("theme JSON");
    assert_eq!(repeated["themeVersion"], 2);
}

#[tokio::test]
async fn coder_routes_bridge_commands_and_notify_the_desktop_ui() {
    let (server, addr, token, mut notices) = start_server().await;
    let host = format!("127.0.0.1:{}", addr.port());
    let auth = format!("Bearer {token}");
    let headers = [("Authorization", auth.as_str())];

    let (status, _, body) = raw_request(addr, "GET", "/api/state", &host, &headers, None).await;
    assert_eq!(status, 200);
    assert!(
        body.contains("\"theme\""),
        "state must carry the resolved theme: {body}"
    );
    assert!(body.contains("\"themeVersion\""), "{body}");
    let (status, _, body) = raw_request(addr, "GET", "/api/theme", &host, &headers, None).await;
    assert_eq!(status, 200);
    assert!(body.contains("\"themeVersion\""), "{body}");
    assert!(body.contains("\"user_role\""), "{body}");

    let (status, response_headers, _) =
        raw_request(addr, "GET", "/theme.css", &host, &headers, None).await;
    assert_eq!(status, 200);
    assert!(response_headers.contains("text/css"));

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
        "/api/repos/1/coder/active-sessions",
        &host,
        &headers,
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("\"sessions\""), "{body}");
    assert!(body.contains("\"active\""), "{body}");

    server.set_active_coder_sessions(
        RepoId(1),
        vec!["agent-1".to_owned(), "agent-2".to_owned()],
        Some("agent-2".to_owned()),
    );
    let (status, _, body) = raw_request(
        addr,
        "GET",
        "/api/repos/1/coder/active-sessions",
        &host,
        &headers,
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("\"agent-1\""), "{body}");
    assert!(body.contains("\"agent-2\""), "{body}");

    // The global active-sessions route mirrors the desktop title-bar order,
    // including tabs from different repositories.
    server.set_active_coder_order(
        vec![
            (RepoId(2), "agent-b".to_owned()),
            (RepoId(1), "agent-2".to_owned()),
            (RepoId(1), "agent-1".to_owned()),
        ],
        Some((RepoId(2), "agent-b".to_owned())),
    );
    let (status, _, body) = raw_request(
        addr,
        "GET",
        "/api/coder/active-sessions",
        &host,
        &headers,
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("\"tabs\""), "{body}");
    assert!(body.contains("\"agent-b\""), "{body}");
    assert!(body.contains("\"active\":{"), "{body}");
    let first = body.find("agent-b").expect("first tab");
    let second = body.find("agent-2").expect("second tab");
    let third = body.find("agent-1").expect("third tab");
    assert!(
        first < second && second < third,
        "desktop tab order preserved: {body}"
    );

    let (status, _, body) = raw_request(
        addr,
        "GET",
        "/api/repos/1/coder/saved-sessions",
        &host,
        &headers,
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("saved_sessions"), "{body}");
    assert!(body.contains("agent-1"));

    let (status, _, body) = raw_request(
        addr,
        "DELETE",
        "/api/repos/1/coder/saved-sessions/agent-1",
        &host,
        &headers,
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("saved_session_deleted"), "{body}");
    let notice = tokio::time::timeout(Duration::from_secs(2), notices.recv())
        .await
        .expect("delete notice timeout")
        .expect("delete notice");
    assert_eq!(notice, WebNotice::CoderSessionsChanged { repo: RepoId(1) });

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
        "GET",
        "/api/repos/1/coder/sessions/agent-1/diff",
        &host,
        &headers,
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("agent_diff"), "{body}");
    assert!(body.contains("foo.rs"), "{body}");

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
        "/api/repos/1/coder/sessions/agent-1/close",
        &host,
        &headers,
        Some("{}"),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"ok\":true"), "{body}");
    let notice = tokio::time::timeout(Duration::from_secs(2), notices.recv())
        .await
        .expect("close session notice timeout")
        .expect("close session notice");
    assert_eq!(
        notice,
        WebNotice::CloseCoderSession {
            repo: RepoId(1),
            job_id: "agent-1".to_owned(),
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
async fn multiple_browser_clients_share_a_coder_session_hold() {
    let (_server, addr, token, mut notices) = start_server().await;
    let host = format!("127.0.0.1:{}", addr.port());
    let auth = format!("Bearer {token}");
    let headers = [("Authorization", auth.as_str())];

    async fn tab(addr: std::net::SocketAddr, host: &str, headers: &[(&str, &str)], body: &str) {
        let (status, _, response) = raw_request(
            addr,
            "POST",
            "/api/repos/1/coder/sessions/agent-1/tab",
            host,
            headers,
            Some(body),
        )
        .await;
        assert_eq!(status, 200, "{response}");
    }

    // Two browser clients watch the same session: opening it in the second one
    // does not announce another hold to the desktop app.
    tab(addr, &host, &headers, r#"{"tabId":"client-a","open":true}"#).await;
    let notice = tokio::time::timeout(Duration::from_secs(2), notices.recv())
        .await
        .expect("open notice timeout")
        .expect("open notice");
    assert_eq!(
        notice,
        WebNotice::CoderSessionTab {
            repo: RepoId(1),
            job_id: "agent-1".to_owned(),
            open: true,
        }
    );
    tab(addr, &host, &headers, r#"{"tabId":"client-b","open":true}"#).await;
    tab(
        addr,
        &host,
        &headers,
        r#"{"tabId":"client-a","heartbeat":true}"#,
    )
    .await;
    tab(
        addr,
        &host,
        &headers,
        r#"{"tabId":"client-b","heartbeat":true}"#,
    )
    .await;
    assert!(
        notices.try_recv().is_err(),
        "watching the same session from another client must not notify again"
    );

    // Closing it in one client keeps it held for the other: no release notice.
    tab(
        addr,
        &host,
        &headers,
        r#"{"tabId":"client-a","open":false}"#,
    )
    .await;
    assert!(
        notices.try_recv().is_err(),
        "the session is still open in another browser client"
    );

    // Only the last client closing releases the sandbox hold.
    tab(
        addr,
        &host,
        &headers,
        r#"{"tabId":"client-b","open":false}"#,
    )
    .await;
    let notice = tokio::time::timeout(Duration::from_secs(2), notices.recv())
        .await
        .expect("release notice timeout")
        .expect("release notice");
    assert_eq!(
        notice,
        WebNotice::CoderSessionTab {
            repo: RepoId(1),
            job_id: "agent-1".to_owned(),
            open: false,
        }
    );
}

#[tokio::test]
async fn static_assets_are_served_and_shutdown_stops_listening() {
    let (mut server, addr, _token, _notices) = start_server().await;
    let host = format!("127.0.0.1:{}", addr.port());
    let (status, headers, body) = raw_request(addr, "GET", "/app.js", &host, &[], None).await;
    assert_eq!(status, 200);
    assert!(headers.contains("text/javascript"));
    assert!(body.contains("/api/state"));
    // The web app never sends or reads a base ref for new sessions.
    assert!(!body.contains("base-ref-input"));
    assert!(!body.contains("baseRef"));
    // Sessions from every open repository are listed together, so a session is
    // tracked by repository and job id.
    assert!(body.contains("selectedJobRepoId"));
    assert!(body.contains("sessionKey"));
    assert!(body.contains("renderRestoreRepos"));
    assert!(body.contains("restore-repo-select"));
    // Chat features: markdown rendering, inline tool calls, active-session dots.
    assert!(body.contains("renderMarkdown"));
    // The web UI applies the resolved desktop theme and reloads /theme.css when
    // the version changes, instead of hardcoding one palette.
    assert!(body.contains("applyTheme(data.theme, data.themeVersion)"));
    assert!(body.contains("refreshTheme()"));
    assert!(body.contains("/api/theme"));
    assert!(body.contains("theme-stylesheet"));
    assert!(body.contains("theme-light"));
    // Every conversation item reads its colors from the theme variables.
    assert!(body.contains("todo-mark "));
    assert!(body.contains("const markClasses ="));
    // A dropped connection used to surface the browser's raw "Failed to fetch"
    // TypeError in the app bar and never cleared it when the backend came back.
    assert!(
        !body.contains("could not reach the backend"),
        "api() must not pass the browser's fetch TypeError through as the status text"
    );
    assert!(body.contains("cannot reach the coder backend"));
    assert!(body.contains("Reconnecting"));
    // A recovered poll clears the failure notice and retries a state load that
    // never succeeded, so the page recovers by itself after a backend restart.
    assert!(body.contains("reportBackendOk"));
    assert!(body.contains("backendDown"));
    // A transient read timeout is retried quietly a few times before it is
    // surfaced, so a busy backend does not flash "backend request timed out".
    assert!(body.contains("MAX_TRANSIENT_TIMEOUTS"));
    assert!(body.contains("backendTimeouts"));
    assert!(body.contains("isTimeoutError"));
    // Our own client read deadline (an aborted fetch) is a timeout, not a lost
    // connection: it must not flash "Reconnecting…" on a slow poll.
    assert!(body.contains("error.name === \"AbortError\" ? \"timeout\" : \"\""));
    // Mutating commands (merge, discard, start) may run for minutes, so they
    // get a longer client deadline than the polling reads.
    assert!(body.contains("MUTATION_TIMEOUT_MS"));
    // ENTER sends the prompt and SHIFT+ENTER inserts a newline in both
    // composers.
    assert!(body.contains("bindComposerKeys"));
    assert!(body.contains("event.shiftKey"));
    assert!(body.contains("requestSubmit"));
    // The repo combo shows the bare repository name, never the full workspace
    // path.
    assert!(body.contains("repoLabel"));
    assert!(!body.contains("repo.name} — ${repo.path}"));
    assert!(!body.contains("repo.name || repo.path"));
    // The web session has no plain "Merge" action; merging goes through
    // "Rebase & merge" and the merge-on-finish toggle.
    assert!(!body.contains("add(\"Merge\""));
    // The web app never offers a "Continue rebase" action; rebase conflict
    // resolution is driven by the backend's rebase & merge loop.
    assert!(!body.contains("Continue rebase"));
    assert!(!body.contains("continue-rebase"));
    // A merged session has no scratch worktree left, so the merge and rebase
    // actions are hidden once `job.merged` is set (including after a conflict
    // resolution that ended in a merge). "Rebase & merge" is also hidden when
    // the session has no changes to merge (empty branch, live checkout, main
    // worktree), the same predicate that drives the tab status mark.
    assert!(body.contains("!job.merged"));
    assert!(body.contains("function hasChangesToMerge(job)"));
    let rebase_block = body
        .split("Rebase & merge")
        .next()
        .and_then(|before| before.rsplit("if (").next())
        .expect("rebase merge button guard");
    assert!(
        rebase_block.contains("hasChangesToMerge(job)"),
        "the Rebase & merge button must be hidden when there is nothing to merge: {rebase_block}"
    );
    let rebase_actions_guard = body
        .split("add(\"Rebase & merge\"")
        .next()
        .and_then(|before| before.rsplit("\n    if (").next())
        .expect("rebase actions guard");
    assert!(
        rebase_actions_guard.contains("!job.merged"),
        "merged sessions must not offer rebase actions: {rebase_actions_guard}"
    );
    // Finished sessions offer Close (keep the saved session and worktree);
    // deleting a saved session (and discarding its scratch worktree and
    // branch) is only available from the restore session dialog.
    assert!(
        !body.contains("if (!job.merged)"),
        "the close action must not be hidden for merged sessions"
    );
    assert!(body.contains("add(\"Close\", () => postAction(\"close\"));"));
    assert!(!body.contains("add(\"Discard\""));
    // The session actions menu and docked panel show each action as icon +
    // label like the desktop top-bar button, using the same icons as the
    // desktop RunControl controls (pause, play, close, branch).
    assert!(body.contains("ACTION_ICON_PATHS"));
    assert!(body.contains("function actionIconSvg(icon)"));
    assert!(body.contains("function actionIconFor(label)"));
    assert!(
        body.contains(
            "button.appendChild(actionIconSvg(action.icon || actionIconFor(action.label)))"
        )
    );
    assert!(
        body.contains("button.appendChild(el(\"span\", \"session-action-label\", action.label))")
    );
    assert!(body.contains("if (label === \"Resume\") return \"play\";"));
    assert!(body.contains("if (label.indexOf(\"Rebase\") === 0) return \"rebase\";"));
    let (_, _, css_body_actions) = raw_request(addr, "GET", "/styles.css", &host, &[], None).await;
    assert!(css_body_actions.contains(".session-action-icon {"));
    assert!(css_body_actions.contains(".session-action-label {"));
    let menu_button_rule = css_body_actions
        .split("\n.actions-menu button {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("actions menu button rule");
    assert!(
        menu_button_rule.contains("display: flex;")
            && menu_button_rule.contains("align-items: center;")
            && menu_button_rule.contains("gap: 10px;"),
        "the action rows must lay the icon beside the label: {menu_button_rule}"
    );
    let panel_button_rule = css_body_actions
        .split(".actions-panel-list button {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("actions panel button rule");
    assert!(
        panel_button_rule.contains("display: flex;") && panel_button_rule.contains("gap: 10px;"),
        "the docked action rows must lay the icon beside the label: {panel_button_rule}"
    );
    assert!(!body.contains("Close session"));
    assert!(body.contains("Close this coder session? Its saved session and worktree stay."));
    assert!(!body.contains("Discard this coder session and its worktree?"));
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
    // Session drawer rows carry a status mark in place of the old active-only
    // dot: blue question badge while waiting for an answer, green dot while
    // running, hollow ring idle, amber ring when changes wait to merge,
    // matching the desktop session tab icons.
    assert!(body.contains("sessionStatusMark"));
    assert!(body.contains("sessionTabStatus"));
    assert!(body.contains("\"question\""));
    assert!(body.contains("session-status-mark"));
    assert!(body.contains("\"turn \" + role + (userTurn ? \" left\" : \"\")"));
    // The web app shows the desktop title-bar coder session tabs in the same
    // order (and across every open repo), and restores saved sessions through
    // the same unified saved-sessions list as the desktop app.
    assert!(body.contains("renderSessionTabs"));
    // Several browser tabs and browsers may watch the same session at once, so
    // every tab report carries this page's own id and heartbeats keep the hold.
    assert!(body.contains("clientTabId"));
    assert!(body.contains("newClientTabId"));
    assert!(body.contains("tabId: state.clientTabId"));
    // The sessions drawer rows carry no close X, and there is no separate
    // "Close tab" action: the Close action only closes the tab.
    assert!(!body.contains("sessions-row-close"));
    assert!(!body.contains("closeSessionTab"));
    assert!(!body.contains("\"Close tab\""));
    // The top-right session actions menu is seeded when a session is selected,
    // so Close is offered from the top-right menu right away instead of only
    // after the first job status poll succeeds.
    let select_block = body
        .split("async function selectJob(")
        .nth(1)
        .and_then(|rest| rest.split("async function refreshJob(").next())
        .expect("selectJob body");
    assert!(select_block.contains("renderSessionActionsMenu(summaryActions)"));
    assert!(select_block.contains("label: \"Close\", handler: () => postAction(\"close\")"));
    assert!(!select_block.contains("Discard"));
    assert!(select_block.contains("updateSessionActionsFab()"));
    // Switching back to an already opened session tab restores its rendered
    // conversation synchronously instead of waiting on the status/history
    // round trips, and the poll timer does not stack duplicate requests on a
    // tab that is still loading. Returning to the same conversation also
    // skips rebuilding the markdown when neither turns nor trace changed.
    assert!(body.contains("cacheCurrentTranscript"));
    assert!(body.contains("transcriptCache"));
    assert!(body.contains("lastTranscriptRenderKey"));
    assert!(body.contains("TRANSCRIPT_CACHE_LIMIT"));
    assert!(body.contains("loadingJobKey"));
    assert!(select_block.contains("cacheCurrentTranscript()"));
    assert!(select_block.contains("state.transcriptCache.get(cacheKey)"));
    assert!(body.contains("loadDesktopActiveOrder"));
    // A session started or restored from the browser must show up in the tab
    // strip right away, before the desktop mirror lists it, and must not
    // disappear on the next poll.
    assert!(body.contains("rememberWebTab"));
    assert!(body.contains("webTabs"));
    // Open sessions and the selected session survive a page refresh in the
    // browser, so a reload shows the same session list instead of losing the
    // web-opened tabs.
    assert!(body.contains("WEB_TABS_STORAGE_KEY"));
    assert!(body.contains("sessionStorage"));
    assert!(body.contains("readStoredWebTabs"));
    assert!(body.contains("saveWebTabs"));
    assert!(body.contains("restoredSelection"));
    assert!(body.contains("/api/coder/active-sessions"));
    assert!(body.contains("/coder/saved-sessions"));
    assert!(body.contains("openRestoreDialog"));
    // Session views: the Conversation/Diff second-level tabs mirror the desktop
    // coder session tabs and are fed by the session diff route. The old
    // right-panel Diff/Info split is gone.
    assert!(body.contains("setSessionTab"));
    assert!(body.contains("renderDiffViewer"));
    assert!(body.contains("parsePatchFiles"));
    assert!(body.contains("/diff`"));
    // Unified-only diff: split rendering and the Split/Unified toggle are gone.
    assert!(body.contains("diff-file-select"));
    assert!(!body.contains("renderSplitViewer"));
    assert!(!body.contains("splitRowsForFile"));
    assert!(!body.contains("diffLayout"));
    assert!(!body.contains("diff-file-row"));
    assert!(!body.contains("setPanelTab"));
    assert!(!body.contains("renderInfo"));
    assert!(!body.contains("data-panel-tab"));
    assert!(!body.contains("right-panel"));
    assert!(!body.contains("id=\"info-panel\""));
    // The left sidebar (and its duplicate active-session list) is gone; the
    // repository chooser lives in the top bar and session tabs are the only
    // session switcher.
    assert!(!body.contains("renderSessions"));
    assert!(!body.contains("openSidebar"));
    assert!(body.contains("renderSessionTabs"));
    // Top-bar layout: the hamburger, session actions, and connection status
    // sit inside the top bar; the menu and actions buttons also carry the
    // floating-control classes so they remain fixed when the bar hides on
    // scroll down. The sessions drawer and input options sheet remain.
    assert!(body.contains("chrome-hidden"));
    assert!(body.contains("renderSessionSheet"));
    assert!(body.contains("openSessionSheet"));
    assert!(body.contains("closeSessionSheet"));
    assert!(body.contains("renderSessionActionsMenu"));
    assert!(body.contains("openSessionActions"));
    assert!(body.contains("closeSessionActions"));
    assert!(body.contains("openComposerOptions"));
    assert!(body.contains("closeComposerOptions"));
    assert!(!body.contains("openComposerHelp"));
    assert!(!body.contains("closeComposerHelp"));
    // The sessions drawer and input-options bottom sheet animate in and out
    // fast: removing hidden plays the slide-in keyframes, closing adds
    // .closing for the brief slide-out before hidden is restored.
    assert!(body.contains("revealOverlay"));
    assert!(body.contains("concealOverlay"));
    assert!(body.contains("OVERLAY_CLOSE_MS"));
    assert!(body.contains("prefers-reduced-motion: reduce"));
    assert!(!body.contains("renderSessionActionsSheet"));
    assert!(!body.contains("tab-close"));
    assert!(!body.contains("app-bar"));
    assert!(!body.contains("floating-status"));
    assert!(!body.contains("floating-error"));
    assert!(body.contains("setTopBarStatus"));
    assert!(body.contains("updateTopBar"));
    assert!(body.contains("setChromeHidden"));
    assert!(body.contains("resetSessionChrome"));
    assert!(body.contains("state.scrollTops"));
    assert!(body.contains("ignoreScrollUntil"));
    // The title bar shows only the session title: the repo/state/mode subtitle
    // is gone and the prompt count stays out of the top bar.
    assert!(!body.contains("session-meta"));
    assert!(
        !body.contains("const parts = [repoName(state.selectedJobRepoId), info.label, job.mode];")
    );
    assert!(!body.contains("${job.promptCount || 0} prompt(s)"));
    // A floating jump-to-bottom button shows while the conversation is scrolled
    // away from its newest message, and clicking it returns to the bottom.
    assert!(body.contains("jump-to-bottom"));
    assert!(body.contains("updateJumpToBottom"));
    assert!(body.contains("transcriptAtBottom"));
    assert!(body.contains("scrollTranscriptToBottom"));
    // Each question option button carries its own description, so the text
    // cannot be read as belonging to the next option's button.
    assert!(body.contains("question-option-description"));
    assert!(body.contains("question-option-label"));

    let (status, _, body) = raw_request(addr, "GET", "/styles.css", &host, &[], None).await;
    assert_eq!(status, 200);
    assert!(body.contains("--bg"));
    assert!(body.contains(".session-status-mark.question {"));
    // The mark shares the "question" class with the pending-question panel, so
    // its rule must reset the panel's padding and margin to keep the 12px box.
    let mark_question_rule = body
        .split(".session-status-mark.question {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("question status mark rule");
    assert!(mark_question_rule.contains("padding: 0;"));
    assert!(mark_question_rule.contains("margin: 0;"));
    assert!(body.contains("background: var(--status-question);"));
    assert!(body.contains("color: var(--user-role);"));
    assert!(body.contains("background: var(--user-bubble-fill);"));
    assert!(body.contains("color: var(--tool-name);"));
    assert!(body.contains("color: var(--link);"));
    assert!(body.contains("background: var(--diff-add-fill);"));
    assert!(body.contains("background: var(--diff-del-fill);"));
    assert!(body.contains(".todo-mark.done { color: var(--todo-done); }"));
    assert!(body.contains(".question .question-option-label { color: var(--question-label); }"));
    // Mobile-first: the narrow layout is the default and the wide layout is a
    // min-width media query.
    assert!(body.contains("@media (min-width: 820px)"));
    // Mobile-first defaults keep the session in full-screen views; wide screens
    // add slightly larger diff text without capping the content width.
    assert!(body.contains("@media (min-width: 1100px)"));
    // The inline image-button selector must stay its own rule block for the
    // compact square icon button shared by the composer attach and help buttons.
    assert!(body.contains(".composer-submit .help-button,"));
    assert!(body.contains(".composer-submit .image-button {"));
    // The new-session composer sits in the vertical middle of its pane, with
    // auto margins so it still scrolls when the viewport is short.
    let new_session_body_rule = body
        .split(".new-session-body {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("new session body rule");
    assert!(new_session_body_rule.contains("display: flex;"));
    assert!(new_session_body_rule.contains("flex-direction: column;"));
    let new_session_composer_rule = body
        .split(".new-session-body .composer {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("new session composer rule");
    assert!(new_session_composer_rule.contains("margin-top: auto;"));
    assert!(new_session_composer_rule.contains("margin-bottom: auto;"));
    // Top bar, the sessions drawer, and the input options sheet.
    assert!(body.contains(".top-bar {"));
    assert!(body.contains(".top-bar-button {"));
    assert!(body.contains(".top-bar-title {"));
    // The top bar is always at least as tall as its 44px round controls plus
    // safe-area inset, padding and border; in full-screen display mode the
    // in-flow full-screen toggle is hidden, so a fixed min-height or the
    // title height would leave the bar shorter than the floating controls.
    let top_bar_rule = body
        .split("\n.top-bar {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("top bar rule");
    assert!(top_bar_rule.contains("min-height: var(--top-bar-height);"));
    assert!(!top_bar_rule.contains("min-height: 52px;"));
    assert!(body.contains(
        "--top-bar-height: calc(44px + max(6px, env(safe-area-inset-top)) + 6px + 1px);"
    ));
    // The app body follows the visual viewport height so the docked composer
    // stays above the on-screen keyboard in full-screen mobile mode.
    assert!(body.contains("--viewport-height: 100dvh;"));
    let app_body_rule = body
        .split("\nbody {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("app body rule");
    assert!(app_body_rule.contains("height: var(--viewport-height);"));
    // Every round button — the top bar controls and the composer chevron and
    // submit buttons — shares the same 44px touch-target size.
    let top_bar_button_rule = body
        .split("\n.top-bar-button {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("top bar button rule");
    assert!(top_bar_button_rule.contains("width: 44px;"));
    assert!(top_bar_button_rule.contains("height: 44px;"));
    assert!(!body.contains(".fab {"));
    assert!(!body.contains(".fab-left"));
    assert!(!body.contains(".fab-right"));
    assert!(body.contains("position: fixed;"));
    assert!(body.contains(".sessions-drawer {"));
    // The drawer and bottom sheet slide and fade in and out fast.
    assert!(body.contains("@keyframes drawer-in {"));
    assert!(body.contains("@keyframes drawer-out {"));
    assert!(body.contains("@keyframes sheet-in {"));
    assert!(body.contains("@keyframes sheet-out {"));
    assert!(body.contains(".sessions-drawer.closing {"));
    assert!(body.contains(".overlay.composer-options-overlay.closing {"));
    assert!(body.contains(".composer-options-sheet {"));
    assert!(
        body.contains("--sheet-max-width: 720px;"),
        "the input-options bottom panel must have a capped width"
    );
    let sheet_rule = body
        .split("\n.sessions-sheet {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("sessions sheet rule");
    assert!(sheet_rule.contains("max-width: var(--sheet-max-width);"));
    let options_overlay_rule = body
        .split("\n.overlay.composer-options-overlay {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("composer options overlay rule");
    assert!(
        options_overlay_rule.contains("justify-content: center;"),
        "the capped bottom panel must be centered instead of stretched"
    );
    assert!(
        body.contains(".composer-options-sheet .panel-heading { justify-content: flex-start; }"),
        "the input-options heading must place the close chevron at the top left"
    );
    assert!(body.contains(".sessions-drawer-actions {"));
    assert!(body.contains(".sessions-row-main {"));
    assert!(!body.contains(".sessions-row-close {"));
    // The drawer and bottom sheet headings dismiss with an X icon button
    // rather than a Done text button.
    assert!(body.contains(".panel-heading .sheet-close,\n.drawer-brand .sheet-close {"));
    assert!(body.contains(".actions-menu {"));
    // Desktop mode: on wide screens (>= 1660px) the left sessions drawer docks as a fixed
    // sidebar and the top-right session actions become a fixed right-hand
    // panel listing the same available actions. Narrower widths keep the side
    // panels in mobile view mode (drawer, scrim and dropdown).
    let (_, _, css_body) = raw_request(addr, "GET", "/styles.css", &host, &[], None).await;
    let (_, _, js_body) = raw_request(addr, "GET", "/app.js", &host, &[], None).await;
    let (_, _, index_body) =
        raw_request(addr, "GET", &format!("/?token={_token}"), &host, &[], None).await;
    assert!(index_body.contains("id=\"session-actions-panel\""));
    assert!(index_body.contains("id=\"session-actions-panel-list\""));
    assert!(css_body.contains("--sidebar-width: 320px;"));
    assert!(css_body.contains("--actions-panel-width: 260px;"));
    let (css_before_desktop, desktop_css) = css_body
        .split_once("@media (min-width: 1660px) {")
        .expect("side panels dock at >= 1660px");
    assert!(desktop_css.contains(".sessions-drawer.hidden,"));
    assert!(
        desktop_css
            .contains("body.has-actions-panel .top-bar { right: var(--actions-panel-width); }")
    );
    assert!(desktop_css.contains(
        "body.has-actions-panel .app-shell { margin-right: var(--actions-panel-width); }"
    ));
    assert!(desktop_css.contains(".top-bar-button.floating-control { display: none; }"));
    // Below 1660px the side panels stay in mobile view mode: no narrower media
    // query docks the drawer or the actions panel.
    assert!(!css_before_desktop.contains(".sessions-drawer.hidden,"));
    assert!(!css_before_desktop.contains(".top-bar-button.floating-control { display: none; }"));
    assert!(js_body.contains("document.body.classList.toggle(\"has-actions-panel\", hasSession)"));
    // Every error/notice line (backend failure, session action, form errors,
    // restore dialog) is one centred banner over the window, not a strip in a
    // panel, and a backend failure is only worded once.
    assert!(!css_body.contains(".top-bar-error"));
    assert!(!css_body.contains(".thread-error"));
    let banner_rule = css_body
        .split("\n.error-banner {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("error banner rule");
    assert!(
        banner_rule.contains("position: fixed;")
            && banner_rule.contains("top: 50%;")
            && banner_rule.contains("left: 50%;")
            && banner_rule.contains("transform: translate(-50%, -50%);")
            && banner_rule.contains("text-align: center;"),
        "error notices must be centred in the window, got {banner_rule}"
    );
    for id in [
        "repo-error",
        "new-session-error",
        "session-error",
        "restore-error",
    ] {
        assert!(
            index_body.contains(&format!("id=\"{id}\" class=\"error error-banner\"")),
            "{id} must render as a centred error banner"
        );
    }
    assert!(js_body.contains("setViewError("));
    assert!(js_body.contains("isBackendNotice(error) ? \"\" : ((error && error.message) || \"\")"));
    assert!(js_body.contains("for (const target of [menu, panel])"));
    assert!(js_body.contains("matchMedia(\"(min-width: 1660px)\")"));
    assert!(body.contains(".overlay.composer-options-overlay {"));
    assert!(body.contains(".composer-options-list {"));
    // In the input-options sheet, checkbox labels stay on the left and the
    // checkbox itself is aligned to the right edge.
    assert!(body.contains(".composer-options-list .checkbox-row {"));
    let checkbox_row = body
        .split(".composer-options-list .checkbox-row {")
        .nth(1)
        .expect("sheet checkbox row rule");
    let checkbox_row = checkbox_row.split('}').next().expect("rule end");
    assert!(checkbox_row.contains("flex-direction: row-reverse;"));
    assert!(checkbox_row.contains("justify-content: space-between;"));
    // Inside the bottom sheet the repository row keeps "Repo" on the left and
    // pushes the value to the right edge like the other rows; under the
    // new-session input the repository name stands alone, centred and larger.
    let repo_row_rule = body
        .split(".repo-label-row {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("repo label row rule");
    assert!(repo_row_rule.contains("justify-content: flex-start;"));
    let repo_name_rule = body
        .split(".repo-label-row .repo-label-name {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("repo label name rule");
    assert!(repo_name_rule.contains("text-align: left;"));
    let new_session_repo_row = body
        .split(".new-session-body .repo-label-row {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("new-session repo label row rule");
    assert!(new_session_repo_row.contains("justify-content: center;"));
    let new_session_repo_name = body
        .split(".new-session-body .repo-label-row .repo-label-name {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("new-session repo label name rule");
    assert!(new_session_repo_name.contains("text-align: center;"));
    assert!(new_session_repo_name.contains("font-size: 16px;"));
    let sheet_repo_row = body
        .split(".composer-options-list .repo-label-row {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("sheet repo label row rule");
    assert!(sheet_repo_row.contains("justify-content: space-between;"));
    let sheet_repo_name = body
        .split(".composer-options-list .repo-label-row .repo-label-name {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("sheet repo label name rule");
    assert!(sheet_repo_name.contains("text-align: right;"));
    // The transcript scroll box keeps its size when the title bar hides: the
    // bar and tabs overlay the content and the transcript carries the top
    // padding so its messages stay clear of the chrome.
    let transcript_rule = body
        .split("\n.transcript {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("transcript rule");
    assert!(transcript_rule.contains("padding-top: var(--chrome-height);"));
    // Each todo row carries its own status mark, so the native list bullet is
    // dropped instead of duplicating the dot.
    let todos_ul_rule = body
        .split(".todos ul {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("todos list rule");
    assert!(todos_ul_rule.contains("list-style: none;"));
    let top_bar_overlay = body
        .split("\n.top-bar {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("top bar rule");
    assert!(top_bar_overlay.contains("position: fixed;"));
    assert!(body.contains(
        ".panel-heading .sheet-close svg,\n.drawer-brand .sheet-close svg { display: block; }"
    ));
    // The drawer's close X sits on the brand row at the top-right corner,
    // not down at the "Open sessions" heading level.
    assert!(body.contains(".drawer-brand .sheet-close { margin-left: auto; }"));
    // The composer chevron (input options) sits at the left of the input and
    // the submit button stays at its right; every round button in the app
    // shares the same 44px size (top bar and composer alike).
    assert!(body.contains(".composer-options .composer-options-button,\n.composer-options button[type=\"submit\"],\n.composer-input-row > .composer-options-button {"));
    assert!(body.contains("width: 44px;\n  height: 44px;"));
    assert!(!body.contains(".new-session-body #task-options-button { margin-left: auto; }"));
    // The composer submit buttons (Start session and Send) are icon-only
    // round buttons like the input-options chevron.
    assert!(body.contains(".composer-options button[type=\"submit\"] svg { display: block; }"));
    assert!(body.contains(".question .question-option {"));
    assert!(body.contains(".question .question-option-description {"));
    assert!(!body.contains(".tab-strip"));
    assert!(!body.contains(".app-bar"));
    assert!(!body.contains(".sessions-toggle {"));
    assert!(!body.contains(".action-row {"));
    // The floating-button layout applies at every width; the >=820px query
    // only widens spacing, it does not restore a title bar or tab strip.
    assert!(!body.contains(".tab-strip { display: flex; }"));
    assert!(!body.contains(".action-row { display: flex; }"));
    assert!(!body.contains(".composer > .composer-hint { display: block; }"));
    // The sidebar drawer, its session list, and the app-bar repository chooser
    // styling are gone; the repository chooser lives in the new-session
    // composer under the task input and the restore dialog has its own combo.
    assert!(!body.contains(".sidebar"));
    assert!(!body.contains(".session-list"));
    assert!(!body.contains(".repo-chooser"));
    assert!(body.contains(".repo-bar {"));
    let repo_bar_rule = body
        .split(".repo-bar {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("repo bar rule");
    // The restore dialog repository combo shares one wrapping row with the
    // repository caption.
    assert!(repo_bar_rule.contains("flex-wrap: wrap"));
    assert!(body.contains(".diff-line.add"));
    assert!(body.contains(".diff-file-picker"));
    assert!(body.contains(".diff-file-select"));
    // The file picker combo matches the diff text size instead of the big
    // 16px input size used elsewhere for mobile browser zoom prevention.
    let file_select_rule = body
        .split("\n.diff-file-select {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("diff file select rule");
    assert!(file_select_rule.contains("font-size: 12px;"));
    assert!(!file_select_rule.contains("font-size: 16px;"));
    assert!(body.contains(".diff-word-add"));
    // The web diff viewer is unified-only: no split layout or layout toggle.
    assert!(!body.contains(".diff-split-row"));
    assert!(!body.contains(".diff-split-cell"));
    assert!(!body.contains(".diff-split-scroll"));
    assert!(!body.contains(".diff-layout-button"));
    assert!(!body.contains(".diff-viewer-controls"));
    assert!(!body.contains(".diff-files"));
    assert!(body.contains(".session-view-tabs"));
    // The Conversation/Diff tabs are a compact underline tab strip right under
    // the title bar, mirroring the desktop coder session tabs: no box, and a
    // line under the selected tab.
    let tabs_rule = body
        .split("\n.session-view-tabs {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("session view tabs rule");
    assert!(tabs_rule.contains("border-bottom: 1px solid var(--border)"));
    assert!(!tabs_rule.contains("border-radius"));
    // The strip spans the full width flush under the title bar: no own width
    // and no vertical margin that would leave a gap under the bar; the tabs
    // are centred inside it by the flex layout.
    assert!(tabs_rule.contains("justify-content: center;"));
    assert!(tabs_rule.contains("height: var(--session-tabs-height);"));
    assert!(!tabs_rule.contains("width: fit-content"));
    assert!(!tabs_rule.contains("margin:"));
    assert!(!tabs_rule.contains("align-self: center;"));
    assert!(!body.contains("#follow-up-form { padding-bottom: 0; }"));
    let composer_rule = body
        .split("\n.composer {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("composer rule");
    assert!(composer_rule.contains("padding-bottom: max(12px, env(safe-area-inset-bottom));"));
    // Top bar buttons sit on the bar's vertical middle and keep that spot
    // when the bar scrolls away (the floating controls share the bar's top
    // padding). The bar is a 3-column grid so the title keeps the exact middle
    // column, between the left menu and the right-hand controls.
    assert!(body.contains(".top-bar-button.floating-control {"));
    let floating_rule = body
        .split(".top-bar-button.floating-control {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("floating control rule");
    assert!(floating_rule.contains("top: max(6px, env(safe-area-inset-top));"));
    let top_bar_grid = body
        .split("\n.top-bar {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("top bar rule");
    assert!(top_bar_grid.contains("display: grid;"));
    assert!(
        top_bar_grid.contains(
            "grid-template-columns: minmax(0, 1fr) minmax(0, max-content) minmax(0, 1fr);"
        )
    );
    let title_rule = body
        .split(".top-bar-title {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("top bar title rule");
    assert!(title_rule.contains("grid-column: 2;"));
    assert!(title_rule.contains("justify-content: center;"));
    let actions_rule = body
        .split(".top-bar-actions {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("top bar actions rule");
    assert!(actions_rule.contains("grid-column: 3;"));
    assert!(!body.contains("actions-hidden"));
    // Scrolling down in a session collapses the title bar and the view tabs
    // with the same short ease as the drawer and bottom sheet, while the menu
    // and session actions buttons float; scrolling up restores them.
    assert!(body.contains(".chrome-hidden .top-bar {"));
    assert!(body.contains(".chrome-hidden .top-bar > :not(.floating-control) {"));
    assert!(!body.contains(".chrome-hidden .top-bar > :not(.floating-control) { display: none; }"));
    assert!(body.contains(".chrome-hidden .session-view-tabs {"));
    assert!(!body.contains(".chrome-hidden .session-view-tabs { display: none; }"));
    let top_bar_transition = body
        .split("\n.top-bar {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("top bar rule");
    assert!(top_bar_transition.contains("max-height 140ms"));
    let tabs_transition = body
        .split("\n.session-view-tabs {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("session view tabs rule");
    assert!(tabs_transition.contains("max-height 140ms"));
    // Hidden chrome stops taking focus while it is collapsed away.
    assert!(body.contains("visibility: hidden;"));
    // Reduced-motion users get the same collapse without the transition.
    assert!(body.contains("  .top-bar,\n  .top-bar > :not(.floating-control),\n  .session-view-tabs {\n    transition: none;\n  }"));
    let tab_rule = body
        .split("\n.session-view-tab {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("session view tab rule");
    assert!(tab_rule.contains("min-height: 28px"));
    assert!(tab_rule.contains("font-size: 12px"));
    let active_tab_rule = body
        .split("\n.session-view-tab.active {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("session view active tab rule");
    assert!(active_tab_rule.contains("border-bottom-color: var(--accent)"));
    // The session title lives in the top bar and truncates to one line; there
    // is no subtitle beside it and no separate thread header above the
    // conversation.
    let top_bar_title = body
        .split(".top-bar-title h2 {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("top bar title rule");
    assert!(top_bar_title.contains("white-space: nowrap"));
    assert!(top_bar_title.contains("text-overflow: ellipsis"));
    assert!(!body.contains(".top-bar-title .muted {"));
    let jump_rule = body
        .split("\n#conversation-view > .jump-to-bottom {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("jump to bottom rule");
    assert!(jump_rule.contains("position: absolute;"));
    assert!(jump_rule.contains("width: 44px;"));
    assert!(jump_rule.contains("height: 44px;"));
    assert!(!body.contains(".thread-header {"));
    assert!(!body.contains(".thread-title-row"));
    // User bubbles sit at the left edge of the transcript with their text
    // left-aligned inside.
    let user_turn_rule = body
        .split("\n.turn.left {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("user turn rule");
    assert!(user_turn_rule.contains("align-self: flex-start"));
    assert!(user_turn_rule.contains("margin-right: auto"));
    assert!(user_turn_rule.contains("text-align: left"));
    assert!(!user_turn_rule.contains("align-self: flex-end"));
    let user_role_rule = body
        .split("\n.turn.left .role {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("user role rule");
    assert!(user_role_rule.contains("text-align: left"));
    assert!(!body.contains(".turn.right"));
    // The floating hamburger and session actions buttons sit inside a real
    // top bar instead of floating over the content.
    assert!(body.contains("position: fixed;"));
    assert!(body.contains(".composer .model-field select { max-width: min(260px, 100%); }"));
    assert!(body.contains(".restore-row"));
    assert!(body.contains(".heading-actions .icon-button {"));
    assert!(body.contains(".heading-actions .icon-button svg { display: block; }"));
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
    // A pasted long prompt still scrolls inside the composer, while the composer
    // inputs start as a single line by default.
    let composer_textarea_rule = body
        .split(".composer textarea {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("composer textarea rule");
    assert!(composer_textarea_rule.contains("max-height"));
    assert!(composer_textarea_rule.contains("overflow-y: auto"));
    assert!(composer_textarea_rule.contains("field-sizing: content"));
    assert!(composer_textarea_rule.contains("resize: none"));
    assert!(!composer_textarea_rule.contains("resize: vertical"));
    assert!(!composer_textarea_rule.contains("min-height: 72px"));
    // The new-session composer uses the same single row as the follow-up
    // composer: the chevron at the left of the input text and the send button
    // at its right, with no grid override stacking them below the input.
    assert!(!body.contains(".new-session-body .composer-input-row"));
    // The composer chevron sits left of the input text and the submit button
    // right of it, so the textarea keeps the middle of the flex row. The
    // single-line textarea sits at the bottom of the row instead of stretching
    // to the buttons' height.
    let input_row_rule = body
        .split(".composer-input-row {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("composer input row rule");
    assert!(input_row_rule.contains("display: flex"));
    assert!(input_row_rule.contains("align-items: flex-end"));
    let input_row_options_rule = body
        .split(".composer-input-row .composer-options {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("composer input row options rule");
    assert!(input_row_options_rule.contains("flex-direction: row"));
    assert!(body.contains(".composer-input-row textarea {"));
    // The attach-image button is a compact square icon button, like the desktop
    // composer, instead of a native file input.
    assert!(body.contains(".composer-submit .image-button {"));
    // On desktop web the transcript and composer center in a limited column,
    // mirroring the desktop app's 1040px conversation column.
    assert!(body.contains("--conversation-max-width: 1040px;"));
    let column_rule = body
        .split("#conversation-view > *,")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("centered conversation column rule");
    assert!(column_rule.contains(".composer > :not(.sr-only)"));
    assert!(column_rule.contains("max-width: var(--conversation-max-width)"));
    assert!(column_rule.contains("margin-left: auto"));
    assert!(column_rule.contains("margin-right: auto"));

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
    assert!(body.contains("id=\"session-title\""));
    // The top bar shows the same session status mark as the drawer rows, in
    // place of the old active-only dot.
    assert!(!body.contains("id=\"session-active-dot\""));
    assert!(!body.contains("class=\"session-dot"));
    assert!(!body.contains("id=\"session-meta\""));
    assert!(body.contains("id=\"jump-to-bottom\""));
    assert!(body.contains("id=\"sessions-toggle\""));
    // The new-session composer has no back button in the title bar; the
    // hamburger opens the drawer instead.
    assert!(!body.contains("id=\"new-session-back\""));
    assert!(!body.contains("Back to sessions"));
    assert!(body.contains("id=\"sessions-drawer\""));
    assert!(body.contains("id=\"sessions-sheet-overlay\""));
    // The sessions drawer closes with an X icon button in the heading.
    assert!(
        body.contains(
            "id=\"sessions-sheet-close\" type=\"button\" class=\"icon-button sheet-close\""
        )
    );
    assert!(!body.contains("id=\"sessions-sheet-close\" type=\"button\" class=\"secondary\">Done"));
    assert!(body.contains("id=\"sessions-sheet-list\""));
    // The todo list and the pending question sit at the bottom of the
    // conversation, below the transcript and above the follow-up composer,
    // like the desktop app.
    let transcript_index = body.find("id=\"transcript\"").expect("transcript");
    let todos_index = body.find("id=\"todos\"").expect("todo list");
    let question_index = body.find("id=\"question-panel\"").expect("question panel");
    let composer_index = body.find("id=\"follow-up-form\"").expect("follow-up form");
    assert!(
        transcript_index < todos_index && todos_index < question_index,
        "todos and the pending question must follow the transcript"
    );
    assert!(
        question_index < composer_index,
        "the pending question must sit right above the follow-up composer"
    );
    // The close X lives on the drawer's brand row (top-right corner), above the
    // "Open sessions" heading instead of at the heading's level.
    let drawer_close_index = body
        .find("id=\"sessions-sheet-close\"")
        .expect("drawer close button");
    let drawer_title_index = body
        .find("id=\"sessions-sheet-title\"")
        .expect("drawer heading title");
    assert!(
        drawer_close_index < drawer_title_index,
        "the drawer close X must sit at the top of the drawer, above the heading"
    );
    // The centola.coder logo sits at the top of the sessions drawer, above the
    // heading and the session list.
    let drawer_index = body
        .find("id=\"sessions-drawer\"")
        .expect("sessions drawer");
    let brand_index = body.find("class=\"drawer-brand\"").expect("sidebar brand");
    let heading_index = body[drawer_index..]
        .find("class=\"panel-heading\"")
        .map(|offset| drawer_index + offset)
        .expect("drawer heading");
    let brand_end = body[brand_index..]
        .find("</div>")
        .map(|offset| brand_index + offset)
        .expect("sidebar brand end");
    let brand_html = &body[brand_index..brand_end];
    assert!(
        brand_index > drawer_index && brand_index < heading_index,
        "the Centola Coder logo must sit at the top of the sessions drawer"
    );
    assert!(brand_html.contains("<svg"));
    assert!(
        brand_html.contains("Centola <span class=\"drawer-brand-suffix\">Coder</span>"),
        "the sidebar brand must read Centola Coder"
    );
    assert!(!brand_html.contains(".coder"));
    assert!(body.contains("id=\"task-options-button\""));
    let new_form_index = body
        .find("id=\"new-session-form\"")
        .expect("new-session form");
    let new_form_end = body[new_form_index..]
        .find("</form>")
        .map(|offset| new_form_index + offset)
        .expect("new-session form end");
    let new_form = &body[new_form_index..new_form_end];
    // The cancel button is hidden in the new-session composer; the chevron
    // menu sits at the left of the input, before the Start session icon
    // button.
    assert!(!body.contains("id=\"cancel-new-session\""));
    let task_input_index = new_form.find("id=\"task-input\"").expect("task input");
    let new_dots = new_form
        .find("id=\"task-options-button\"")
        .expect("new-session options button");
    let start_button = new_form.find("Start session").expect("start session");
    assert!(
        new_dots < task_input_index,
        "the input-options chevron must sit at the left of the input"
    );
    assert!(
        new_dots < start_button,
        "the input-options chevron must precede Start session"
    );
    let new_submit = new_form
        .find("id=\"new-session-submit\"")
        .expect("new-session submit button");
    assert!(
        new_submit > task_input_index,
        "the send button must sit at the right of the input text"
    );
    // The Start session submit button is an icon-only button, not text, and
    // both submit buttons (new session and follow-up) render the same
    // paper-plane send icon instead of a play triangle.
    assert!(new_form.contains("id=\"new-session-submit\" type=\"submit\""));
    assert!(!new_form.contains(">Start session</button>"));
    assert!(
        !body.contains("M8 5.5v13l11-6.5z"),
        "the start button must not use the play icon"
    );
    let paper_plane_start = "<svg viewBox=\"0 0 24 24\" width=\"20\" height=\"20\" aria-hidden=\"true\" focusable=\"false\"><path d=\"M21 3L10.5 13.5\"";
    assert!(
        new_form.contains(paper_plane_start),
        "the Start session button must use the paper-plane send icon"
    );
    let paper_plane = "<path d=\"M21 3l-6.5 18-3.5-8.5L3 9z\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>";
    assert!(
        new_form.contains(paper_plane),
        "the Start session button must draw the paper plane icon"
    );
    assert!(body.contains(
        "id=\"follow-up-submit\" type=\"submit\" class=\"composer-submit-button\" title=\"Send\" aria-label=\"Send\"><svg viewBox=\"0 0 24 24\" width=\"20\" height=\"20\" aria-hidden=\"true\" focusable=\"false\"><path d=\"M21 3L10.5 13.5\""
    ));
    let follow_up_paper_plane = body
        .split("id=\"follow-up-submit\"")
        .nth(1)
        .expect("follow-up submit");
    assert!(follow_up_paper_plane.contains(paper_plane));
    assert!(body.contains("id=\"composer-options-button\""));
    // The bottom-sheet openers show an up chevron instead of three dots.
    let sheet_chevron = "<path d=\"M6 15l6-6 6 6\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>";
    for button_id in ["task-options-button", "composer-options-button"] {
        let button = body
            .find(&format!("id=\"{button_id}\""))
            .expect("input options button");
        let button_end = body[button..]
            .find("</button>")
            .map(|offset| button + offset)
            .expect("input options button end");
        let button_html = &body[button..button_end];
        assert!(
            button_html.contains(sheet_chevron),
            "{button_id} must render an up chevron, got {button_html}"
        );
        assert!(
            !button_html.contains("<circle"),
            "{button_id} must not render the three-dots glyph"
        );
    }
    assert!(!body.contains("id=\"task-help-button\""));
    assert!(!body.contains("id=\"follow-up-help-button\""));
    assert!(!body.contains("id=\"composer-help-overlay\""));
    assert!(body.contains("id=\"composer-options-overlay\""));
    assert!(body.contains("id=\"composer-options-close\""));
    // The input-options bottom sheet closes with a down chevron icon button.
    assert!(body.contains(
        "id=\"composer-options-close\" type=\"button\" class=\"icon-button sheet-close\""
    ));
    assert!(
        !body.contains("id=\"composer-options-close\" type=\"button\" class=\"secondary\">Done")
    );
    assert!(!body.contains("id=\"composer-options-close\" type=\"button\" class=\"icon-button sheet-close\" title=\"Close input options\" aria-label=\"Close input options\">×</button>"));
    let options_close = body
        .find("id=\"composer-options-close\"")
        .expect("input options close");
    let options_close_end = body[options_close..]
        .find("</button>")
        .map(|offset| options_close + offset)
        .expect("input options close end");
    let options_close_html = &body[options_close..options_close_end];
    assert!(
        options_close_html.contains("<path d=\"M6 9l6 6 6-6\""),
        "the input-options close button must draw a down chevron, got {options_close_html}"
    );
    assert!(
        !options_close_html.contains("×"),
        "the input-options close button must not keep the X glyph"
    );
    // The input-options close chevron sits at the top left of the bottom
    // panel, before the "Input options" title.
    let options_title = body
        .find("id=\"composer-options-title\"")
        .expect("input options title");
    assert!(
        options_close < options_title,
        "the input-options close chevron must precede the Input options title"
    );
    assert!(body.contains("id=\"session-actions-toggle\""));
    assert!(body.contains("id=\"session-actions-menu\""));
    assert!(body.contains("id=\"session-actions-overlay\""));
    assert!(!body.contains("id=\"app-bar\""));
    assert!(!body.contains("id=\"session-tabs\""));
    assert!(!body.contains("id=\"sessions-count\""));
    assert!(!body.contains("id=\"session-actions-close\""));
    // The hamburger sits in the top bar, and the connection status and
    // session actions are part of the same bar.
    let top_bar_index = body.find("id=\"top-bar\"").expect("top bar");
    let top_bar_end = body[top_bar_index..]
        .find("</header>")
        .map(|offset| top_bar_index + offset)
        .expect("top bar end");
    let top_bar = &body[top_bar_index..top_bar_end];
    assert!(top_bar.contains("id=\"sessions-toggle\""));
    assert!(top_bar.contains("class=\"top-bar-button floating-control floating-left\""));
    assert!(top_bar.contains("id=\"session-actions-toggle\""));
    assert!(top_bar.contains("class=\"top-bar-button floating-control floating-right hidden\""));
    assert!(top_bar.contains("id=\"connection-status\""));
    // The status pill sits in a cluster at the right of the bar, leaving the
    // middle column to the title. The full-screen toggle lives at the bottom
    // of the session actions menu instead of the bar.
    assert!(top_bar.contains("class=\"top-bar-actions\""));
    assert!(!top_bar.contains("id=\"fullscreen-toggle\""));
    // The connection pill is hidden by default and only shows while the
    // backend is unhealthy.
    assert!(top_bar.contains("id=\"connection-status\" class=\"status-pill hidden\""));
    // The Conversation/Diff tabs moved out of the title bar into the session
    // panel.
    assert!(!top_bar.contains("id=\"session-view-tabs\""));
    assert!(body.contains("id=\"sessions-connection-status\""));
    let content_index = body.find("<main class=\"content\">").expect("main content");
    assert!(
        top_bar_index < top_bar_end && top_bar_end < content_index,
        "the top bar controls must precede the content"
    );
    // New session and Recover sessions live at the bottom of the sessions drawer.
    let new_index = body.find("id=\"new-session\"").expect("new session");
    let restore_index = body
        .find("id=\"restore-sessions\"")
        .expect("recover sessions");
    let drawer_end = body[drawer_index..]
        .find("</aside>")
        .map(|offset| drawer_index + offset)
        .expect("drawer end");
    assert!(
        new_index > drawer_index && restore_index < drawer_end && new_index < restore_index,
        "New session and Recover sessions must sit at the bottom of the drawer"
    );
    assert!(body.contains("id=\"restore-sessions\""));
    assert!(body.contains("id=\"restore-overlay\""));
    // No repository chooser in a top bar and no base ref selection: sessions
    // are listed for every open repository, and the new-session composer
    // options (repository, mode, model, worktree) live in the input-options
    // sheet opened by its chevron button.
    assert!(!body.contains("id=\"sidebar\""));
    assert!(!body.contains("class=\"repo-chooser\""));
    assert!(body.contains("id=\"repo-select\""));
    // The web composer does not let the user choose a base ref: sessions always
    // start from the default base.
    assert!(!body.contains("base-ref-input"));
    assert!(!body.contains("Base ref"));
    let task_index = body.find("id=\"task-input\"").expect("task input");
    let sheet_index = body
        .find("id=\"new-session-options\"")
        .expect("new-session options group");
    let sheet_end = body[sheet_index..]
        .find("id=\"follow-up-options\"")
        .map(|offset| sheet_index + offset)
        .expect("new-session options end");
    let new_options = &body[sheet_index..sheet_end];
    // The new-session input options (repository, mode, worktree checkboxes,
    // model, attach, help) live in the input-options sheet opened from the
    // composer chevron button, after the text input.
    let repo_index = body.find("id=\"repo-select\"").expect("repo select");
    assert!(
        repo_index > task_index && repo_index > sheet_index && repo_index < sheet_end,
        "the repository chooser must sit in the input-options sheet"
    );
    let mode_index = body.find("id=\"mode-select\"").expect("mode select");
    let merge_index = body.find("id=\"merge-on-finish\"").expect("merge checkbox");
    let main_index = body
        .find("id=\"main-worktree\"")
        .expect("main worktree checkbox");
    let model_index = body.find("id=\"model-select\"").expect("model select");
    assert!(
        mode_index > repo_index
            && merge_index > mode_index
            && main_index > merge_index
            && model_index > main_index
            && model_index < sheet_end,
        "the new-session options must stay in the sheet in order"
    );
    assert!(new_options.contains("Merge on finish"));
    assert!(new_options.contains("Run in the main worktree"));
    assert!(body.contains("id=\"restore-repo-select\""));
    // The new-session slash-command description is inlined in the
    // input-options sheet instead of behind a help button and dialog.
    let start_index = body.find("Start session").expect("start session button");
    let hint_index = body
        .find("class=\"composer-hint muted\"")
        .expect("new-session hint");
    assert!(
        hint_index > sheet_index && hint_index < sheet_end,
        "the new-session slash-command description must stay in the input-options sheet"
    );
    assert!(
        hint_index > start_index,
        "the slash-command description must follow the Start session button"
    );
    assert!(!body.contains("Active sessions</h2>"));
    assert!(body.contains("id=\"session-view-tabs\""));
    // The Conversation/Diff tabs sit at the top of the session panel, directly
    // under the title bar and above the conversation/diff views, and scrolling
    // down tucks both the title bar and tabs away.
    let session_panel_index = body.find("id=\"session-panel\"").expect("session panel");
    let tabs_index = body
        .find("id=\"session-view-tabs\"")
        .expect("session view tabs");
    let conversation_index = body
        .find("id=\"conversation-panel\"")
        .expect("conversation panel");
    let top_bar_index = body.find("id=\"top-bar\"").expect("top bar");
    let top_bar_header = &body[top_bar_index..]
        .split_once("</header>")
        .map(|(header, _)| header)
        .expect("top bar end");
    assert!(
        !top_bar_header.contains("id=\"session-view-tabs\""),
        "the Conversation/Diff tabs must moved out of the top bar"
    );
    assert!(
        session_panel_index < tabs_index && tabs_index < conversation_index,
        "the Conversation/Diff tabs must sit at the top of the session panel"
    );
    assert!(body.contains("aria-controls=\"conversation-panel\""));
    assert!(body.contains("aria-controls=\"diff-panel\""));
    assert!(body.contains("data-session-tab=\"conversation\""));
    assert!(body.contains("data-session-tab=\"diff\""));
    assert!(body.contains("id=\"conversation-panel\""));
    assert!(body.contains("id=\"diff-content\""));
    assert!(body.contains("Coder saved sessions"));
    // The restore dialog's Refresh and Close actions are icon buttons rather
    // than text buttons, like the other dialog headings.
    assert!(body.contains(
        "id=\"restore-refresh\" type=\"button\" class=\"icon-button\" title=\"Refresh\" aria-label=\"Refresh\""
    ));
    assert!(body.contains(
        "id=\"restore-close\" type=\"button\" class=\"icon-button\" title=\"Close\" aria-label=\"Close\""
    ));
    assert!(!body.contains("id=\"restore-refresh\" type=\"button\" class=\"secondary\">Refresh"));
    assert!(!body.contains("id=\"restore-close\" type=\"button\" class=\"secondary\">Close"));
    let restore_refresh = body
        .find("id=\"restore-refresh\"")
        .expect("restore refresh button");
    let restore_refresh_html = &body[restore_refresh
        ..body[restore_refresh..]
            .find("</button>")
            .map(|offset| restore_refresh + offset)
            .expect("restore refresh button end")];
    assert!(
        restore_refresh_html.contains("<svg"),
        "the restore refresh button must render an icon, got {restore_refresh_html}"
    );
    assert!(
        !restore_refresh_html.contains("Refresh</button>"),
        "the restore refresh button must not render a text label"
    );
    let restore_close = body
        .find("id=\"restore-close\"")
        .expect("restore close button");
    let restore_close_html = &body[restore_close
        ..body[restore_close..]
            .find("</button>")
            .map(|offset| restore_close + offset)
            .expect("restore close button end")];
    assert!(
        restore_close_html.contains("<svg"),
        "the restore close button must render an icon, got {restore_close_html}"
    );
    assert!(
        !restore_close_html.contains("Close</button>"),
        "the restore close button must not render a text label"
    );
    assert!(body.contains("Recover previous session"));
    // The welcome copy no longer claims the tab strip lists every session from
    // every open repository.
    assert!(
        !body.contains("Sessions from every open repository are listed in the tab strip"),
        "stale welcome text"
    );
    assert!(!body.contains("appear in the tab strip"));
    // Desktop mode docks the sessions drawer as a fixed left panel on wide
    // screens (>= 1660px), so the welcome copy points to that panel (and the
    // top-left button on narrower windows).
    assert!(body.contains("appear in the sessions panel on the left"));
    assert!(body.contains("or the top-left button on narrower windows"));
    // The follow-up composer keeps only the input-options chevron and the
    // Send icon button; the mode select, merge-on-finish, attach and help
    // live in the sheet.
    let form_index = body.find("id=\"follow-up-form\"").expect("follow-up form");
    let follow_form_end = body[form_index..]
        .find("</form>")
        .map(|offset| form_index + offset)
        .expect("follow-up form end");
    let follow_up_form = &body[form_index..follow_form_end];
    let follow_input_index = follow_up_form
        .find("id=\"follow-up-input\"")
        .expect("follow-up input");
    let options_index = follow_up_form
        .find("class=\"composer-options\"")
        .expect("composer options");
    let dots_index = follow_up_form
        .find("id=\"composer-options-button\"")
        .expect("input options button");
    assert!(
        dots_index < follow_input_index,
        "the input-options chevron must sit at the left of the input"
    );
    assert!(
        dots_index < options_index,
        "the input-options chevron sits before the composer options row"
    );
    let send_index = follow_up_form
        .find("id=\"follow-up-submit\" type=\"submit\"")
        .expect("send button");
    assert!(
        send_index > dots_index,
        "Send must follow the input-options button"
    );
    // The Send submit button is an icon-only button, not text.
    assert!(!follow_up_form.contains(">Send</button>"));
    // The options moved into the sheet keep their ids.
    assert!(body.contains("id=\"follow-up-images\""));
    assert!(body.contains("id=\"follow-up-repo\""));
    // The new-session repository label shows the repository name alone, with
    // no "Repo" caption; the sheet row keeps the caption before the name.
    let new_session_span = body
        .split("id=\"new-session-repo\"")
        .nth(1)
        .and_then(|rest| rest.split("</span></span>").next())
        .expect("new-session repo label span");
    assert!(
        new_session_span.contains("class=\"repo-label-name\">"),
        "new-session-repo must carry the repository name"
    );
    assert!(
        !new_session_span.contains("repo-label-caption"),
        "new-session-repo must not carry the Repo caption"
    );
    let follow_up_span = body
        .split("id=\"follow-up-repo\"")
        .nth(1)
        .and_then(|rest| rest.split("</span></span>").next())
        .expect("follow-up repo label span");
    assert!(
        follow_up_span.contains("class=\"repo-label-caption\">Repo</span>"),
        "follow-up-repo must carry the Repo caption on the left"
    );
    assert!(
        follow_up_span.contains("class=\"repo-label-name\">"),
        "follow-up-repo must carry the repository name on the right"
    );
    let caption_index = follow_up_span
        .find("repo-label-caption")
        .expect("repo caption");
    let name_index = follow_up_span.find("repo-label-name").expect("repo name");
    assert!(
        caption_index < name_index,
        "follow-up-repo must render the Repo caption before the repository name"
    );
    assert!(body.contains("id=\"session-mode\""));
    assert!(body.contains("id=\"session-merge-on-finish\""));
    assert!(body.contains("id=\"task-images\""));
    assert!(body.contains("id=\"mode-select\""));
    assert!(body.contains("id=\"merge-on-finish\""));
    assert!(body.contains("id=\"main-worktree\""));
    assert!(body.contains("id=\"model-select\""));
    assert!(body.contains("id=\"task-image-button\""));
    assert!(body.contains("id=\"follow-up-image-button\""));
    // The slash-command description is inlined, not a help button and dialog.
    assert!(!body.contains("id=\"task-help-button\""));
    assert!(!body.contains("id=\"follow-up-help-button\""));
    // The attach-image controls are sheet rows with a hidden file picker.
    assert!(body.contains("class=\"secondary composer-option-button\""));
    assert!(body.contains("<svg viewBox=\"0 0 24 24\""));
    for (button_id, input_id) in [
        ("task-image-button", "task-images"),
        ("follow-up-image-button", "follow-up-images"),
    ] {
        let button = body
            .find(&format!("id=\"{button_id}\""))
            .expect("image button");
        let input = body[button..]
            .find(&format!("id=\"{input_id}\""))
            .map(|offset| button + offset)
            .expect("file input");
        assert!(
            input > button,
            "{button_id} must open the hidden {input_id} picker"
        );
        let tag_end = body[input..]
            .find('>')
            .map(|offset| input + offset)
            .expect("file input tag");
        assert!(
            body[input..tag_end].contains("hidden"),
            "{input_id} must be hidden behind the icon button"
        );
    }
    // Each composer's input-options group inlines the mode slash-command
    // description instead of opening a help dialog.
    assert_eq!(body.matches("class=\"composer-hint muted\"").count(), 2);
    assert!(!body.contains("openComposerHelp"));
    assert!(!body.contains("composer-help-overlay"));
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

    // Full-screen on phones: the manifest declares display: fullscreen, the pages
    // carry the standalone/status-bar meta tags, and the session actions menu
    // has a full-screen toggle that requests the browser's fullscreen mode.
    let (status, headers, body) =
        raw_request(addr, "GET", "/manifest.webmanifest", &host, &[], None).await;
    assert_eq!(status, 200);
    assert!(
        headers.contains("application/manifest+json"),
        "manifest content type: {headers}"
    );
    assert!(body.contains("\"display\": \"fullscreen\""));
    assert!(body.contains("\"start_url\": \"/\""));
    let (status, headers, body) = raw_request(addr, "GET", "/icon.svg", &host, &[], None).await;
    assert_eq!(status, 200);
    assert!(
        headers.contains("image/svg+xml"),
        "icon content type: {headers}"
    );
    assert!(body.contains("<svg"));
    assert!(
        !body.contains("<rect"),
        "favicon must stay transparent without a background plate"
    );
    let (status, _, body) =
        raw_request(addr, "GET", &format!("/?token={_token}"), &host, &[], None).await;
    assert_eq!(status, 200);
    for meta in [
        "name=\"mobile-web-app-capable\" content=\"yes\"",
        "name=\"apple-mobile-web-app-capable\" content=\"yes\"",
        "name=\"apple-mobile-web-app-status-bar-style\" content=\"black-translucent\"",
        "name=\"theme-color\"",
        "rel=\"manifest\" href=\"/manifest.webmanifest\"",
        "id=\"theme-stylesheet\" rel=\"stylesheet\" href=\"/theme.css\"",
    ] {
        assert!(body.contains(meta), "index.html must carry {meta}");
    }
    let toggle_index = body
        .find("id=\"fullscreen-toggle\"")
        .expect("fullscreen toggle");
    let menu_index = body
        .find("id=\"session-actions-menu\"")
        .expect("session actions menu");
    let menu_end = body[menu_index..]
        .find("</nav>")
        .map(|offset| menu_index + offset)
        .expect("session actions menu end");
    assert!(
        toggle_index > menu_index && toggle_index < menu_end,
        "the full-screen toggle must live inside the session actions menu"
    );
    assert!(body.contains("fullscreen-enter-icon"));
    assert!(body.contains("fullscreen-exit-icon"));
    let (status, _, body) = raw_request(addr, "GET", "/app.js", &host, &[], None).await;
    assert_eq!(status, 200);
    assert!(body.contains("requestFullscreen"));
    assert!(body.contains("exitFullscreen"));
    assert!(body.contains("fullscreenchange"));
    assert!(body.contains("display-mode: fullscreen"));
    assert!(body.contains("syncFullscreenState"));
    // Starting a new session provisions a worktree and sandbox for several
    // seconds, so the page must show that immediately and hold the polls that
    // would otherwise queue behind the long backend command.
    assert!(body.contains("Starting session…"));
    assert!(body.contains("if (state.busy || state.starting) return;"));
    assert!(body.contains("beginStarting();"));
    assert!(body.contains("endStarting();"));
    // The web session input must stay above the mobile keyboard.
    assert!(body.contains("syncViewportHeight"));
    assert!(body.contains("window.visualViewport"));
    assert!(body.contains("--viewport-height"));
    // The login page also installs full screen on phones.
    let (status, _, body) =
        raw_request(addr, "GET", "/", &host, &[("Authorization", "x")], None).await;
    assert_eq!(status, 401);
    assert!(body.contains("name=\"apple-mobile-web-app-capable\" content=\"yes\""));
    assert!(body.contains("rel=\"manifest\" href=\"/manifest.webmanifest\""));
    // The full-screen toggle is the last row of the session actions menu and is
    // hidden once the app already runs full screen.
    let (status, _, body) = raw_request(addr, "GET", "/styles.css", &host, &[], None).await;
    assert_eq!(status, 200);
    assert!(body.contains(".fullscreen-button svg.hidden { display: none; }"));
    assert!(body.contains(".actions-menu .fullscreen-button {"));
    assert!(body.contains("@media (display-mode: fullscreen)"));
    assert!(body.contains("overscroll-behavior: none;"));
    assert!(body.contains("@media (min-width: 820px) and (pointer: coarse)"));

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

/// Read one response from a stream, honouring `Content-Length`, so the same
/// connection can be used for the next request.
async fn read_response<S>(stream: &mut S) -> (u16, String, String)
where
    S: tokio::io::AsyncRead + Unpin,
{
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break position;
        }
        let read = stream.read(&mut chunk).await.expect("read response");
        assert!(read > 0, "connection closed before the response headers");
        buffer.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let length = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())
                .flatten()
        })
        .expect("Content-Length");
    let mut body = buffer[header_end + 4..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut chunk).await.expect("read response body");
        assert!(read > 0, "connection closed in the middle of the response");
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(length);
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    (status, head, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test]
async fn a_polling_connection_is_reused_for_the_next_request() {
    let (_server, addr, token, _notices) = start_server().await;
    let host = format!("127.0.0.1:{}", addr.port());
    let auth = format!("Bearer {token}");
    let mut stream = tls_stream(addr).await;

    for path in [
        "/api/state",
        "/api/repos/1/coder/sessions/agent-1",
        "/api/repos/1/coder/sessions/agent-1/history",
    ] {
        let request =
            format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: {auth}\r\n\r\n");
        stream
            .write_all(request.as_bytes())
            .await
            .expect("write request");
        let (status, head, body) = read_response(&mut stream).await;
        assert_eq!(status, 200, "{path}: {body}");
        assert!(
            head.to_ascii_lowercase().contains("connection: keep-alive"),
            "{path} must keep the connection open for the next poll: {head}"
        );
    }
    drop(stream);
}

#[tokio::test]
async fn a_client_asking_to_close_still_gets_the_connection_closed() {
    let (_server, addr, token, _notices) = start_server().await;
    let host = format!("127.0.0.1:{}", addr.port());
    let mut stream = tls_stream(addr).await;
    let request = format!(
        "GET /api/state HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write request");
    let (status, head, body) = read_response(&mut stream).await;
    assert_eq!(status, 200, "{body}");
    assert!(
        head.to_ascii_lowercase().contains("connection: close"),
        "{head}"
    );
    // After the close the server ends the connection instead of waiting for
    // another request on it.
    let mut chunk = [0u8; 64];
    let closed = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => break true,
                Ok(_) => continue,
            }
        }
    })
    .await;
    assert!(closed.is_ok(), "the closed connection must end");
}

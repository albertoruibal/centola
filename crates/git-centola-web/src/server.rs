use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use git_centola_types::{AgentAnswer, AgentImage, AgentTaskMode, Command, CommandResult, RepoId};
use serde::Deserialize;
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::CancellationToken;

use crate::assets::{APP_JS, INDEX_HTML, LOGIN_HTML, STYLES_CSS};
use crate::bridge::{CommandBridge, WebError, WebNotice};
use crate::config::WebBindConfig;
use crate::http::{Request, Response, read_request, write_response};

const COOKIE_NAME: &str = "centola_web";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// A browser tab must heartbeat its open coder sessions at least this often.
const WEB_TAB_TTL: Duration = Duration::from_secs(45);
const WEB_TAB_SWEEP: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct WebSessionTab {
    repo: RepoId,
    job_id: String,
}

struct ServerState {
    config: WebBindConfig,
    token: String,
    bridge: CommandBridge,
    notices: Option<UnboundedSender<WebNotice>>,
    /// Open coder sessions in browser tabs, with the last heartbeat.
    tabs: Mutex<HashMap<WebSessionTab, Instant>>,
}

impl ServerState {
    fn notify_tab(&self, repo: RepoId, job_id: &str, open: bool) {
        if let Some(notices) = &self.notices {
            let _ = notices.send(WebNotice::CoderSessionTab {
                repo,
                job_id: job_id.to_owned(),
                open,
            });
        }
    }

    fn mark_tab(&self, repo: RepoId, job_id: &str, open: bool) {
        let key = WebSessionTab {
            repo,
            job_id: job_id.to_owned(),
        };
        let mut tabs = self.tabs.lock().unwrap_or_else(|error| error.into_inner());
        if open {
            let already = tabs.insert(key, Instant::now()).is_some();
            if !already {
                drop(tabs);
                self.notify_tab(repo, job_id, true);
            }
        } else {
            let removed = tabs.remove(&key).is_some();
            drop(tabs);
            if removed {
                self.notify_tab(repo, job_id, false);
            }
        }
    }

    fn touch_tab(&self, repo: RepoId, job_id: &str) {
        let key = WebSessionTab {
            repo,
            job_id: job_id.to_owned(),
        };
        let mut tabs = self.tabs.lock().unwrap_or_else(|error| error.into_inner());
        let opened = !tabs.contains_key(&key);
        tabs.insert(key, Instant::now());
        drop(tabs);
        if opened {
            self.notify_tab(repo, job_id, true);
        }
    }

    fn expire_tabs(&self) -> Vec<(RepoId, String)> {
        let mut tabs = self.tabs.lock().unwrap_or_else(|error| error.into_inner());
        let now = Instant::now();
        let expired: Vec<WebSessionTab> = tabs
            .iter()
            .filter(|(_, seen)| now.duration_since(**seen) > WEB_TAB_TTL)
            .map(|(key, _)| key.clone())
            .collect();
        for key in &expired {
            tabs.remove(key);
        }
        expired
            .into_iter()
            .map(|key| (key.repo, key.job_id))
            .collect()
    }
}

impl ServerState {
    fn notify_sessions(&self, repo: RepoId) {
        if let Some(notices) = &self.notices {
            let _ = notices.send(WebNotice::CoderSessionsChanged { repo });
        }
    }
}

/// A running coder web interface. Dropping it stops the listener.
pub struct WebServer {
    config: WebBindConfig,
    token: String,
    url: String,
    local_addr: SocketAddr,
    cancel: CancellationToken,
    join: Option<JoinHandle<()>>,
}

impl WebServer {
    /// Start the web interface with the given access token. The token comes
    /// from the persisted settings so it stays the same across restarts.
    pub async fn start(
        config: WebBindConfig,
        token: String,
        bridge: CommandBridge,
        notices: Option<UnboundedSender<WebNotice>>,
        cert_dir: &std::path::Path,
    ) -> Result<Self, WebError> {
        let token = token.trim().to_owned();
        if token.is_empty() {
            return Err(WebError::InvalidInput(
                "an access token is required for the coder web interface".to_owned(),
            ));
        }
        let listener = TcpListener::bind(config.socket_addr())
            .await
            .map_err(|error| {
                WebError::Io(format!(
                    "cannot bind the coder web interface on {}: {error}",
                    config.socket_addr()
                ))
            })?;
        let local_addr = listener.local_addr().map_err(|error| {
            WebError::Io(format!("cannot inspect web listener address: {error}"))
        })?;
        let config = WebBindConfig {
            bind_ip: config.bind_ip,
            port: local_addr.port(),
        };
        let identity = crate::tls::load_or_generate(cert_dir, config)?;
        let tls_config = crate::tls::server_config(&identity)?;
        let acceptor = TlsAcceptor::from(tls_config);
        let url = config.url_with_token(&token);
        let state = Arc::new(ServerState {
            config,
            token: token.clone(),
            bridge,
            notices,
            tabs: Mutex::new(HashMap::new()),
        });
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let sweep_state = Arc::clone(&state);
        let sweep_cancel = cancel.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = sweep_cancel.cancelled() => break,
                    () = tokio::time::sleep(WEB_TAB_SWEEP) => {}
                }
                for (repo, job_id) in sweep_state.expire_tabs() {
                    sweep_state.notify_tab(repo, &job_id, false);
                }
            }
        });
        let join = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = task_cancel.cancelled() => break,
                    accepted = listener.accept() => match accepted {
                        Ok((stream, _)) => {
                            let state = Arc::clone(&state);
                            let cancel = task_cancel.clone();
                            let acceptor = acceptor.clone();
                            tokio::spawn(async move {
                                let _ = tokio::select! {
                                    _ = cancel.cancelled() => Ok(()),
                                    result = handle_connection(acceptor, stream, state) => result,
                                };
                            });
                        }
                        Err(_) => continue,
                    }
                }
            }
        });
        Ok(Self {
            config,
            token,
            url,
            local_addr,
            cancel,
            join: Some(join),
        })
    }

    pub fn config(&self) -> WebBindConfig {
        self.config
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn shutdown(&mut self) {
        self.cancel.cancel();
        if let Some(join) = self.join.take() {
            join.abort();
        }
    }

    /// Stop the listener and wait for its task to end so the port is released
    /// before a restart binds it again.
    pub async fn wait_shutdown(&mut self) {
        self.cancel.cancel();
        if let Some(join) = self.join.take() {
            join.abort();
            let _ = join.await;
        }
    }
}

impl Drop for WebServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Generate a fresh random access token for the coder web interface.
pub fn generate_token() -> Result<String, WebError> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes)
        .map_err(|error| WebError::Io(format!("cannot generate an access token: {error}")))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

async fn handle_connection(
    acceptor: TlsAcceptor,
    stream: TcpStream,
    state: Arc<ServerState>,
) -> std::io::Result<()> {
    let mut stream = match tokio::time::timeout(REQUEST_TIMEOUT, acceptor.accept(stream)).await {
        Ok(Ok(stream)) => stream,
        // A plain HTTP request or a failed handshake just closes the connection.
        Ok(Err(_)) | Err(_) => return Ok(()),
    };
    let request = match tokio::time::timeout(REQUEST_TIMEOUT, read_request(&mut stream)).await {
        Ok(Ok(Some(request))) => request,
        Ok(Ok(None)) => return Ok(()),
        Ok(Err(crate::http::HttpError::BadRequest(message))) => {
            let response = Response::error(400, message);
            let _ =
                tokio::time::timeout(REQUEST_TIMEOUT, write_response(&mut stream, response)).await;
            let _ = stream.shutdown().await;
            return Ok(());
        }
        Ok(Err(crate::http::HttpError::TooLarge)) => {
            let response = Response::error(413, "request is too large");
            let _ =
                tokio::time::timeout(REQUEST_TIMEOUT, write_response(&mut stream, response)).await;
            let _ = stream.shutdown().await;
            return Ok(());
        }
        Ok(Err(crate::http::HttpError::Io(error))) => return Err(error),
        Err(_) => {
            let response = Response::error(408, "request timed out");
            let _ =
                tokio::time::timeout(REQUEST_TIMEOUT, write_response(&mut stream, response)).await;
            let _ = stream.shutdown().await;
            return Ok(());
        }
    };
    let response = route(&state, request).await;
    tokio::time::timeout(REQUEST_TIMEOUT, write_response(&mut stream, response)).await??;
    let _ = stream.shutdown().await;
    Ok(())
}

async fn route(state: &ServerState, request: Request) -> Response {
    if !authority_allowed(request.header("host"), state.config) {
        return Response::error(400, "invalid Host header");
    }
    let method = request.method.as_str();
    let path = request.path.as_str();

    match (method, path) {
        ("GET", "/") | ("GET", "/index.html") => index_response(state, &request),
        ("GET", "/app.js") => Response::js(APP_JS),
        ("GET", "/styles.css") => Response::css(STYLES_CSS),
        ("GET", "/favicon.ico") => Response::empty(204),
        _ if path.starts_with("/api/") => api_response(state, request).await,
        _ => Response::error(404, "not found"),
    }
}

fn index_response(state: &ServerState, request: &Request) -> Response {
    let query_token = request.query_param("token");
    if let Some(token) = query_token {
        if token_matches(&token, &state.token) {
            return Response::html(200, INDEX_HTML).with_cookie(cookie_value(&state.token));
        }
        return Response::html(401, LOGIN_HTML);
    }
    if request
        .cookie(COOKIE_NAME)
        .is_some_and(|cookie| token_matches(&cookie, &state.token))
    {
        return Response::html(200, INDEX_HTML);
    }
    Response::html(401, LOGIN_HTML)
}

fn cookie_value(token: &str) -> String {
    format!("{COOKIE_NAME}={token}; HttpOnly; Secure; SameSite=Strict; Path=/; Max-Age=86400")
}

async fn api_response(state: &ServerState, request: Request) -> Response {
    let token_header = request.header("authorization").and_then(|value| {
        value
            .strip_prefix("Bearer ")
            .or_else(|| value.strip_prefix("bearer "))
            .map(str::trim)
    });
    let authorized = token_header.is_some_and(|token| token_matches(token, &state.token))
        || request
            .cookie(COOKIE_NAME)
            .is_some_and(|cookie| token_matches(&cookie, &state.token));
    if !authorized {
        return Response::error(401, "authentication required");
    }
    if !matches!(request.method.as_str(), "GET" | "HEAD")
        && !origin_allowed(request.header("origin"), state.config)
    {
        return Response::error(403, "invalid Origin header");
    }
    match api_route(state, &request).await {
        Ok(response) => response,
        Err(error) => error_response(error),
    }
}

fn error_response(error: WebError) -> Response {
    let status = error.status_code();
    let mut body = json!({ "error": error.to_string() });
    if let WebError::Backend(payload) = &error {
        body = json!({
            "error": payload.message,
            "code": payload.code,
            "detail": payload.detail,
        });
    }
    Response::json(status, &body)
}

fn method_not_allowed() -> WebError {
    WebError::MethodNotAllowed
}

fn json_body<T: for<'de> Deserialize<'de>>(request: &Request) -> Result<T, WebError> {
    serde_json::from_slice(&request.body)
        .map_err(|error| WebError::InvalidInput(format!("invalid JSON body: {error}")))
}

fn repo_id(value: &str) -> Result<RepoId, WebError> {
    value
        .parse::<u64>()
        .map(RepoId)
        .map_err(|_| WebError::InvalidInput("invalid repository id".to_owned()))
}

fn index(value: &str) -> Result<u32, WebError> {
    value
        .parse::<u32>()
        .map_err(|_| WebError::InvalidInput("invalid log index".to_owned()))
}

fn command_result_response(result: CommandResult) -> Response {
    Response::json(200, &result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartSessionRequest {
    task: String,
    #[serde(default)]
    mode: Option<AgentTaskMode>,
    #[serde(default)]
    images: Vec<AgentImage>,
    #[serde(default)]
    base_ref: Option<String>,
    #[serde(default)]
    provider_id: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    merge_on_finish: bool,
    #[serde(default)]
    main_worktree: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PromptRequest {
    prompt: String,
    #[serde(default)]
    images: Vec<AgentImage>,
    #[serde(default)]
    mode: Option<AgentTaskMode>,
    #[serde(default)]
    merge_on_finish: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnswerRequest {
    question_id: String,
    answer: AgentAnswer,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModeRequest {
    mode: AgentTaskMode,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MergeOnFinishRequest {
    merge_on_finish: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TabRequest {
    #[serde(default)]
    open: Option<bool>,
    #[serde(default)]
    heartbeat: bool,
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.and_then(|value| {
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

async fn api_route(state: &ServerState, request: &Request) -> Result<Response, WebError> {
    let method = request.method.as_str();
    let tail = request.path.strip_prefix("/api/").unwrap_or("");
    let segments: Vec<String> = tail
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(crate::http::percent_decode)
        .collect();
    let parts: Vec<&str> = segments.iter().map(String::as_str).collect();

    match parts.as_slice() {
        ["state"] if method == "GET" => {
            let settings = match state.bridge.execute(Command::GetSettings).await? {
                CommandResult::SettingsLoaded { settings }
                | CommandResult::SettingsUpdated { settings } => settings,
                _ => {
                    return Err(WebError::Unavailable(
                        "unexpected settings response".to_owned(),
                    ));
                }
            };
            let repos = match state.bridge.execute(Command::ListRepos).await? {
                CommandResult::RepoList { repos } => repos,
                _ => {
                    return Err(WebError::Unavailable(
                        "unexpected repository list response".to_owned(),
                    ));
                }
            };
            Ok(Response::json(
                200,
                &json!({
                    "settings": settings,
                    "repos": repos,
                    "server": {
                        "bindIp": state.config.bind_ip.to_string(),
                        "port": state.config.port,
                    }
                }),
            ))
        }
        ["repos"] if method == "GET" => Ok(command_result_response(
            state.bridge.execute(Command::ListRepos).await?,
        )),
        ["repos", repo, "coder", "sessions"] => {
            let repo = repo_id(repo)?;
            match method {
                "GET" => Ok(command_result_response(
                    state
                        .bridge
                        .execute(Command::ListAgentSessions { repo })
                        .await?,
                )),
                "POST" => {
                    let body: StartSessionRequest = json_body(request)?;
                    if body.task.trim().is_empty() {
                        return Err(WebError::InvalidInput("task is required".to_owned()));
                    }
                    let result = state
                        .bridge
                        .execute(Command::StartAgentJob {
                            repo,
                            mode: body.mode.unwrap_or_default(),
                            task: body.task,
                            images: body.images,
                            base_ref: non_empty(body.base_ref),
                            provider_id: non_empty(body.provider_id),
                            model: non_empty(body.model),
                            network_allowed: None,
                            test_command: None,
                            merge_on_finish: body.merge_on_finish,
                            fix_conflicts: false,
                            main_worktree: body.main_worktree,
                        })
                        .await?;
                    state.notify_sessions(repo);
                    Ok(command_result_response(result))
                }
                _ => Err(method_not_allowed()),
            }
        }
        ["repos", repo, "coder", "sessions", job] => {
            let repo = repo_id(repo)?;
            if method != "GET" {
                return Err(method_not_allowed());
            }
            let job_id = job.to_string();
            if job_id.is_empty() {
                return Err(WebError::InvalidInput("job id is required".to_owned()));
            }
            Ok(command_result_response(
                state
                    .bridge
                    .execute(Command::AgentStatus { repo, job_id })
                    .await?,
            ))
        }
        ["repos", repo, "coder", "sessions", job, "log", log_index] if method == "GET" => {
            let repo = repo_id(repo)?;
            let job_id = job.to_string();
            if job_id.is_empty() {
                return Err(WebError::InvalidInput("job id is required".to_owned()));
            }
            Ok(command_result_response(
                state
                    .bridge
                    .execute(Command::AgentLog {
                        repo,
                        job_id,
                        index: index(log_index)?,
                    })
                    .await?,
            ))
        }
        ["repos", repo, "coder", "sessions", job, action] => {
            let repo = repo_id(repo)?;
            let job_id = job.to_string();
            if job_id.is_empty() {
                return Err(WebError::InvalidInput("job id is required".to_owned()));
            }
            api_session_action(state, repo, &job_id, action, method, request).await
        }
        _ => Err(WebError::NotFound),
    }
}

async fn api_session_action(
    state: &ServerState,
    repo: RepoId,
    job_id: &str,
    action: &str,
    method: &str,
    request: &Request,
) -> Result<Response, WebError> {
    let command = match (action, method) {
        ("history", "GET") => Command::AgentHistory {
            repo,
            job_id: job_id.to_owned(),
        },
        ("tab", "POST") => {
            let body: TabRequest = json_body(request)?;
            if body.heartbeat {
                state.touch_tab(repo, job_id);
            } else {
                state.mark_tab(repo, job_id, body.open.unwrap_or(true));
            }
            return Ok(Response::json(200, &json!({ "ok": true })));
        }
        ("prompt", "POST") => {
            let body: PromptRequest = json_body(request)?;
            // A bare `/merge` prompt is allowed: the desktop app merges a
            // finished or paused worktree when it sees one.
            if body.prompt.trim().is_empty() && body.merge_on_finish != Some(true) {
                return Err(WebError::InvalidInput("prompt is required".to_owned()));
            }
            Command::SendAgentPrompt {
                repo,
                job_id: job_id.to_owned(),
                prompt: body.prompt,
                images: body.images,
                mode: body.mode,
                merge_on_finish: body.merge_on_finish,
            }
        }
        ("answer", "POST") => {
            let body: AnswerRequest = json_body(request)?;
            Command::AnswerAgentQuestion {
                repo,
                job_id: job_id.to_owned(),
                question_id: body.question_id,
                answer: body.answer,
            }
        }
        ("mode", "PATCH") => {
            let body: ModeRequest = json_body(request)?;
            Command::SetAgentMode {
                repo,
                job_id: job_id.to_owned(),
                mode: body.mode,
            }
        }
        ("merge-on-finish", "PATCH") => {
            let body: MergeOnFinishRequest = json_body(request)?;
            Command::SetAgentMergeOnFinish {
                repo,
                job_id: job_id.to_owned(),
                merge_on_finish: body.merge_on_finish,
            }
        }
        ("pause", "POST") => Command::PauseAgent {
            repo,
            job_id: job_id.to_owned(),
        },
        ("resume", "POST") => Command::ResumeAgent {
            repo,
            job_id: job_id.to_owned(),
        },
        ("cancel", "POST") => Command::CancelAgent {
            repo,
            job_id: job_id.to_owned(),
        },
        ("discard", "POST") => Command::DiscardAgent {
            repo,
            job_id: job_id.to_owned(),
        },
        ("merge", "POST") => Command::MergeAgentResult {
            repo,
            job_id: job_id.to_owned(),
        },
        ("rebase-and-merge", "POST") => Command::RebaseAndMergeAgent {
            repo,
            job_id: job_id.to_owned(),
        },
        ("rebase-worktree", "POST") => Command::RebaseAgentWorktree {
            repo,
            job_id: job_id.to_owned(),
        },
        ("continue-rebase", "POST") => Command::ContinueAgentRebase {
            repo,
            job_id: job_id.to_owned(),
        },
        _ => return Err(method_not_allowed()),
    };
    let mutates = method != "GET";
    let result = state.bridge.execute(command).await?;
    if mutates {
        state.notify_sessions(repo);
    }
    Ok(command_result_response(result))
}

fn token_matches(candidate: &str, expected: &str) -> bool {
    let candidate = candidate.as_bytes();
    let expected = expected.as_bytes();
    if candidate.len() != expected.len() {
        return false;
    }
    let mut difference = 0u8;
    for (left, right) in candidate.iter().zip(expected) {
        difference |= left ^ right;
    }
    difference == 0
}

fn ip_is_loopback(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback(),
        IpAddr::V6(ip) => {
            ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|ipv4| ipv4.is_loopback())
        }
    }
}

fn authority_allowed(value: Option<&str>, config: WebBindConfig) -> bool {
    let Some(value) = value else {
        return false;
    };
    let value = value.trim();
    let (host, port) = if let Some(rest) = value.strip_prefix('[') {
        let Some((host, after)) = rest.split_once(']') else {
            return false;
        };
        let port = match after.strip_prefix(':') {
            Some(port) => match port.parse::<u16>() {
                Ok(port) => Some(port),
                Err(_) => return false,
            },
            None if after.is_empty() => None,
            _ => return false,
        };
        (host, port)
    } else if let Some((host, port)) = value.split_once(':') {
        if host.contains(':') {
            (value, None)
        } else {
            match port.parse::<u16>() {
                Ok(port) => (host, Some(port)),
                Err(_) => return false,
            }
        }
    } else {
        (value, None)
    };
    let port_matches = port == Some(config.port) || (port.is_none() && config.port == 80);
    if !port_matches {
        return false;
    }
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if crate::config::local_host_names()
        .iter()
        .any(|name| name.eq_ignore_ascii_case(host))
    {
        return true;
    }
    let Ok(ip) = host.parse::<IpAddr>() else {
        return false;
    };
    if ip_is_loopback(ip) {
        return true;
    }
    if config.bind_ip.is_unspecified() {
        return true;
    }
    ip == config.bind_ip
}

fn origin_allowed(value: Option<&str>, config: WebBindConfig) -> bool {
    let Some(value) = value else {
        return true;
    };
    let Some(rest) = value.trim().strip_prefix("https://") else {
        return false;
    };
    if rest.contains('/') {
        return false;
    }
    authority_allowed(Some(rest), config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn config(ip: IpAddr, port: u16) -> WebBindConfig {
        WebBindConfig { bind_ip: ip, port }
    }

    #[test]
    fn token_matching_is_exact() {
        assert!(token_matches("abc", "abc"));
        assert!(!token_matches("abc", "abd"));
        assert!(!token_matches("ab", "abc"));
    }

    #[test]
    fn generated_tokens_are_hex_and_random() {
        let first = generate_token().expect("token");
        let second = generate_token().expect("token");
        assert_eq!(first.len(), 64);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }

    #[test]
    fn host_validation_accepts_loopback_and_bind_address() {
        let loopback = config(IpAddr::V4(Ipv4Addr::LOCALHOST), 7070);
        assert!(authority_allowed(Some("127.0.0.1:7070"), loopback));
        assert!(authority_allowed(Some("localhost:7070"), loopback));
        assert!(!authority_allowed(Some("example.com:7070"), loopback));
        assert!(!authority_allowed(Some("127.0.0.1:9999"), loopback));
        assert!(!authority_allowed(None, loopback));

        let lan = config(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 5)), 7070);
        assert!(authority_allowed(Some("192.168.1.5:7070"), lan));
        assert!(!authority_allowed(Some("192.168.1.6:7070"), lan));

        let wildcard = config(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 7070);
        assert!(authority_allowed(Some("192.168.1.6:7070"), wildcard));
        assert!(authority_allowed(
            Some(&format!(
                "{}:7070",
                gethostname::gethostname().to_string_lossy()
            )),
            wildcard
        ));
        assert!(!authority_allowed(Some("evil.example:7070"), wildcard));

        let v6 = config(IpAddr::V6(Ipv6Addr::LOCALHOST), 7070);
        assert!(authority_allowed(Some("[::1]:7070"), v6));
    }

    #[test]
    fn origin_must_resolve_to_an_allowed_host() {
        let loopback = config(IpAddr::V4(Ipv4Addr::LOCALHOST), 7070);
        assert!(origin_allowed(Some("https://127.0.0.1:7070"), loopback));
        assert!(origin_allowed(None, loopback));
        assert!(!origin_allowed(Some("http://127.0.0.1:7070"), loopback));
        assert!(!origin_allowed(Some("http://example.com:7070"), loopback));
        assert!(!origin_allowed(Some("null"), loopback));
    }
}

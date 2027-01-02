use std::collections::{HashMap, HashSet};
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

use crate::assets::{APP_JS, ICON_SVG, INDEX_HTML, LOGIN_HTML, MANIFEST, STYLES_CSS};
use crate::bridge::{CommandBridge, WebError, WebNotice};
use crate::config::WebBindConfig;
use crate::http::{Request, Response, read_request, write_response};
use crate::theme::ThemePalette;

const COOKIE_NAME: &str = "centola_web";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Read-only API routes (status, history, diff polls) must answer quickly: the
/// browser polls them continuously, so a backend that stops responding has to
/// surface as an error instead of leaving the page waiting on an open socket.
const API_READ_TIMEOUT: Duration = Duration::from_secs(15);
/// A browser tab must heartbeat its open coder sessions at least this often.
/// Browsers throttle timers in hidden tabs to roughly once a minute, so the
/// TTL leaves room for several throttled beats without dropping the hold.
const WEB_TAB_TTL: Duration = Duration::from_secs(180);
const WEB_TAB_SWEEP: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct WebSessionTab {
    repo: RepoId,
    job_id: String,
}

/// The coder session tabs currently open in the desktop app, in display order.
#[derive(Debug, Clone, Default)]
struct ActiveCoderSessions {
    sessions: Vec<String>,
    active: Option<String>,
}

/// Ordered desktop coder session tabs across every open repository.
#[derive(Debug, Clone, Default)]
struct ActiveCoderOrder {
    tabs: Vec<(RepoId, String)>,
    active: Option<(RepoId, String)>,
}

/// A browser tab connected to the web interface and the coder sessions it
/// holds open. Several browser tabs and browsers may watch the same session at
/// the same time, so a session stays held while any one of them reports it.
struct BrowserTab {
    /// Open coder sessions in this browser tab, with the last heartbeat.
    sessions: HashMap<WebSessionTab, Instant>,
    /// Sessions this tab explicitly reported closed. A late heartbeat for one
    /// of these must not reopen it, while a session whose heartbeat merely
    /// expired is restored by the tab's next heartbeat.
    closed: HashSet<WebSessionTab>,
    /// Last report from this browser tab.
    seen: Instant,
}

/// Open coder sessions tracked per browser tab id.
#[derive(Default)]
struct BrowserTabs {
    tabs: HashMap<String, BrowserTab>,
}

impl BrowserTabs {
    /// Whether any browser tab currently holds `key` open.
    fn holds(&self, key: &WebSessionTab) -> bool {
        self.tabs.values().any(|tab| tab.sessions.contains_key(key))
    }

    fn all_sessions(&self) -> Vec<WebSessionTab> {
        let mut sessions: Vec<WebSessionTab> = Vec::new();
        for tab in self.tabs.values() {
            for key in tab.sessions.keys() {
                if !sessions.contains(key) {
                    sessions.push(key.clone());
                }
            }
        }
        sessions
    }

    /// Record that a browser tab opened or closed one of its sessions. Returns
    /// the transition to notify the desktop app when the session becomes held
    /// by the first tab or released by the last one.
    fn mark(
        &mut self,
        tab_id: &str,
        key: &WebSessionTab,
        open: bool,
        now: Instant,
    ) -> Option<bool> {
        if open {
            let held_before = self.holds(key);
            let tab = self
                .tabs
                .entry(tab_id.to_owned())
                .or_insert_with(|| BrowserTab {
                    sessions: HashMap::new(),
                    closed: HashSet::new(),
                    seen: now,
                });
            tab.seen = now;
            tab.closed.remove(key);
            tab.sessions.insert(key.clone(), now);
            (!held_before).then_some(true)
        } else {
            // An unknown tab closing a session holds nothing here; a session it
            // never opened, or one already expired, needs no close notice.
            let tab = self.tabs.get_mut(tab_id)?;
            tab.seen = now;
            let removed = tab.sessions.remove(key).is_some();
            tab.closed.insert(key.clone());
            let still_held = self.holds(key);
            (removed && !still_held).then_some(false)
        }
    }

    /// Refresh a session's hold from a browser tab heartbeat. A heartbeat for a
    /// session the tab explicitly closed is stale and does not reopen it.
    /// Otherwise the heartbeat restores a hold that expired while the page
    /// still had the session open (a throttled background tab or a busy
    /// backend), and also recreates a hold for a tab the server has not seen
    /// yet (for example after a web server restart).
    fn heartbeat(&mut self, tab_id: &str, key: &WebSessionTab, now: Instant) -> Option<bool> {
        if let Some(tab) = self.tabs.get_mut(tab_id) {
            tab.seen = now;
            if tab.closed.contains(key) {
                return None;
            }
            if let Some(seen) = tab.sessions.get_mut(key) {
                *seen = now;
                return None;
            }
        }
        let held_before = self.holds(key);
        let tab = self
            .tabs
            .entry(tab_id.to_owned())
            .or_insert_with(|| BrowserTab {
                sessions: HashMap::new(),
                closed: HashSet::new(),
                seen: now,
            });
        tab.seen = now;
        tab.sessions.insert(key.clone(), now);
        (!held_before).then_some(true)
    }

    /// Drop heartbeats older than `ttl` and return the sessions that stopped
    /// being held by any browser tab.
    fn expire(&mut self, ttl: Duration, now: Instant) -> Vec<WebSessionTab> {
        let held_before = self.all_sessions();
        for tab in self.tabs.values_mut() {
            tab.sessions
                .retain(|_, seen| now.duration_since(*seen) <= ttl);
        }
        self.tabs
            .retain(|_, tab| !tab.sessions.is_empty() || now.duration_since(tab.seen) <= ttl);
        held_before
            .into_iter()
            .filter(|key| !self.holds(key))
            .collect()
    }
}

struct ServerState {
    config: WebBindConfig,
    token: String,
    bridge: CommandBridge,
    notices: Option<UnboundedSender<WebNotice>>,
    /// Open coder sessions in browser tabs, tracked per browser tab so several
    /// clients can hold the same session at once.
    tabs: Mutex<BrowserTabs>,
    /// Coder sessions open in the desktop app, mirrored so the web UI shows the
    /// same active sessions.
    active_coder_sessions: Mutex<HashMap<RepoId, ActiveCoderSessions>>,
    /// Display order of the desktop coder session tabs across every repo.
    active_coder_order: Mutex<ActiveCoderOrder>,
    /// Deadline for read-only API routes, in milliseconds.
    api_read_timeout_ms: std::sync::atomic::AtomicU64,
    /// Active theme palette pushed by the desktop app, with a version that
    /// changes whenever the palette does so browsers know to reload
    /// `/theme.css`.
    theme: Mutex<(u64, ThemePalette)>,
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

    fn mark_tab(&self, tab_id: &str, repo: RepoId, job_id: &str, open: bool) {
        let key = WebSessionTab {
            repo,
            job_id: job_id.to_owned(),
        };
        let changed = {
            let mut tabs = self.tabs.lock().unwrap_or_else(|error| error.into_inner());
            tabs.mark(tab_id, &key, open, Instant::now())
        };
        if let Some(open) = changed {
            self.notify_tab(repo, job_id, open);
        }
    }

    fn touch_tab(&self, tab_id: &str, repo: RepoId, job_id: &str) {
        let key = WebSessionTab {
            repo,
            job_id: job_id.to_owned(),
        };
        let changed = {
            let mut tabs = self.tabs.lock().unwrap_or_else(|error| error.into_inner());
            tabs.heartbeat(tab_id, &key, Instant::now())
        };
        if let Some(open) = changed {
            self.notify_tab(repo, job_id, open);
        }
    }

    fn expire_tabs(&self) -> Vec<(RepoId, String)> {
        let mut tabs = self.tabs.lock().unwrap_or_else(|error| error.into_inner());
        tabs.expire(WEB_TAB_TTL, Instant::now())
            .into_iter()
            .map(|key| (key.repo, key.job_id))
            .collect()
    }

    fn theme_snapshot(&self) -> (u64, ThemePalette) {
        *self.theme.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl ServerState {
    fn notify_sessions(&self, repo: RepoId) {
        if let Some(notices) = &self.notices {
            let _ = notices.send(WebNotice::CoderSessionsChanged { repo });
        }
    }

    fn notify_close_session(&self, repo: RepoId, job_id: &str) {
        if let Some(notices) = &self.notices {
            let _ = notices.send(WebNotice::CloseCoderSession {
                repo,
                job_id: job_id.to_owned(),
            });
        }
    }
}

/// A running coder web interface. Dropping it stops the listener.
pub struct WebServer {
    config: WebBindConfig,
    token: String,
    url: String,
    local_addr: SocketAddr,
    state: Arc<ServerState>,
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
            tabs: Mutex::new(BrowserTabs::default()),
            active_coder_sessions: Mutex::new(HashMap::new()),
            active_coder_order: Mutex::new(ActiveCoderOrder::default()),
            api_read_timeout_ms: std::sync::atomic::AtomicU64::new(
                API_READ_TIMEOUT.as_millis() as u64
            ),
            theme: Mutex::new((1, ThemePalette::default())),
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
        let state_clone = Arc::clone(&state);
        let join = tokio::spawn(async move {
            let state = state_clone;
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
            state,
            cancel,
            join: Some(join),
        })
    }

    /// Mirror the coder session tabs open in the desktop app for `repo`.
    pub fn set_active_coder_sessions(
        &self,
        repo: RepoId,
        sessions: Vec<String>,
        active: Option<String>,
    ) {
        let mut active_sessions = self
            .state
            .active_coder_sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if sessions.is_empty() && active.is_none() {
            active_sessions.remove(&repo);
        } else {
            active_sessions.insert(repo, ActiveCoderSessions { sessions, active });
        }
    }

    /// Mirror the desktop coder session tabs across all repos in display order.
    pub fn set_active_coder_order(
        &self,
        tabs: Vec<(RepoId, String)>,
        active: Option<(RepoId, String)>,
    ) {
        let mut order = self
            .state
            .active_coder_order
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        order.tabs = tabs;
        order.active = active;
    }

    pub fn config(&self) -> WebBindConfig {
        self.config
    }

    /// Publish the resolved desktop theme palette to connected browsers.
    /// Only a palette that differs from the current one bumps the version
    /// browsers poll, so repeated frames cost nothing.
    pub fn set_theme_palette(&self, palette: ThemePalette) {
        let mut theme = self
            .state
            .theme
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if theme.1 == palette {
            return;
        }
        theme.0 = theme.0.wrapping_add(1).max(1);
        theme.1 = palette;
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    /// Override the read-only API deadline. Tests use a short value so a
    /// stalled backend is observed without waiting for the production timeout.
    #[doc(hidden)]
    pub fn set_api_read_timeout(&self, timeout: Duration) {
        self.state.api_read_timeout_ms.store(
            timeout.as_millis().min(u64::MAX as u128) as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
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
    // The browser polls the API continuously, so its connections are kept open
    // and reused; a fresh TLS handshake per poll is what made the page drop the
    // backend whenever a poll queue backed up.
    let mut pending = Vec::new();
    let mut served = 0usize;
    loop {
        let request =
            match tokio::time::timeout(REQUEST_TIMEOUT, read_request(&mut stream, &mut pending))
                .await
            {
                Ok(Ok(Some(request))) => request,
                Ok(Ok(None)) => return Ok(()),
                Ok(Err(crate::http::HttpError::BadRequest(message))) => {
                    let response = Response::error(400, message);
                    let _ = tokio::time::timeout(
                        REQUEST_TIMEOUT,
                        write_response(&mut stream, response, false),
                    )
                    .await;
                    let _ = stream.shutdown().await;
                    return Ok(());
                }
                Ok(Err(crate::http::HttpError::TooLarge)) => {
                    let response = Response::error(413, "request is too large");
                    let _ = tokio::time::timeout(
                        REQUEST_TIMEOUT,
                        write_response(&mut stream, response, false),
                    )
                    .await;
                    let _ = stream.shutdown().await;
                    return Ok(());
                }
                Ok(Err(crate::http::HttpError::Io(error))) => {
                    // A connection dropped while idle between polls is normal;
                    // only report errors while a request was actually arriving.
                    if served > 0 && pending.is_empty() {
                        return Ok(());
                    }
                    return Err(error);
                }
                Err(_) => {
                    // An idle keep-alive connection simply goes away; a request
                    // that stalled halfway still gets its timeout answer.
                    if served > 0 && pending.is_empty() {
                        let _ = stream.shutdown().await;
                        return Ok(());
                    }
                    let response = Response::error(408, "request timed out");
                    let _ = tokio::time::timeout(
                        REQUEST_TIMEOUT,
                        write_response(&mut stream, response, false),
                    )
                    .await;
                    let _ = stream.shutdown().await;
                    return Ok(());
                }
            };
        let keep_alive = request.wants_keep_alive();
        let response = route(&state, request).await;
        tokio::time::timeout(
            REQUEST_TIMEOUT,
            write_response(&mut stream, response, keep_alive),
        )
        .await??;
        served += 1;
        if !keep_alive {
            let _ = stream.shutdown().await;
            return Ok(());
        }
    }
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
        ("GET", "/theme.css") => Response::css_owned(state.theme_snapshot().1.css()),
        ("GET", "/manifest.webmanifest") => Response::manifest(MANIFEST),
        ("GET", "/icon.svg") => Response::svg(ICON_SVG),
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
    } else if matches!(error, WebError::Timeout) {
        body["code"] = json!("timeout");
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
    /// Stable id of the browser tab reporting. Requests without one (older
    /// clients) share a single anonymous tab.
    #[serde(default)]
    tab_id: Option<String>,
    #[serde(default)]
    open: Option<bool>,
    #[serde(default)]
    heartbeat: bool,
}

const DEFAULT_TAB_ID: &str = "";
const MAX_TAB_ID_LEN: usize = 128;

fn tab_id(value: Option<&str>) -> Result<String, WebError> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(DEFAULT_TAB_ID.to_owned());
    };
    if value.len() > MAX_TAB_ID_LEN {
        return Err(WebError::InvalidInput(
            "browser tab id is too long".to_owned(),
        ));
    }
    Ok(value.to_owned())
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

    // Read-only routes answer from in-memory state or a short git call, and the
    // browser polls them continuously. Bounding them keeps a stalled backend
    // from freezing the page on an unanswered request.
    let bounded = matches!(
        parts.as_slice(),
        ["state"]
            | ["theme"]
            | ["repos"]
            | ["coder", "active-sessions"]
            | ["repos", _, "coder", "sessions"]
            | ["repos", _, "coder", "sessions", _]
            | ["repos", _, "coder", "sessions", _, "history"]
            | ["repos", _, "coder", "sessions", _, "diff"]
            | ["repos", _, "coder", "saved-sessions"]
    );
    if method == "GET" && bounded {
        let timeout = Duration::from_millis(
            state
                .api_read_timeout_ms
                .load(std::sync::atomic::Ordering::Relaxed),
        );
        return match tokio::time::timeout(timeout, dispatch_api_route(state, request, &parts)).await
        {
            Ok(result) => result,
            Err(_) => Err(WebError::Timeout),
        };
    }
    dispatch_api_route(state, request, &parts).await
}

async fn dispatch_api_route(
    state: &ServerState,
    request: &Request,
    parts: &[&str],
) -> Result<Response, WebError> {
    let method = request.method.as_str();

    match parts {
        ["theme"] if method == "GET" => {
            let (version, palette) = state.theme_snapshot();
            Ok(Response::json(
                200,
                &json!({ "themeVersion": version, "theme": palette }),
            ))
        }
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
            let (theme_version, theme) = state.theme_snapshot();
            Ok(Response::json(
                200,
                &json!({
                    "settings": settings,
                    "repos": repos,
                    "theme": theme,
                    "themeVersion": theme_version,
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
        ["coder", "active-sessions"] if method == "GET" => {
            let order = state
                .active_coder_order
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            let tabs: Vec<_> = order
                .tabs
                .iter()
                .map(|(repo, job_id)| json!({ "repoId": repo, "jobId": job_id }))
                .collect();
            let active = order
                .active
                .as_ref()
                .map(|(repo, job_id)| json!({ "repoId": repo, "jobId": job_id }));
            Ok(Response::json(
                200,
                &json!({ "tabs": tabs, "active": active }),
            ))
        }
        ["repos", repo, "coder", "active-sessions"] if method == "GET" => {
            let repo = repo_id(repo)?;
            let active = state
                .active_coder_sessions
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .get(&repo)
                .cloned()
                .unwrap_or_default();
            Ok(Response::json(
                200,
                &json!({
                    "sessions": active.sessions,
                    "active": active.active,
                }),
            ))
        }
        ["repos", repo, "coder", "saved-sessions"] if method == "GET" => {
            let repo = repo_id(repo)?;
            Ok(command_result_response(
                state
                    .bridge
                    .execute(Command::ListSavedSessions { repo })
                    .await?,
            ))
        }
        ["repos", repo, "coder", "saved-sessions", id] if method == "DELETE" => {
            let repo = repo_id(repo)?;
            let id = id.to_string();
            if id.is_empty() {
                return Err(WebError::InvalidInput("session id is required".to_owned()));
            }
            let result = state
                .bridge
                .execute(Command::DeleteSavedSession { repo, id })
                .await?;
            state.notify_sessions(repo);
            Ok(command_result_response(result))
        }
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
                            // The web composer has no base ref field; sessions
                            // always start from the default base (HEAD).
                            base_ref: None,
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
        ("diff", "GET") => Command::AgentDiff {
            repo,
            job_id: job_id.to_owned(),
        },
        ("tab", "POST") => {
            let body: TabRequest = json_body(request)?;
            let tab_id = tab_id(body.tab_id.as_deref())?;
            if body.heartbeat {
                state.touch_tab(&tab_id, repo, job_id);
            } else {
                state.mark_tab(&tab_id, repo, job_id, body.open.unwrap_or(true));
            }
            return Ok(Response::json(200, &json!({ "ok": true })));
        }
        ("close", "POST") => {
            // Closing a session tab is a desktop UI action (it keeps the saved
            // session and worktree), so notify the desktop instead of
            // discarding the job.
            state.notify_close_session(repo, job_id);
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
    fn several_browser_tabs_share_a_session_hold_until_the_last_one_closes() {
        let repo = RepoId(1);
        let key = WebSessionTab {
            repo,
            job_id: "agent-1".to_owned(),
        };
        let mut tabs = BrowserTabs::default();
        let now = Instant::now();

        // The first browser tab acquires the hold, a second one watching the
        // same session does not notify again, and the desktop app keeps the
        // session open while either browser still has it.
        assert_eq!(tabs.mark("client-a", &key, true, now), Some(true));
        assert_eq!(tabs.mark("client-b", &key, true, now), None);
        assert_eq!(tabs.mark("client-a", &key, false, now), None);
        assert!(
            tabs.holds(&key),
            "the second client still holds the session"
        );
        // Only closing it in the last browser tab releases the hold.
        assert_eq!(tabs.mark("client-b", &key, false, now), Some(false));
        assert!(!tabs.holds(&key));
    }

    #[test]
    fn heartbeats_keep_one_client_hold_alive_and_never_resurrect_a_closed_tab() {
        let repo = RepoId(1);
        let key = WebSessionTab {
            repo,
            job_id: "agent-1".to_owned(),
        };
        let mut tabs = BrowserTabs::default();
        let start = Instant::now();
        assert_eq!(tabs.mark("client-a", &key, true, start), Some(true));
        assert_eq!(tabs.mark("client-b", &key, true, start), None);

        // client-a heartbeats past the TTL, so only client-b's hold expires.
        let later = start + WEB_TAB_TTL + Duration::from_secs(1);
        assert_eq!(tabs.heartbeat("client-a", &key, later), None);
        assert!(tabs.expire(WEB_TAB_TTL, later).is_empty());
        assert!(tabs.holds(&key));

        // Once client-a stops heartbeating too, the session is released even
        // though client-a closed it earlier and never reported again.
        let expired = tabs.expire(WEB_TAB_TTL, later + WEB_TAB_TTL + Duration::from_secs(1));
        assert_eq!(expired, vec![key.clone()]);
        assert!(!tabs.holds(&key));

        // A late heartbeat from the expired tab rebuilds the hold (it may have
        // been sent before the tab's close report reached the server), while a
        // heartbeat from a tab known to have closed the session does not.
        assert_eq!(
            tabs.heartbeat("client-c", &key, later + WEB_TAB_TTL),
            Some(true)
        );
        assert_eq!(
            tabs.mark("client-c", &key, false, later + WEB_TAB_TTL),
            Some(false)
        );
        assert_eq!(tabs.heartbeat("client-c", &key, later + WEB_TAB_TTL), None);
        assert!(!tabs.holds(&key));
    }

    #[test]
    fn a_heartbeat_restores_a_hold_that_expired_while_the_tab_stayed_open() {
        let repo = RepoId(1);
        let key = WebSessionTab {
            repo,
            job_id: "agent-1".to_owned(),
        };
        let other = WebSessionTab {
            repo,
            job_id: "agent-2".to_owned(),
        };
        let mut tabs = BrowserTabs::default();
        let start = Instant::now();
        assert_eq!(tabs.mark("client-a", &key, true, start), Some(true));
        assert_eq!(tabs.mark("client-a", &other, true, start), Some(true));

        // The session's heartbeat expired while the page still had it open, and
        // the tab itself stayed known through a heartbeat for another session
        // (a background-throttled tab or a busy backend).
        let later = start + WEB_TAB_TTL + Duration::from_secs(1);
        assert_eq!(tabs.heartbeat("client-a", &other, later), None);
        assert_eq!(tabs.expire(WEB_TAB_TTL, later), vec![key.clone()]);
        assert!(!tabs.holds(&key));

        // Once heartbeats resume, the page's open session is held again and the
        // desktop is told to keep its sandbox alive instead of leaving it dead
        // for the rest of the page's lifetime.
        assert_eq!(tabs.heartbeat("client-a", &key, later), Some(true));
        assert!(tabs.holds(&key));
        assert_eq!(tabs.heartbeat("client-a", &key, later), None);
        assert!(tabs.holds(&key));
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

use super::*;
use git_centola_web::{CommandBridge, WebBindConfig, WebNotice, WebServer, generate_token};
use std::path::Path;

const MAX_WEB_NOTICES_PER_FRAME: usize = 128;
/// Upper bound on how many command completions may sit in the forwarder's
/// backlog at once. Background status/log/change events are coalesced above
/// this cap; command completions are preserved unless the user has stopped
/// draining the UI for far longer than any frame.
const MAX_UI_BACKLOG: usize = 1024;
const MAX_CRITICAL_BACKLOG: usize = 4096;

/// Forward dispatcher events to the desktop UI while resolving web requests.
///
/// Browser requests go through the same serial dispatcher as desktop commands,
/// and the desktop UI drains its bounded event channel only once per frame. If
/// the UI is busy rendering a large agent response it stops draining, so this
/// forwarder must keep draining the dispatcher channel and answering web
/// requests even while the UI channel has no room. Waiting for a UI slot and
/// draining the dispatcher channel are multiplexed below; otherwise the
/// dispatcher blocks sending events, and the browser stops getting answers.
/// Coalesce idempotent background events once the UI backlog is over its cap.
/// Command completions/failures are never dropped because the desktop UI needs
/// them to clear pending requests and settle loading states.
fn push_backlog_event(backlog: &mut std::collections::VecDeque<Event>, event: Event) {
    use git_centola_types::Event;
    let coalescible = matches!(
        &event,
        Event::RepoChanged { .. }
            | Event::ActivityChanged { .. }
            | Event::Progress { .. }
            | Event::Log { .. }
    );
    if coalescible && backlog.len() >= MAX_UI_BACKLOG {
        match event {
            Event::RepoChanged { repo } => {
                if !backlog.iter().any(
                    |queued| matches!(queued, Event::RepoChanged { repo: queued_repo } if *queued_repo == repo),
                ) {
                    backlog.push_back(Event::RepoChanged { repo });
                }
            }
            // The latest activity snapshot supersedes older queued snapshots.
            Event::ActivityChanged { activity } => {
                backlog.retain(|queued| !matches!(queued, Event::ActivityChanged { .. }));
                backlog.push_back(Event::ActivityChanged { activity });
            }
            Event::Progress { .. } | Event::Log { .. } => {}
            _ => backlog.push_back(event),
        }
        return;
    }
    if !coalescible && backlog.len() >= MAX_CRITICAL_BACKLOG {
        // The UI has not drained a single frame's worth of critical events in
        // minutes. Drop the oldest completion rather than grow memory forever;
        // the UI reconciles pending requests when their commands report again.
        if let Some(index) = backlog.iter().position(|queued| {
            !matches!(
                queued,
                Event::CommandCompleted { .. } | Event::CommandFailed { .. }
            )
        }) {
            backlog.remove(index);
        } else {
            backlog.pop_front();
        }
    }
    backlog.push_back(event);
}

pub(super) async fn forward_dispatch_events(
    mut dispatch_rx: mpsc::Receiver<Event>,
    bridge: CommandBridge,
    ui_events: EventChannel,
) {
    let mut backlog: std::collections::VecDeque<Event> = std::collections::VecDeque::new();
    let mut source_closed = false;
    loop {
        if backlog.is_empty() {
            if source_closed {
                break;
            }
            match dispatch_rx.recv().await {
                Some(event) => {
                    bridge.publish(&event);
                    push_backlog_event(&mut backlog, event);
                    continue;
                }
                None => break,
            }
        }
        tokio::select! {
            permit = ui_events.reserve() => {
                let Ok(permit) = permit else {
                    break;
                };
                if let Some(event) = backlog.pop_front() {
                    ui_events.deliver(permit, event);
                }
            }
            event = dispatch_rx.recv(), if !source_closed => match event {
                Some(event) => {
                    bridge.publish(&event);
                    push_backlog_event(&mut backlog, event);
                }
                None => source_closed = true,
            },
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct WebInterfaceStatus {
    pub running: bool,
    pub url: String,
    pub error: Option<String>,
    pub pending: Option<String>,
}

/// An in-flight web server start or background listener shutdown, polled from
/// the UI frame so neither can block the egui thread.
enum WebPending {
    Starting {
        config: WebBindConfig,
        token: String,
        receiver: tokio::sync::oneshot::Receiver<Result<WebServer, String>>,
    },
    Stopping {
        receiver: tokio::sync::oneshot::Receiver<()>,
    },
}

#[derive(Default)]
pub(super) struct WebInterface {
    bridge: Option<CommandBridge>,
    server: Option<WebServer>,
    status: WebInterfaceStatus,
    /// Start/stop operation waiting for the runtime, polled non-blockingly.
    pending: Option<WebPending>,
    /// Last failed start target, so a reconcile pass does not retry in a loop.
    failed_start: Option<(WebBindConfig, String)>,
    /// The coder agent settings last seen, so a token change can restart the
    /// web interface without waiting for a settings round trip.
    settings: git_centola_types::PublicAgentSettings,
    /// The access token known to the app. Public settings only report whether
    /// a token is saved, so the app remembers the actual token itself.
    token: String,
    notices_tx: Option<mpsc::UnboundedSender<WebNotice>>,
    notices_rx: Option<mpsc::UnboundedReceiver<WebNotice>>,
    /// Cross-process sandbox holds for coder sessions open in browser tabs.
    web_tab_holds: std::collections::HashMap<
        (PathBuf, String),
        git_centola_backend::agent::sandbox::OpenSessionHold,
    >,
    /// Last active coder session tabs pushed to the web server per repo.
    active_coder_sessions: std::collections::BTreeMap<RepoId, (Vec<String>, Option<String>)>,
    /// Last ordered desktop coder session tabs pushed across all repos.
    active_coder_order: Vec<(RepoId, String)>,
    /// Desktop active coder tab across repos, mirrored to the web server.
    active_coder_tab: Option<(RepoId, String)>,
    /// Directory holding the self-signed TLS certificate and key.
    cert_dir: PathBuf,
    /// Last resolved desktop palette pushed to the web server, so a stable
    /// theme does not re-lock the server mutex every frame.
    theme_palette: Option<git_centola_web::ThemePalette>,
}

impl WebInterface {
    pub(super) fn shutdown(&mut self) {
        if let Some(mut server) = self.server.take() {
            server.shutdown();
        }
    }

    pub(super) fn set_token(&mut self, token: impl Into<String>) {
        self.token = token.into().trim().to_owned();
    }

    pub(super) fn new(
        bridge: CommandBridge,
        notices_tx: mpsc::UnboundedSender<WebNotice>,
        notices_rx: mpsc::UnboundedReceiver<WebNotice>,
        cert_dir: PathBuf,
    ) -> Self {
        WebInterface {
            bridge: Some(bridge),
            server: None,
            status: WebInterfaceStatus::default(),
            pending: None,
            failed_start: None,
            settings: git_centola_types::PublicAgentSettings::default(),
            token: String::new(),
            notices_tx: Some(notices_tx),
            notices_rx: Some(notices_rx),
            web_tab_holds: std::collections::HashMap::new(),
            active_coder_sessions: std::collections::BTreeMap::new(),
            active_coder_order: Vec::new(),
            active_coder_tab: None,
            cert_dir,
            theme_palette: None,
        }
    }
}

impl CentolaApp {
    pub(in crate::app) fn configure_web_interface(
        &mut self,
        settings: &git_centola_types::PublicAgentSettings,
    ) {
        self.web.settings = settings.clone();
        let desired = settings.web_enabled.then_some(WebBindConfig {
            bind_ip: settings.web_bind_ip,
            port: settings.web_port,
        });
        if desired.is_some() && self.web.token.is_empty() {
            self.generate_web_token();
        }
        if self
            .web
            .failed_start
            .as_ref()
            .is_some_and(|(config, token)| desired != Some(*config) || *token != self.web.token)
        {
            self.web.failed_start = None;
        }
        self.reconcile_web_interface();
    }

    /// Advance the non-blocking web server lifecycle. Returns `true` while a
    /// start or stop is still in flight so the frame loop can schedule a wake.
    pub(in crate::app) fn pump_web_interface(&mut self) -> bool {
        self.reconcile_web_interface();
        self.web.pending.is_some()
    }

    /// Whether a running listener satisfies the requested bind config. A
    /// requested ephemeral port (`0`) is satisfied by whichever port the server
    /// actually bound.
    fn web_config_matches(active: WebBindConfig, desired: Option<WebBindConfig>) -> bool {
        let Some(desired) = desired else {
            return false;
        };
        active.bind_ip == desired.bind_ip && (active.port == desired.port || desired.port == 0)
    }

    fn reconcile_web_interface(&mut self) {
        let mut start_result: Option<(WebBindConfig, String, Result<WebServer, String>)> = None;
        let mut stop_finished = false;
        if let Some(pending) = self.web.pending.as_mut() {
            match pending {
                WebPending::Starting {
                    config,
                    token,
                    receiver,
                } => match receiver.try_recv() {
                    Ok(result) => {
                        start_result = Some((*config, token.clone(), result));
                    }
                    Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                        start_result = Some((
                            *config,
                            token.clone(),
                            Err("web interface start task ended".to_owned()),
                        ));
                    }
                    Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {}
                },
                WebPending::Stopping { receiver } => match receiver.try_recv() {
                    Ok(()) | Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                        stop_finished = true;
                    }
                    Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {}
                },
            }
        }
        if start_result.is_some() || stop_finished {
            self.web.pending = None;
        }
        if let Some((config, token, result)) = start_result {
            match result {
                Ok(server) => {
                    self.web.status = WebInterfaceStatus {
                        running: true,
                        url: server.url().to_owned(),
                        error: None,
                        pending: None,
                    };
                    self.web.server = Some(server);
                    if let Some(palette) = self.web.theme_palette
                        && let Some(server) = self.web.server.as_ref()
                    {
                        server.set_theme_palette(palette);
                    }
                    self.web.failed_start = None;
                    // Push the open desktop tabs to the fresh server.
                    self.web.active_coder_sessions.clear();
                    self.web.active_coder_order.clear();
                    self.web.active_coder_tab = None;
                }
                Err(error) => {
                    self.web.failed_start = Some((config, token));
                    self.web.status = WebInterfaceStatus {
                        running: false,
                        url: String::new(),
                        error: Some(error),
                        pending: None,
                    };
                }
            }
        }

        let token = self.web.token.clone();
        let desired = self.web.settings.web_enabled.then_some(WebBindConfig {
            bind_ip: self.web.settings.web_bind_ip,
            port: self.web.settings.web_port,
        });
        if self.web.pending.is_some() {
            if self.web.status.pending.is_none() {
                self.web.status.pending = Some(match self.web.pending {
                    Some(WebPending::Stopping { .. }) => "Stopping web interface…".to_owned(),
                    _ => "Starting web interface…".to_owned(),
                });
            }
            self.web.status.running = false;
            self.web.status.url.clear();
            self.web.status.error = None;
            self.sync_web_status_to_dialog();
            return;
        }

        if let Some(server) = self.web.server.as_ref() {
            if Self::web_config_matches(server.config(), desired) && server.token() == token {
                self.web.status = WebInterfaceStatus {
                    running: true,
                    url: server.url().to_owned(),
                    error: None,
                    pending: None,
                };
                self.web.failed_start = None;
                self.sync_web_status_to_dialog();
                return;
            }
            let Some(mut server) = self.web.server.take() else {
                return;
            };
            if let Some(runtime) = self.runtime.as_ref() {
                let (sender, receiver) = tokio::sync::oneshot::channel();
                runtime.spawn(async move {
                    server.wait_shutdown().await;
                    let _ = sender.send(());
                });
                self.web.pending = Some(WebPending::Stopping { receiver });
                self.web.status = WebInterfaceStatus {
                    running: false,
                    url: String::new(),
                    error: None,
                    pending: Some("Stopping web interface…".to_owned()),
                };
                self.sync_web_status_to_dialog();
                return;
            }
            server.shutdown();
        }

        let Some(config) = desired else {
            self.web.status = WebInterfaceStatus::default();
            self.web.failed_start = None;
            self.sync_web_status_to_dialog();
            return;
        };
        if self
            .web
            .failed_start
            .as_ref()
            .is_some_and(|(failed, failed_token)| {
                *failed == config && *failed_token == self.web.token
            })
        {
            // Keep showing the last start failure instead of retrying every frame.
            self.sync_web_status_to_dialog();
            return;
        }
        if token.is_empty() {
            self.web.status = WebInterfaceStatus {
                running: false,
                url: String::new(),
                error: Some("no access token could be generated".to_owned()),
                pending: None,
            };
            self.sync_web_status_to_dialog();
            return;
        }
        let Some(bridge) = self.web.bridge.clone() else {
            self.web.status.error = Some("the web interface bridge is not initialized".to_owned());
            self.sync_web_status_to_dialog();
            return;
        };
        let Some(runtime) = self.runtime.as_ref() else {
            self.web.status.error = Some("the application runtime is not available".to_owned());
            self.sync_web_status_to_dialog();
            return;
        };
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let start_config = config;
        let start_token = token.clone();
        let notices = self.web.notices_tx.clone();
        let cert_dir = self.web.cert_dir.clone();
        runtime.spawn(async move {
            let result = WebServer::start(start_config, start_token, bridge, notices, &cert_dir)
                .await
                .map_err(|error| error.to_string());
            let _ = sender.send(result);
        });
        self.web.pending = Some(WebPending::Starting {
            config: start_config,
            token,
            receiver,
        });
        self.web.status = WebInterfaceStatus {
            running: false,
            url: String::new(),
            error: None,
            pending: Some("Starting web interface…".to_owned()),
        };
        self.sync_web_status_to_dialog();
    }

    /// Generate a fresh coder web access token and save it. The web interface
    /// never asks for a token in a dialog: enabling it without a saved token
    /// generates one, and the user can replace it in Settings or regenerate it.
    fn generate_web_token(&mut self) {
        match generate_token() {
            Ok(token) => {
                self.web.set_token(token.clone());
                self.dialogs.settings.coder_web_token_status = "Access token generated.".to_owned();
                self.send(Command::UpdateSettings {
                    patch: Box::new(SettingsPatch {
                        agent: Some(git_centola_types::AgentSettingsPatch {
                            web_token: Some(token),
                            ..git_centola_types::AgentSettingsPatch::default()
                        }),
                        ..SettingsPatch::default()
                    }),
                });
            }
            Err(error) => {
                self.dialogs.settings.coder_web_token_status =
                    format!("Could not generate a token: {error}");
            }
        }
    }

    /// Save a manually entered or generated coder web access token, persist it
    /// in the settings, and restart the web interface with it.
    pub(in crate::app) fn save_web_token(&mut self, token: String) {
        let token = token.trim().to_owned();
        if token.is_empty() {
            return;
        }
        self.web.set_token(token.clone());
        self.dialogs.settings.coder_web_has_token = true;
        self.dialogs.settings.coder_web_token.clear();
        self.dialogs.settings.coder_web_token_status = "Access token saved.".to_owned();
        let mut settings = self.web.settings.clone();
        settings.has_web_token = true;
        self.configure_web_interface(&settings);
        self.send(Command::UpdateSettings {
            patch: Box::new(SettingsPatch {
                agent: Some(git_centola_types::AgentSettingsPatch {
                    web_token: Some(token),
                    ..git_centola_types::AgentSettingsPatch::default()
                }),
                ..SettingsPatch::default()
            }),
        });
    }

    /// Generate a fresh coder web access token and save it.
    pub(in crate::app) fn regenerate_web_token(&mut self) {
        match generate_token() {
            Ok(token) => self.save_web_token(token),
            Err(error) => {
                self.dialogs.settings.coder_web_token_status =
                    format!("Could not generate a token: {error}");
            }
        }
    }

    pub(in crate::app) fn sync_web_status_to_dialog(&mut self) {
        let status = &self.web.status;
        let text = if status.running {
            format!(
                "Web interface is running at {}. Open the URL with its token to sign in.",
                status.url
            )
        } else if let Some(error) = &status.error {
            format!("Web interface failed to start: {error}")
        } else if let Some(pending) = &status.pending {
            pending.clone()
        } else {
            "Web interface is off.".to_owned()
        };
        self.dialogs.settings.coder_web_url = if status.running {
            status.url.clone()
        } else {
            String::new()
        };
        self.dialogs.settings.coder_web_has_token = !self.web.token.trim().is_empty();
        self.dialogs.settings.coder_web_runtime_status = text;
    }

    /// Push the active desktop palette to the coder web UI whenever it changes,
    /// including when `Theme::System` follows the OS light/dark setting.
    pub(in crate::app) fn sync_web_theme_palette(&mut self, palette: &crate::theme::Palette) {
        let web_palette = crate::theme::web_theme(palette);
        if self.web.theme_palette == Some(web_palette) {
            return;
        }
        self.web.theme_palette = Some(web_palette);
        if let Some(server) = self.web.server.as_ref() {
            server.set_theme_palette(web_palette);
        }
    }

    /// Mirror the coder session tabs open in the desktop app to the web server
    /// so the browser UI lists the same active sessions.
    pub(in crate::app) fn sync_web_active_coder_sessions(&mut self) {
        let mut order: Vec<(RepoId, String)> = Vec::new();
        let mut active_tab: Option<(RepoId, String)> = None;
        for key in self.coder.session_order() {
            let Some(index) = self.coder.index_of_key(key) else {
                continue;
            };
            let Some(session) = self.coder.sessions.get(index) else {
                continue;
            };
            let Some(job_id) = session
                .coder
                .as_ref()
                .and_then(|agent| agent.jobs.first())
                .map(|job| job.id.clone())
            else {
                continue;
            };
            let tab = (session.repo, job_id);
            if self.coder.active == Some(index) {
                active_tab = Some(tab.clone());
            }
            if !order.contains(&tab) {
                order.push(tab);
            }
        }
        let mut desired: std::collections::BTreeMap<RepoId, (Vec<String>, Option<String>)> =
            std::collections::BTreeMap::new();
        for (repo, job_id) in &order {
            let entry = desired.entry(*repo).or_default();
            if !entry.0.contains(job_id) {
                entry.0.push(job_id.clone());
            }
        }
        if let Some((repo, job_id)) = &active_tab
            && let Some(entry) = desired.get_mut(repo)
        {
            entry.1 = Some(job_id.clone());
        }
        let repos: Vec<RepoId> = desired
            .keys()
            .chain(self.web.active_coder_sessions.keys())
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        for repo in repos {
            let next = desired.remove(&repo).unwrap_or_default();
            if self.web.active_coder_sessions.get(&repo) == Some(&next) {
                continue;
            }
            self.web.active_coder_sessions.insert(repo, next.clone());
            if let Some(server) = self.web.server.as_ref() {
                server.set_active_coder_sessions(repo, next.0, next.1);
            }
        }
        if self.web.active_coder_order != order || self.web.active_coder_tab != active_tab {
            self.web.active_coder_order = order.clone();
            self.web.active_coder_tab = active_tab.clone();
            if let Some(server) = self.web.server.as_ref() {
                server.set_active_coder_order(order, active_tab);
            }
        }
    }

    /// Drain browser notices for this frame, returning whether more notices
    /// were left for the next frame.
    pub(in crate::app) fn drain_web_notices(&mut self) -> bool {
        let mut repos = Vec::new();
        let mut tab_changes = Vec::new();
        let mut closes = Vec::new();
        let mut more = false;
        if let Some(receiver) = self.web.notices_rx.as_mut() {
            let mut drained = 0usize;
            loop {
                if drained >= MAX_WEB_NOTICES_PER_FRAME {
                    more = true;
                    break;
                }
                let Ok(notice) = receiver.try_recv() else {
                    break;
                };
                drained += 1;
                match notice {
                    WebNotice::CoderSessionsChanged { repo } => {
                        if !repos.contains(&repo) {
                            repos.push(repo);
                        }
                    }
                    WebNotice::CoderSessionTab { repo, job_id, open } => {
                        tab_changes.push((repo, job_id, open));
                    }
                    WebNotice::CloseCoderSession { repo, job_id } => {
                        closes.push((repo, job_id));
                    }
                }
            }
        }
        for (repo, job_id, open) in tab_changes {
            if let Some(path) = self.repo_path_for(repo) {
                self.set_web_session_tab(&path, &job_id, open);
            }
        }
        for (repo, job_id) in closes {
            let index = self.coder.sessions.iter().position(|session| {
                session.repo == repo
                    && session
                        .coder
                        .as_ref()
                        .is_some_and(|agent| agent.jobs.iter().any(|job| job.id == job_id))
            });
            if let Some(index) = index {
                self.close_coder_session(index);
            }
        }
        for repo in repos {
            self.send_with(
                Command::ListAgentSessions { repo },
                Some(PendingTarget::CoderJobList { repo }),
            );
        }
        more
    }

    /// Acquire or release the sandbox hold for a coder session open in the
    /// browser interface. Releasing the last hold triggers inactive cleanup.
    pub(in crate::app) fn set_web_session_tab(
        &mut self,
        repo_path: &Path,
        job_id: &str,
        open: bool,
    ) {
        let key = (repo_path.to_path_buf(), job_id.to_owned());
        if open {
            self.web.web_tab_holds.entry(key).or_insert_with(|| {
                git_centola_backend::agent::sandbox::hold_open_session_tab(repo_path, job_id)
            });
        } else if self.web.web_tab_holds.remove(&key).is_some() {
            self.send(Command::StopSandboxContainers { remove: false });
        }
    }
}

use super::*;
use git_centola_web::{CommandBridge, WebBindConfig, WebNotice, WebServer, generate_token};
use std::path::Path;

/// Forward dispatcher events to the desktop UI while resolving web requests.
///
/// Browser requests go through the same serial dispatcher as desktop commands,
/// and the desktop UI drains its bounded event channel only once per frame. If
/// the UI is busy rendering a large agent response it stops draining, so this
/// forwarder must keep draining the dispatcher channel and answering web
/// requests even while the UI channel has no room. Waiting for a UI slot and
/// draining the dispatcher channel are multiplexed below; otherwise the
/// dispatcher blocks sending events, and the browser stops getting answers.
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
                    backlog.push_back(event);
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
                    backlog.push_back(event);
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
}

#[derive(Default)]
pub(super) struct WebInterface {
    bridge: Option<CommandBridge>,
    server: Option<WebServer>,
    status: WebInterfaceStatus,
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
            settings: git_centola_types::PublicAgentSettings::default(),
            token: String::new(),
            notices_tx: Some(notices_tx),
            notices_rx: Some(notices_rx),
            web_tab_holds: std::collections::HashMap::new(),
            active_coder_sessions: std::collections::BTreeMap::new(),
            active_coder_order: Vec::new(),
            active_coder_tab: None,
            cert_dir,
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
        let token = self.web.token.clone();
        let running = self
            .web
            .server
            .as_ref()
            .is_some_and(|server| server.token() == token);
        if running && self.web.server.as_ref().map(WebServer::config) == desired {
            self.sync_web_status_to_dialog();
            return;
        }
        self.stop_web_server();
        self.web.status = WebInterfaceStatus::default();
        let Some(config) = desired else {
            self.sync_web_status_to_dialog();
            return;
        };
        if token.is_empty() {
            self.web.status = WebInterfaceStatus {
                running: false,
                url: String::new(),
                error: Some("no access token could be generated".to_owned()),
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
        match runtime.block_on(WebServer::start(
            config,
            token,
            bridge,
            self.web.notices_tx.clone(),
            &self.web.cert_dir,
        )) {
            Ok(server) => {
                self.web.status = WebInterfaceStatus {
                    running: true,
                    url: server.url().to_owned(),
                    error: None,
                };
                self.web.server = Some(server);
                // Push the open desktop coder tabs to the fresh server.
                self.web.active_coder_sessions.clear();
                self.web.active_coder_order.clear();
                self.web.active_coder_tab = None;
            }
            Err(error) => {
                self.web.status = WebInterfaceStatus {
                    running: false,
                    url: String::new(),
                    error: Some(error.to_string()),
                };
            }
        }
        self.sync_web_status_to_dialog();
    }

    /// Stop the running web interface and wait for the listener to close, so a
    /// restart (a new token, port, or bind address) can reuse the same address.
    fn stop_web_server(&mut self) {
        let Some(mut server) = self.web.server.take() else {
            return;
        };
        if let Some(runtime) = self.runtime.as_ref() {
            runtime.block_on(server.wait_shutdown());
        } else {
            server.shutdown();
        }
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

    pub(in crate::app) fn drain_web_notices(&mut self) {
        let mut repos = Vec::new();
        let mut tab_changes = Vec::new();
        let mut closes = Vec::new();
        if let Some(receiver) = self.web.notices_rx.as_mut() {
            while let Ok(notice) = receiver.try_recv() {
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

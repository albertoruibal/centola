use super::*;
use git_centola_web::{CommandBridge, WebBindConfig, WebNotice, WebServer, generate_token};
use std::path::Path;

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

    pub(in crate::app) fn drain_web_notices(&mut self) {
        let mut repos = Vec::new();
        let mut tab_changes = Vec::new();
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
                }
            }
        }
        for (repo, job_id, open) in tab_changes {
            if let Some(path) = self.repo_path_for(repo) {
                self.set_web_session_tab(&path, &job_id, open);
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

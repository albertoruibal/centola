use super::*;
use git_centola_web::{CommandBridge, WebBindConfig, WebNotice, WebServer, generate_token};

#[derive(Debug, Default)]
pub(super) struct WebInterfaceStatus {
    pub running: bool,
    pub url: String,
    pub error: Option<String>,
    /// The web interface is enabled but there is no access token yet.
    pub token_prompted: bool,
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
    ) -> Self {
        WebInterface {
            bridge: Some(bridge),
            server: None,
            status: WebInterfaceStatus::default(),
            settings: git_centola_types::PublicAgentSettings::default(),
            token: String::new(),
            notices_tx: Some(notices_tx),
            notices_rx: Some(notices_rx),
        }
    }
}

impl CentolaApp {
    pub(in crate::app) fn configure_web_interface(
        &mut self,
        settings: &git_centola_types::PublicAgentSettings,
    ) {
        self.web.settings = settings.clone();
        let token = self.web.token.trim().to_owned();
        if settings.web_enabled && token.is_empty() {
            self.stop_web_server();
            self.web.status = WebInterfaceStatus {
                token_prompted: true,
                ..WebInterfaceStatus::default()
            };
            self.prompt_web_token();
            self.sync_web_status_to_dialog();
            return;
        }
        let desired = settings.web_enabled.then_some(WebBindConfig {
            bind_ip: settings.web_bind_ip,
            port: settings.web_port,
        });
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
        )) {
            Ok(server) => {
                self.web.status = WebInterfaceStatus {
                    running: true,
                    url: server.url().to_owned(),
                    error: None,
                    token_prompted: false,
                };
                self.web.server = Some(server);
            }
            Err(error) => {
                self.web.status = WebInterfaceStatus {
                    running: false,
                    url: String::new(),
                    error: Some(error.to_string()),
                    token_prompted: false,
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

    /// Ask for the coder web access token when the web interface is enabled
    /// but no token has been saved yet.
    pub(in crate::app) fn prompt_web_token(&mut self) {
        if self.dialogs.prompt.open {
            return;
        }
        self.dialogs.prompt.start(
            "Coder web access token",
            "Enter the access token for the coder web interface.",
            String::new(),
            PromptIntent::WebToken,
        );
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
        self.web.status.token_prompted = false;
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
                let message = format!("Could not generate a token: {error}");
                self.dialogs.settings.coder_web_token_status = message.clone();
                self.dialogs.prompt.status = message;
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
        } else if status.token_prompted {
            "Web interface is waiting for an access token.".to_owned()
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
        if let Some(receiver) = self.web.notices_rx.as_mut() {
            while let Ok(notice) = receiver.try_recv() {
                match notice {
                    WebNotice::CoderSessionsChanged { repo } => {
                        if !repos.contains(&repo) {
                            repos.push(repo);
                        }
                    }
                }
            }
        }
        for repo in repos {
            self.send_with(
                Command::ListAgentSessions { repo },
                Some(PendingTarget::CoderJobList { repo }),
            );
        }
    }
}

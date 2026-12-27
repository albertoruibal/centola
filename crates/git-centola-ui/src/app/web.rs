use super::*;
use git_centola_web::{CommandBridge, WebBindConfig, WebNotice, WebServer};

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
    notices_tx: Option<mpsc::UnboundedSender<WebNotice>>,
    notices_rx: Option<mpsc::UnboundedReceiver<WebNotice>>,
}

impl WebInterface {
    pub(super) fn shutdown(&mut self) {
        if let Some(mut server) = self.server.take() {
            server.shutdown();
        }
    }

    pub(super) fn new(
        bridge: CommandBridge,
        notices_tx: mpsc::UnboundedSender<WebNotice>,
        notices_rx: mpsc::UnboundedReceiver<WebNotice>,
    ) -> Self {
        Self {
            bridge: Some(bridge),
            server: None,
            status: WebInterfaceStatus::default(),
            notices_tx: Some(notices_tx),
            notices_rx: Some(notices_rx),
        }
    }
}

impl CentolaApp {
    pub(in crate::app) fn configure_web_interface(
        &mut self,
        settings: &git_centola_types::AgentSettings,
    ) {
        let desired = settings.web_enabled.then_some(WebBindConfig {
            bind_ip: settings.web_bind_ip,
            port: settings.web_port,
        });
        let current = self.web.server.as_ref().map(WebServer::config);
        if current == desired {
            self.sync_web_status_to_dialog();
            return;
        }
        if let Some(mut server) = self.web.server.take() {
            server.shutdown();
        }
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
            bridge,
            self.web.notices_tx.clone(),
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

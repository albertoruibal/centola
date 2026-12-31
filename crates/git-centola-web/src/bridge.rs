use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use git_centola_types::{
    Command, CommandEnvelope, CommandResult, ErrorPayload, Event, RepoId, RequestId,
};
use tokio::sync::{mpsc, oneshot};

/// Browser requests use the high half of the request-id space so they never
/// collide with the desktop UI's incrementing request ids.
pub const WEB_REQUEST_ID_BASE: u64 = 1 << 63;

const SEND_TIMEOUT: Duration = Duration::from_secs(10);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(600);

/// Whether a request id was allocated by the browser bridge rather than the
/// desktop UI.
pub fn is_web_request_id(id: RequestId) -> bool {
    id.0 >= WEB_REQUEST_ID_BASE
}

/// Notifications from browser actions back to the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebNotice {
    CoderSessionsChanged {
        repo: RepoId,
    },
    /// A coder session was opened or closed in a browser tab, so the host can
    /// hold or release that session's sandbox container.
    CoderSessionTab {
        repo: RepoId,
        job_id: String,
        open: bool,
    },
    /// The user clicked the close X on a web session tab, so the desktop app
    /// closes that coder session tab like its own title-bar close button does.
    CloseCoderSession {
        repo: RepoId,
        job_id: String,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum WebError {
    #[error("{0}")]
    InvalidInput(String),
    #[error("{}", .0.message)]
    Backend(ErrorPayload),
    #[error("backend unavailable: {0}")]
    Unavailable(String),
    #[error("backend request timed out")]
    Timeout,
    #[error("not found")]
    NotFound,
    #[error("method not allowed")]
    MethodNotAllowed,
    #[error("web server error: {0}")]
    Io(String),
}

impl WebError {
    pub fn status_code(&self) -> u16 {
        match self {
            Self::InvalidInput(_) => 400,
            Self::Backend(payload) => match payload.code.as_str() {
                "invalid_input" => 400,
                "unknown_repo" | "not_a_repository" => 404,
                "conflict" | "agent_rebase_conflict" => 409,
                _ => 502,
            },
            Self::NotFound => 404,
            Self::MethodNotAllowed => 405,
            Self::Unavailable(_) | Self::Timeout | Self::Io(_) => 503,
        }
    }
}

type PendingMap = Mutex<HashMap<u64, oneshot::Sender<Result<CommandResult, WebError>>>>;

/// Sends browser-originated commands to the shared dispatcher and resolves
/// their completion events.
#[derive(Clone)]
pub struct CommandBridge {
    commands: mpsc::Sender<CommandEnvelope>,
    next_id: Arc<AtomicU64>,
    pending: Arc<PendingMap>,
}

impl CommandBridge {
    pub fn new(commands: mpsc::Sender<CommandEnvelope>) -> Self {
        Self {
            commands,
            next_id: Arc::new(AtomicU64::new(WEB_REQUEST_ID_BASE)),
            pending: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Resolve a pending browser request from a dispatcher event.
    pub fn publish(&self, event: &Event) {
        let (request_id, outcome) = match event {
            Event::CommandCompleted { request_id, result } => (*request_id, Ok(result.clone())),
            Event::CommandFailed {
                request_id, error, ..
            } => (*request_id, Err(WebError::Backend(error.clone()))),
            _ => return,
        };
        let sender = self
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&request_id.0);
        if let Some(sender) = sender {
            let _ = sender.send(outcome);
        }
    }

    pub async fn execute(&self, command: Command) -> Result<CommandResult, WebError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        self.pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(id, sender);
        // Drop the pending entry however this future ends, including when the
        // caller drops it because its HTTP request timed out; otherwise the map
        // keeps growing while the backend is unresponsive. A queued dispatcher
        // entry is also cancelled so the browser's abandoned poll is not run.
        let _pending = PendingGuard {
            pending: &self.pending,
            id,
            commands: &self.commands,
        };
        let envelope = CommandEnvelope::new(RequestId(id), command);
        match tokio::time::timeout(SEND_TIMEOUT, self.commands.send(envelope)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => {
                return Err(WebError::Unavailable(
                    "the backend command channel is closed".to_owned(),
                ));
            }
            Err(_) => {
                return Err(WebError::Unavailable(
                    "the backend did not accept the command".to_owned(),
                ));
            }
        }
        match tokio::time::timeout(RESPONSE_TIMEOUT, receiver).await {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(_)) => Err(WebError::Unavailable(
                "the backend did not reply".to_owned(),
            )),
            Err(_) => Err(WebError::Timeout),
        }
    }
}

struct PendingGuard<'a> {
    pending: &'a PendingMap,
    id: u64,
    commands: &'a mpsc::Sender<CommandEnvelope>,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        let removed = self
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.id);
        if removed.is_some() {
            // If the caller timed out while the command was still queued,
            // tell the dispatcher to drop it instead of spending time on a
            // browser request that has already been answered.
            let _ = self.commands.try_send(CommandEnvelope::new(
                RequestId(self.id),
                Command::Cancel {
                    request_id: RequestId(self.id),
                },
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use git_centola_types::CommandResult;

    #[tokio::test]
    async fn resolves_requests_from_matching_completion_events() {
        let (tx, mut rx) = mpsc::channel(4);
        let bridge = CommandBridge::new(tx);
        let request = bridge.execute(Command::ListRepos);
        let responder = {
            let bridge = bridge.clone();
            tokio::spawn(async move {
                let envelope = rx.recv().await.expect("command");
                assert!(is_web_request_id(envelope.request_id));
                bridge.publish(&Event::CommandCompleted {
                    request_id: envelope.request_id,
                    result: CommandResult::RepoList { repos: Vec::new() },
                });
            })
        };
        let result = request.await.expect("result");
        responder.await.expect("responder");
        assert!(matches!(result, CommandResult::RepoList { repos } if repos.is_empty()));
    }

    #[tokio::test]
    async fn dropping_a_request_clears_its_pending_entry() {
        let (tx, mut rx) = mpsc::channel(4);
        let bridge = CommandBridge::new(tx);
        let spawned = {
            let bridge = bridge.clone();
            tokio::spawn(async move { bridge.execute(Command::ListRepos).await })
        };
        let envelope = rx.recv().await.expect("command");
        assert_eq!(bridge.pending.lock().expect("pending").len(), 1);
        spawned.abort();
        assert!(spawned.await.is_err(), "request task is aborted");
        assert!(
            bridge.pending.lock().expect("pending").is_empty(),
            "aborted request releases its pending entry"
        );
        let cancel = rx.recv().await.expect("cancel notice");
        assert!(
            matches!(cancel.command, Command::Cancel { request_id } if request_id == envelope.request_id),
            "abandoned queued request is cancelled: {:?}",
            cancel.command
        );
    }

    #[tokio::test]
    async fn maps_backend_failures_to_web_errors() {
        let (tx, mut rx) = mpsc::channel(4);
        let bridge = CommandBridge::new(tx);
        let request = bridge.execute(Command::ListRepos);
        let responder = {
            let bridge = bridge.clone();
            tokio::spawn(async move {
                let envelope = rx.recv().await.expect("command");
                bridge.publish(&Event::CommandFailed {
                    request_id: envelope.request_id,
                    command: git_centola_types::CommandKind::ListRepos,
                    error: ErrorPayload::new("conflict", "busy", "busy"),
                });
            })
        };
        let error = request.await.expect_err("failure");
        responder.await.expect("responder");
        assert_eq!(error.status_code(), 409);
    }
}

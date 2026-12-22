use std::sync::Arc;

use git_centola_types::Event;
use tokio::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventSendError;

#[derive(Clone)]
pub struct EventChannel {
    sender: Sender<Event>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl EventChannel {
    pub fn new(sender: Sender<Event>) -> Self {
        Self { sender, wake: None }
    }

    pub fn with_wake(sender: Sender<Event>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            sender,
            wake: Some(Arc::new(wake)),
        }
    }

    fn wake(&self) {
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    pub async fn send(&self, event: Event) -> Result<(), EventSendError> {
        let result = self.sender.send(event).await;
        if result.is_ok() {
            self.wake();
        }
        result.map_err(|_| EventSendError)
    }

    pub fn try_send(&self, event: Event) -> Result<(), EventSendError> {
        let result = self.sender.try_send(event);
        if result.is_ok() {
            self.wake();
        }
        result.map_err(|_| EventSendError)
    }

    pub fn blocking_send(&self, event: Event) -> Result<(), EventSendError> {
        let result = self.sender.blocking_send(event);
        if result.is_ok() {
            self.wake();
        }
        result.map_err(|_| EventSendError)
    }
}

impl From<Sender<Event>> for EventChannel {
    fn from(sender: Sender<Event>) -> Self {
        Self::new(sender)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::mpsc;

    use git_centola_types::RepoId;

    use super::*;

    #[tokio::test]
    async fn wakes_only_after_an_event_is_queued() {
        let (tx, mut rx) = mpsc::channel(1);
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&wakes);
        let events = EventChannel::with_wake(tx, move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });

        events
            .try_send(Event::RepoChanged { repo: RepoId(1) })
            .expect("first event fits");
        assert_eq!(wakes.load(Ordering::SeqCst), 1);

        assert!(
            events
                .try_send(Event::RepoChanged { repo: RepoId(2) })
                .is_err(),
            "full channel rejects the event"
        );
        assert_eq!(wakes.load(Ordering::SeqCst), 1);

        let _ = rx.recv().await;
        events
            .send(Event::RepoChanged { repo: RepoId(3) })
            .await
            .expect("event queued");
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
    }
}

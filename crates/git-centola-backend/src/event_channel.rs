use std::sync::Arc;

use git_centola_types::Event;
use tokio::sync::mpsc::{Permit, Sender};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventSendError;

impl From<EventSendError> for std::io::Error {
    fn from(_: EventSendError) -> Self {
        std::io::Error::other("event channel closed")
    }
}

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

    /// Reserve a slot in the channel without sending yet, waiting for the
    /// receiver to catch up. Callers can multiplex this with other work so a
    /// slow receiver never blocks the producer's critical path. Returns the
    /// send error when the receiver is gone.
    pub async fn reserve(&self) -> Result<Permit<'_, Event>, EventSendError> {
        self.sender.reserve().await.map_err(|_| EventSendError)
    }

    /// Deliver an event through a slot reserved with [`Self::reserve`], waking
    /// the receiver once it is queued.
    pub fn deliver(&self, permit: Permit<'_, Event>, event: Event) {
        permit.send(event);
        self.wake();
    }

    pub fn try_send(&self, event: Event) -> Result<(), EventSendError> {
        let result = self.sender.try_send(event);
        if result.is_ok() {
            self.wake();
        }
        result.map_err(|_| EventSendError)
    }

    pub fn is_closed(&self) -> bool {
        self.sender.is_closed()
    }

    /// Send from a synchronous producer thread (the file watcher), retrying
    /// while the bounded UI channel is full but never blocking the producer
    /// indefinitely. Returns `false` when the receiver closed or `retry` asked
    /// to give up because the owner stopped.
    pub fn send_until(&self, mut event: impl FnMut() -> Event, retry: impl Fn() -> bool) -> bool {
        loop {
            if !retry() {
                return false;
            }
            match self.try_send(event()) {
                Ok(()) => return true,
                Err(_) if self.is_closed() => return false,
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(10)),
            }
        }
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

    #[test]
    fn send_until_gives_up_when_the_receiver_stops() {
        let (tx, rx) = mpsc::channel(1);
        let events = EventChannel::new(tx);
        events
            .try_send(Event::RepoChanged { repo: RepoId(1) })
            .expect("first event fits");
        assert!(
            !events.send_until(|| Event::RepoChanged { repo: RepoId(2) }, || false),
            "a stopped owner must abort a blocked send instead of deadlocking"
        );
        drop(rx);
    }
}

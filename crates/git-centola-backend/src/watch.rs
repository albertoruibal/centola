use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc::Sender;

use git_centola_types::{Event, LogLevel, RepoId};

const POLL_INTERVAL: Duration = Duration::from_millis(200);
const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(250);

pub struct RepoWatcher {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    _watcher: RecommendedWatcher,
}

impl RepoWatcher {
    pub fn spawn(
        git_dir: PathBuf,
        worktree: PathBuf,
        repo: RepoId,
        events: Sender<Event>,
    ) -> notify::Result<Self> {
        Self::spawn_with_debounce(git_dir, worktree, repo, events, DEFAULT_DEBOUNCE)
    }

    pub fn spawn_with_debounce(
        git_dir: PathBuf,
        worktree: PathBuf,
        repo: RepoId,
        events: Sender<Event>,
        debounce: Duration,
    ) -> notify::Result<Self> {
        let (raw_tx, raw_rx) = mpsc::channel();
        let mut watcher = RecommendedWatcher::new(
            move |result| {
                let _ = raw_tx.send(result);
            },
            Config::default(),
        )?;
        watcher.watch(&git_dir, RecursiveMode::Recursive)?;
        if worktree != git_dir {
            watcher.watch(&worktree, RecursiveMode::Recursive)?;
        }

        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match raw_rx.recv_timeout(POLL_INTERVAL) {
                    Ok(Ok(_)) => {
                        while matches!(raw_rx.recv_timeout(debounce), Ok(Ok(_))) {}
                        if events.blocking_send(Event::RepoChanged { repo }).is_err() {
                            return;
                        }
                    }
                    Ok(Err(error)) => {
                        if events
                            .blocking_send(Event::Log {
                                level: LogLevel::Warn,
                                message: format!("file watcher error: {error}"),
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });

        Ok(Self {
            stop,
            handle: Some(handle),
            _watcher: watcher,
        })
    }
}

impl Drop for RepoWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[tokio::test]
    async fn emits_a_debounced_change_event() {
        let directory = tempfile::tempdir().expect("tempdir");
        let git_dir = directory.path().join(".git");
        fs::create_dir(&git_dir).expect(".git");
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD");

        let (events_tx, mut events_rx) = tokio::sync::mpsc::channel(8);
        let _watcher = RepoWatcher::spawn_with_debounce(
            git_dir.clone(),
            directory.path().to_path_buf(),
            RepoId(9),
            events_tx,
            Duration::from_millis(20),
        )
        .expect("watcher");

        tokio::time::sleep(Duration::from_millis(50)).await;
        fs::write(git_dir.join("index"), "changed").expect("index");

        let event = tokio::time::timeout(Duration::from_secs(5), events_rx.recv())
            .await
            .expect("watch event")
            .expect("channel");
        assert_eq!(event, Event::RepoChanged { repo: RepoId(9) });
    }
    #[tokio::test]
    async fn emits_changes_from_worktree_files() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("repo");
        let git_dir = root.join(".git");
        fs::create_dir_all(&git_dir).expect(".git");
        fs::write(root.join("tracked.txt"), "before").expect("tracked");

        let (events_tx, mut events_rx) = tokio::sync::mpsc::channel(8);
        let _watcher = RepoWatcher::spawn_with_debounce(
            git_dir,
            root.clone(),
            RepoId(3),
            events_tx,
            Duration::from_millis(20),
        )
        .expect("watcher");

        tokio::time::sleep(Duration::from_millis(50)).await;
        fs::write(root.join("tracked.txt"), "after").expect("edit");

        let event = tokio::time::timeout(Duration::from_secs(5), events_rx.recv())
            .await
            .expect("watch event")
            .expect("channel");
        assert_eq!(event, Event::RepoChanged { repo: RepoId(3) });
    }
}

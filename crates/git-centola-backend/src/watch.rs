use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};

use git_centola_types::{Event, LogLevel, RepoId};

use crate::event_channel::EventChannel;
use crate::protocol::matches_any_glob;

const POLL_INTERVAL: Duration = Duration::from_millis(200);
const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(250);

pub struct RepoWatcher {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    #[cfg(test)]
    ready: Option<mpsc::Receiver<()>>,
}

impl RepoWatcher {
    pub fn spawn(
        git_dir: PathBuf,
        worktree: PathBuf,
        repo: RepoId,
        ignore_globs: Vec<String>,
        events: impl Into<EventChannel>,
    ) -> notify::Result<Self> {
        Self::spawn_with_debounce(
            git_dir,
            worktree,
            repo,
            ignore_globs,
            events,
            DEFAULT_DEBOUNCE,
        )
    }

    pub fn spawn_with_debounce(
        git_dir: PathBuf,
        worktree: PathBuf,
        repo: RepoId,
        ignore_globs: Vec<String>,
        events: impl Into<EventChannel>,
        debounce: Duration,
    ) -> notify::Result<Self> {
        let events = events.into();
        let (raw_tx, raw_rx) = mpsc::channel();
        let watcher = RecommendedWatcher::new(
            move |result| {
                let _ = raw_tx.send(result);
            },
            Config::default(),
        )?;

        let (ready_tx, _ready_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name("gitcentola-watcher".to_owned())
            .spawn(move || {
                WatchTask {
                    watcher,
                    raw_rx,
                    git_dir,
                    worktree,
                    repo,
                    ignore_globs,
                    events,
                    debounce,
                    stop: thread_stop,
                    ready: ready_tx,
                }
                .run();
            })
            .map_err(|error| notify::Error::new(notify::ErrorKind::Io(error)))?;

        Ok(Self {
            stop,
            handle: Some(handle),
            #[cfg(test)]
            ready: Some(_ready_rx),
        })
    }

    #[cfg(test)]
    fn wait_until_ready(&mut self) {
        if let Some(ready) = self.ready.take() {
            let _ = ready.recv_timeout(Duration::from_secs(5));
        }
    }
}

struct WatchTask {
    watcher: RecommendedWatcher,
    raw_rx: mpsc::Receiver<notify::Result<notify::Event>>,
    git_dir: PathBuf,
    worktree: PathBuf,
    repo: RepoId,
    ignore_globs: Vec<String>,
    events: EventChannel,
    debounce: Duration,
    stop: Arc<AtomicBool>,
    ready: mpsc::Sender<()>,
}

impl WatchTask {
    fn run(self) {
        let Self {
            mut watcher,
            raw_rx,
            git_dir,
            worktree,
            repo,
            ignore_globs,
            events,
            debounce,
            stop,
            ready,
        } = self;

        let mut watched = false;
        for target in watch_targets(&git_dir, &worktree) {
            match watcher.watch(&target, RecursiveMode::Recursive) {
                Ok(()) => watched = true,
                Err(error) => {
                    let _ = events.try_send(Event::Log {
                        level: LogLevel::Warn,
                        message: format!(
                            "file watcher could not watch {}: {error}",
                            target.display()
                        ),
                    });
                }
            }
        }
        let _ = ready.send(());
        if !watched {
            return;
        }
        let _watcher = watcher;

        while !stop.load(Ordering::Relaxed) {
            match raw_rx.recv_timeout(POLL_INTERVAL) {
                Ok(Ok(event)) => {
                    if event_excluded(&event, &worktree, &git_dir, &ignore_globs) {
                        continue;
                    }
                    while !stop.load(Ordering::Relaxed) {
                        match raw_rx.recv_timeout(debounce) {
                            Ok(Ok(event)) => {
                                if event_excluded(&event, &worktree, &git_dir, &ignore_globs) {
                                    continue;
                                }
                            }
                            _ => break,
                        }
                    }
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    if !send_until_stopped(&events, Event::RepoChanged { repo }, &stop) {
                        return;
                    }
                }
                Ok(Err(error)) => {
                    if !send_until_stopped(
                        &events,
                        Event::Log {
                            level: LogLevel::Warn,
                            message: format!("file watcher error: {error}"),
                        },
                        &stop,
                    ) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// Send an event without ever blocking shutdown: a full UI channel is retried
/// while the watcher is still wanted, and a closed channel or stop request
/// simply ends the watcher.
fn send_until_stopped(events: &EventChannel, event: Event, stop: &AtomicBool) -> bool {
    events.send_until(|| event.clone(), || !stop.load(Ordering::Relaxed))
}

/// True when the event cannot signal a change inside the repository: events
/// touching only the watched roots themselves (notify reports those while
/// opening directories), or events whose paths are all inside the worktree and
/// matched by the ignore globs. Git-dir events are never excluded, and events
/// without paths are never dropped.
fn event_excluded(
    event: &notify::Event,
    worktree: &Path,
    git_dir: &Path,
    ignore_globs: &[String],
) -> bool {
    if event.paths.is_empty() || ignore_globs.is_empty() {
        return false;
    }
    event.paths.iter().all(|path| {
        if path == worktree || path == git_dir {
            return true;
        }
        // Events inside the git dir (index, refs, lock files) always signal a
        // repository change and are never filtered by worktree globs.
        if path.starts_with(git_dir) {
            return false;
        }
        match path.strip_prefix(worktree) {
            Ok(relative) => {
                let normalized = relative.to_string_lossy().replace('\\', "/");
                normalized.is_empty() || matches_any_glob(&normalized, ignore_globs)
            }
            Err(_) => false,
        }
    })
}

fn watch_targets(git_dir: &Path, worktree: &Path) -> Vec<PathBuf> {
    if worktree == git_dir || git_dir.starts_with(worktree) {
        vec![worktree.to_path_buf()]
    } else if worktree.starts_with(git_dir) {
        vec![git_dir.to_path_buf()]
    } else {
        vec![git_dir.to_path_buf(), worktree.to_path_buf()]
    }
}

impl Drop for RepoWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Never join from the UI thread: the watcher may be waiting on a full
        // event channel or in the debounce window. Setting `stop` makes it exit
        // promptly and the detached thread owns and drops the notify watcher.
        let _ = self.handle.take();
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
        let mut watcher = RepoWatcher::spawn_with_debounce(
            git_dir.clone(),
            directory.path().to_path_buf(),
            RepoId(9),
            Vec::new(),
            events_tx,
            Duration::from_millis(20),
        )
        .expect("watcher");
        watcher.wait_until_ready();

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
        let mut watcher = RepoWatcher::spawn_with_debounce(
            git_dir,
            root.clone(),
            RepoId(3),
            Vec::new(),
            events_tx,
            Duration::from_millis(20),
        )
        .expect("watcher");
        watcher.wait_until_ready();

        fs::write(root.join("tracked.txt"), "after").expect("edit");

        let event = tokio::time::timeout(Duration::from_secs(5), events_rx.recv())
            .await
            .expect("watch event")
            .expect("channel");
        assert_eq!(event, Event::RepoChanged { repo: RepoId(3) });
    }

    #[tokio::test]
    async fn excluded_files_do_not_emit_change_events() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("repo");
        let git_dir = root.join(".git");
        fs::create_dir_all(&git_dir).expect(".git");
        fs::write(root.join("Cargo.lock"), "before").expect("lock");

        let (events_tx, mut events_rx) = tokio::sync::mpsc::channel(8);
        let mut watcher = RepoWatcher::spawn_with_debounce(
            git_dir,
            root.clone(),
            RepoId(4),
            vec!["**/*.lock".to_owned()],
            events_tx,
            Duration::from_millis(20),
        )
        .expect("watcher");
        watcher.wait_until_ready();

        fs::write(root.join("Cargo.lock"), "after").expect("edit");
        assert!(
            tokio::time::timeout(Duration::from_millis(400), events_rx.recv())
                .await
                .is_err(),
            "excluded file should not emit a change event"
        );

        fs::write(root.join("src.rs"), "fn main() {}").expect("edit");
        let event = tokio::time::timeout(Duration::from_secs(5), events_rx.recv())
            .await
            .expect("watch event")
            .expect("channel");
        assert_eq!(event, Event::RepoChanged { repo: RepoId(4) });
    }

    #[test]
    fn git_dir_events_are_never_excluded() {
        let worktree = Path::new("/repo");
        let git_dir = Path::new("/repo/.git");
        let globs = vec!["**/*.lock".to_owned()];
        let event = notify::Event::new(notify::EventKind::Any)
            .add_path(git_dir.join("index.lock"))
            .add_path(worktree.join("Cargo.lock"));
        assert!(!event_excluded(&event, worktree, git_dir, &globs));
        assert!(event_excluded(
            &notify::Event::new(notify::EventKind::Any).add_path(worktree.join("Cargo.lock")),
            worktree,
            git_dir,
            &globs
        ));
    }

    #[test]
    fn watch_targets_avoid_traversing_the_git_dir_twice() {
        assert_eq!(
            watch_targets(Path::new("/repo/.git"), Path::new("/repo")),
            vec![PathBuf::from("/repo")]
        );
        assert_eq!(
            watch_targets(Path::new("/repo"), Path::new("/repo")),
            vec![PathBuf::from("/repo")]
        );
        assert_eq!(
            watch_targets(Path::new("/git/repo.git"), Path::new("/work/repo")),
            vec![PathBuf::from("/git/repo.git"), PathBuf::from("/work/repo")]
        );
    }
}

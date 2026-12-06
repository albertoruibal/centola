use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use git_centola_types::{ActivityEntry, ActivitySnapshot};

const HISTORY_LIMIT: usize = 10;

#[derive(Debug, Clone, Default)]
pub struct ActivityTracker {
    inner: Arc<Mutex<ActivityInner>>,
}

#[derive(Debug, Default)]
struct ActivityInner {
    next_id: u64,
    running: HashMap<u64, ActivityEntry>,
    last: Option<ActivityEntry>,
    history: VecDeque<ActivityEntry>,
}

pub struct ActivityGuard {
    tracker: ActivityTracker,
    id: u64,
    finished: bool,
}

impl ActivityTracker {
    pub fn begin(&self, command: impl Into<String>, user_initiated: bool) -> ActivityGuard {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.next_id += 1;
        let id = inner.next_id;
        let entry = ActivityEntry {
            id,
            command: command.into(),
            user_initiated,
            started_at_unix_ms: now_unix_ms(),
            finished_at_unix_ms: None,
            success: None,
        };
        inner.running.insert(id, entry);
        drop(inner);

        ActivityGuard {
            tracker: self.clone(),
            id,
            finished: false,
        }
    }

    pub fn snapshot(&self) -> ActivitySnapshot {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Background reads should not bury the last user action, so prefer a
        // user-initiated command and fall back to any finished command.
        let last = inner
            .history
            .front()
            .cloned()
            .or_else(|| inner.last.clone());
        ActivitySnapshot {
            running: inner.running.values().max_by_key(|entry| entry.id).cloned(),
            last,
            history: inner.history.iter().cloned().collect(),
        }
    }

    fn finish(&self, id: u64, success: bool) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(mut entry) = inner.running.remove(&id) else {
            return;
        };
        entry.finished_at_unix_ms = Some(now_unix_ms());
        entry.success = Some(success);
        inner.last = Some(entry.clone());
        if entry.user_initiated {
            inner.history.push_front(entry);
            while inner.history.len() > HISTORY_LIMIT {
                inner.history.pop_back();
            }
        }
    }
}

impl ActivityGuard {
    pub fn complete(mut self, success: bool) {
        self.finish(success);
    }

    fn finish(&mut self, success: bool) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.tracker.finish(self.id, success);
    }
}

impl Drop for ActivityGuard {
    fn drop(&mut self) {
        self.finish(false);
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_running_last_and_bounded_history() {
        let tracker = ActivityTracker::default();
        let guard = tracker.begin("status", false);
        let running = tracker.snapshot().running.expect("running");
        assert_eq!(running.command, "status");
        assert!(running.finished_at_unix_ms.is_none());
        assert!(!running.user_initiated);
        guard.complete(true);

        for index in 0..12 {
            tracker
                .begin(format!("command {index}"), true)
                .complete(index % 2 == 0);
        }

        let snapshot = tracker.snapshot();
        assert!(snapshot.running.is_none());
        assert_eq!(snapshot.last.expect("last").command, "command 11");
        assert_eq!(snapshot.history.len(), HISTORY_LIMIT);
        assert_eq!(snapshot.history[0].command, "command 11");
        assert_eq!(snapshot.history[0].success, Some(false));
    }

    #[test]
    fn background_commands_do_not_bury_the_last_user_action() {
        let tracker = ActivityTracker::default();
        tracker.begin("push", true).complete(true);
        tracker.begin("status", false).complete(true);
        tracker.begin("worktrees", false).complete(true);

        let snapshot = tracker.snapshot();
        assert_eq!(snapshot.last.expect("last").command, "push");
        assert_eq!(snapshot.history.len(), 1);
        assert_eq!(snapshot.history[0].command, "push");
    }

    #[test]
    fn background_commands_are_the_fallback_before_any_user_action() {
        let tracker = ActivityTracker::default();
        tracker.begin("status", false).complete(true);

        let snapshot = tracker.snapshot();
        assert_eq!(snapshot.last.expect("last").command, "status");
        assert!(snapshot.history.is_empty());
    }

    #[test]
    fn tracks_overlapping_commands() {
        let tracker = ActivityTracker::default();
        let first = tracker.begin("first", true);
        let second = tracker.begin("second", false);
        assert_eq!(
            tracker.snapshot().running.expect("running").command,
            "second"
        );

        first.complete(true);
        assert_eq!(
            tracker.snapshot().running.expect("still running").command,
            "second"
        );

        second.complete(true);
        assert!(tracker.snapshot().running.is_none());
    }

    #[test]
    fn dropping_a_guard_marks_it_failed() {
        let tracker = ActivityTracker::default();
        drop(tracker.begin("log", false));

        let snapshot = tracker.snapshot();
        assert!(snapshot.running.is_none());
        assert_eq!(snapshot.last.expect("last").success, Some(false));
    }
}

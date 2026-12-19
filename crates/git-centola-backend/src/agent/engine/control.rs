use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use tokio_util::sync::CancellationToken;

use crate::LockExt;

/// Shared pause/cancel/generation state for one live agent run.
#[derive(Debug)]
pub struct RunControl {
    paused: AtomicBool,
    cancelled: AtomicBool,
    cancel: Mutex<CancellationToken>,
    generation: AtomicU64,
}

impl Default for RunControl {
    fn default() -> Self {
        Self::new()
    }
}

impl RunControl {
    pub fn new() -> Self {
        Self {
            paused: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            cancel: Mutex::new(CancellationToken::new()),
            generation: AtomicU64::new(0),
        }
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.token().cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn token(&self) -> CancellationToken {
        self.cancel.lock_or_recover().clone()
    }

    pub fn replace_token(&self) -> CancellationToken {
        let token = CancellationToken::new();
        *self.cancel.lock_or_recover() = token.clone();
        token
    }

    pub fn reset_for_resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        self.cancelled.store(false, Ordering::SeqCst);
        *self.cancel.lock_or_recover() = CancellationToken::new();
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn bump_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn stop(&self, cancelled: bool) {
        if cancelled {
            self.cancelled.store(true, Ordering::SeqCst);
        } else {
            self.paused.store(true, Ordering::SeqCst);
        }
        self.token().cancel();
    }

    pub fn should_stop(&self, generation: u64) -> bool {
        self.generation() != generation || self.is_cancelled() || self.is_paused()
    }
}

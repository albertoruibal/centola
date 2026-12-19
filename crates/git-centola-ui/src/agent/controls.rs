use std::time::{Duration, Instant};

use eframe::egui;

pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Shared polling cadence for live harness jobs.
#[derive(Debug)]
pub(super) struct PollState {
    last_poll: Instant,
    refresh_requested: bool,
}

impl Default for PollState {
    fn default() -> Self {
        Self {
            last_poll: Instant::now(),
            refresh_requested: false,
        }
    }
}

impl PollState {
    pub(super) fn request_refresh(&mut self) {
        self.refresh_requested = true;
    }

    pub(super) fn clear_refresh(&mut self) {
        self.refresh_requested = false;
    }

    /// Whether this session should request a status poll this frame, and keep
    /// repainting while the job is live.
    pub(super) fn due(&mut self, ui: &egui::Ui, live: bool) -> bool {
        if live {
            ui.ctx().request_repaint_after(POLL_INTERVAL);
        }
        if (live && self.last_poll.elapsed() >= POLL_INTERVAL) || self.refresh_requested {
            self.last_poll = Instant::now();
            self.refresh_requested = false;
            true
        } else {
            false
        }
    }
}

pub(super) fn model_log_button(ui: &mut egui::Ui, status: &str) -> bool {
    crate::widgets::controls::secondary_icon_button(
        ui,
        crate::icons::Icon::Document,
        status,
        "Open model log",
        true,
    )
    .clicked()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RunControl {
    Pause,
    Resume,
    Cancel,
    Discard,
    Merge,
}

pub(super) fn run_control_button(ui: &mut egui::Ui, control: RunControl, noun: &str) -> bool {
    let (icon, label, verb) = match control {
        RunControl::Pause => (crate::icons::Icon::Pause, "Pause", "Pause"),
        RunControl::Resume => (crate::icons::Icon::Play, "Resume", "Resume"),
        RunControl::Cancel => (crate::icons::Icon::Close, "Cancel", "Cancel"),
        RunControl::Discard => (crate::icons::Icon::Close, "Discard", "Discard"),
        RunControl::Merge => (crate::icons::Icon::Branch, "Merge…", "Merge"),
    };
    let tooltip = format!("{verb} {noun}");
    crate::widgets::controls::secondary_icon_button(ui, icon, label, &tooltip, true).clicked()
}

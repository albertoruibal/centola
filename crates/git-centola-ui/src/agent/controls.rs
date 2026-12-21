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

/// Framed content surface for agent sessions, keeping the session body
/// visually separate from the metadata and tabs above it.
pub(super) fn session_content(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    let palette = crate::theme::active_palette(ui);
    egui::Frame::new()
        .fill(palette.panel)
        .stroke(egui::Stroke::new(1.0, palette.border))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let size = ui.available_size();
            ui.set_min_size(size);
            add_contents(ui);
        });
}

pub(super) fn model_log_button(ui: &mut egui::Ui, status: &str) -> bool {
    crate::widgets::controls::plain_icon_button(
        ui,
        crate::icons::Icon::Document,
        status,
        "Open model log",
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
    Rebase,
}

fn run_control_parts(control: RunControl) -> (crate::icons::Icon, &'static str, &'static str) {
    match control {
        RunControl::Pause => (crate::icons::Icon::Pause, "Pause", "Pause"),
        RunControl::Resume => (crate::icons::Icon::Play, "Resume", "Resume"),
        RunControl::Cancel => (crate::icons::Icon::Close, "Cancel", "Cancel"),
        RunControl::Discard => (crate::icons::Icon::Close, "Discard", "Discard"),
        RunControl::Merge => (crate::icons::Icon::Branch, "Merge…", "Merge"),
        RunControl::Rebase => (crate::icons::Icon::Refresh, "Rebase…", "Rebase"),
    }
}

pub(super) fn run_control_button(
    ui: &mut egui::Ui,
    control: RunControl,
    noun: &str,
    compact: bool,
) -> bool {
    let (icon, label, verb) = run_control_parts(control);
    let tooltip = format!("{verb} {noun}");
    action_button(ui, icon, label, &tooltip, true, compact)
}

pub(super) fn run_control_width(ui: &egui::Ui, control: RunControl, compact: bool) -> f32 {
    let (_, label, _) = run_control_parts(control);
    crate::widgets::controls::toolbar_button_width(ui, label, compact)
}

pub(super) fn action_button(
    ui: &mut egui::Ui,
    icon: crate::icons::Icon,
    label: &str,
    tooltip: &str,
    enabled: bool,
    compact: bool,
) -> bool {
    if compact {
        crate::widgets::controls::compact_toolbar_button(ui, icon, label, tooltip, enabled)
            .clicked()
    } else {
        crate::widgets::controls::toolbar_button(ui, icon, label, tooltip, enabled).clicked()
    }
}

use git_centola_types::{ModelRef, PublicAiSettings};

pub(super) fn effective_model(
    selected: &Option<ModelRef>,
    ai: &PublicAiSettings,
) -> Option<ModelRef> {
    selected
        .clone()
        .filter(|reference| ai.has_model(reference))
        .or_else(|| ai.effective_preferred_model())
}

/// Provider-grouped model selector. Returns the effective selection after the
/// frame so callers can launch with the preferred model when nothing was
/// explicitly chosen.
pub(super) fn model_combo(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    selected: &mut Option<ModelRef>,
    ai: &PublicAiSettings,
) -> Option<ModelRef> {
    let preferred = ai.effective_preferred_model();
    let effective = effective_model(selected, ai);
    let selected_text = effective
        .as_ref()
        .map(|reference| ai.model_label(reference))
        .unwrap_or_else(|| "Select model".to_owned());
    egui::ComboBox::from_id_salt(id_salt)
        .selected_text(selected_text)
        .show_ui(ui, |ui| {
            for provider in &ai.providers {
                let models: Vec<_> = provider
                    .models
                    .iter()
                    .filter(|model| !model.id.trim().is_empty())
                    .collect();
                if models.is_empty() {
                    continue;
                }
                ui.add_enabled(
                    false,
                    egui::Label::new(egui::RichText::new(&provider.name).strong()),
                );
                for model in models {
                    let reference = ModelRef {
                        provider_id: provider.id.clone(),
                        model_id: model.id.clone(),
                    };
                    let label = if preferred.as_ref() == Some(&reference) {
                        format!("{} (preferred)", model.id)
                    } else {
                        model.id.clone()
                    };
                    let active = effective.as_ref() == Some(&reference);
                    if ui.selectable_label(active, label).clicked() {
                        *selected = Some(reference);
                    }
                }
                ui.add_space(2.0);
            }
        });
    effective_model(selected, ai)
}

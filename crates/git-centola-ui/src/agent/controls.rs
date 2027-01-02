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

/// Maximum width of a conversation column. Chat transcripts read better when
/// the text does not span an entire wide dock, so both the coder and the
/// reviewer center their transcript in a column this wide.
pub(super) const CONVERSATION_MAX_WIDTH: f32 = 1040.0;

/// Width of the centered conversation column for the available space, plus the
/// left inset that centers it.
pub(super) fn conversation_column_width(available_width: f32) -> (f32, f32) {
    let width = available_width.min(CONVERSATION_MAX_WIDTH);
    let inset = ((available_width - width) * 0.5).max(0.0);
    (width, inset)
}

/// Lay out `add_contents` in a centered column no wider than
/// [`CONVERSATION_MAX_WIDTH`]. The height is whatever the content needs, so
/// this can wrap a `ScrollArea` body as well as a panel's content.
pub(super) fn conversation_column(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    let (width, inset) = conversation_column_width(ui.available_width());
    // The outer row only positions the column: zero horizontal spacing keeps
    // egui from adding its default gap before the inset. The content inside the
    // column keeps the normal spacing.
    let item_spacing = ui.spacing().item_spacing;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal(|ui| {
            if inset > 0.0 {
                ui.add_space(inset);
            }
            ui.allocate_ui_with_layout(
                egui::vec2(width, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.spacing_mut().item_spacing = item_spacing;
                    ui.set_width(width);
                    // The transcript reads in its own body style: larger than
                    // the surrounding chrome, so markdown, user turns and the
                    // composer all inherit it without threading a font
                    // through every call site.
                    ui.style_mut().text_styles.insert(
                        egui::TextStyle::Body,
                        crate::theme::conversation_body_font(),
                    );
                    add_contents(ui);
                },
            );
        });
    });
}

/// Size of the compact text used for role labels, tool-call rows, todos and
/// other conversation furniture. The transcript body keeps the regular style so
/// it stays comfortable to read; everything around it shrinks.
pub(super) fn conversation_label_font() -> egui::FontId {
    crate::theme::conversation_label_font()
}

/// Visible rows a composer input shows before it stops growing, so pasting a
/// long plan cannot push the composer's options and buttons out of view.
const COMPOSER_MAX_ROWS: usize = 8;

/// Multiline composer input that grows with its text up to
/// [`COMPOSER_MAX_ROWS`] rows and then scrolls internally. This keeps the
/// option row and buttons below the input visible no matter how much text is
/// pasted into it.
pub(super) fn composer_input(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt + Copy,
    text: &mut String,
    rows: usize,
    hint_text: &str,
) -> egui::Response {
    let font_id = egui::TextStyle::Body.resolve(ui.style());
    let line_height =
        ui.fonts_mut(|fonts| fonts.row_height(&font_id)) + ui.spacing().extra_text_line_spacing;
    // Match the text edit frame's vertical padding so the cap shows exactly
    // `COMPOSER_MAX_ROWS` lines.
    let max_height =
        line_height * COMPOSER_MAX_ROWS as f32 + ui.spacing().button_padding.y * 2.0 + 4.0;
    egui::ScrollArea::vertical()
        .id_salt(("composer-input-scroll", id_salt))
        .auto_shrink([false, true])
        .max_height(max_height)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(text)
                    .id_salt(id_salt)
                    .desired_rows(rows)
                    .desired_width(f32::INFINITY)
                    .hint_text(hint_text)
                    .return_key(egui::KeyboardShortcut::new(
                        egui::Modifiers::SHIFT,
                        egui::Key::Enter,
                    )),
            )
        })
        .inner
}

/// Muted caption on the composer's option row. It uses the compact caption
/// font, the same one [`composer_checkbox`] labels with, so the whole row
/// renders at one size and the row's vertical centering puts every label on a
/// shared baseline.
pub(super) fn show_composer_caption(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .font(conversation_label_font())
                .color(crate::theme::active_palette(ui).conversation().tool_header),
        )
        .truncate(),
    )
}

/// Checkbox on the composer's option row. Its label uses the compact caption
/// font instead of the enlarged conversation body style it would otherwise
/// inherit, so it matches the repo and mode captions beside it in size and
/// baseline.
pub(super) fn composer_checkbox(
    ui: &mut egui::Ui,
    checked: &mut bool,
    label: &str,
) -> egui::Response {
    ui.add(egui::Checkbox::new(
        checked,
        egui::RichText::new(label).font(conversation_label_font()),
    ))
}

/// Muted, small caption used to label a section of the conversation.
pub(super) fn show_caption(ui: &mut egui::Ui, text: &str) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .font(conversation_label_font())
                .color(crate::theme::active_palette(ui).conversation().tool_header),
        )
        .truncate(),
    );
}

/// Small, tight role label ("You", "Agent", …) above a turn's text.
pub(super) fn show_role_label(ui: &mut egui::Ui, label: &str, color: egui::Color32) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(label)
                .font(conversation_label_font())
                .color(color),
        )
        .truncate(),
    );
}

/// Run `add_contents` with the tight spacing used by compact conversation
/// lists, restoring the surrounding style afterwards.
pub(super) fn show_compact_rows(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        add_contents(ui);
    });
}

/// Small, tight role label ("You", "Agent", …) above a turn's text, left
/// aligned so it sits over a left-aligned user bubble.
pub(super) fn show_user_role_label(ui: &mut egui::Ui, label: &str, color: egui::Color32) {
    ui.with_layout(egui::Layout::left_to_right(egui::Align::TOP), |ui| {
        show_role_label(ui, label, color);
    });
}

/// How much of the conversation column a user bubble may take, so left-aligned
/// user turns read as bubbles instead of spanning the whole transcript.
const USER_BUBBLE_MAX_WIDTH_FRACTION: f32 = 0.8;

/// A user/answer turn, framed so it stands apart from the agent's prose and
/// aligned to the left edge of the conversation column. `show_images` renders
/// the attached-image previews above the text inside the same bubble.
pub(super) fn show_user_turn_with_images(
    ui: &mut egui::Ui,
    text: &str,
    show_images: impl FnOnce(&mut egui::Ui),
) {
    let palette = crate::theme::active_palette(ui);
    let conversation = palette.conversation();
    let max_bubble = (ui.available_width() * USER_BUBBLE_MAX_WIDTH_FRACTION).max(160.0);
    // Left-to-right places the frame (which shrinks to its text) at the left
    // edge of the column; the inner top-down left layout keeps the text
    // left-aligned inside the bubble, while the max width keeps long prompts
    // wrapping before they reach the column's right side.
    ui.with_layout(egui::Layout::left_to_right(egui::Align::TOP), |ui| {
        egui::Frame::new()
            .fill(conversation.user_bubble_fill)
            .stroke(egui::Stroke::new(1.0, conversation.user_bubble_stroke))
            .corner_radius(egui::CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    ui.set_max_width(max_bubble);
                    show_images(ui);
                    if !text.is_empty() {
                        crate::widgets::markdown::selectable_label(
                            ui,
                            egui::Label::new(text).wrap(),
                        );
                    }
                });
            });
    });
}

pub(super) fn show_user_turn(ui: &mut egui::Ui, text: &str) {
    show_user_turn_with_images(ui, text, |_| {});
}

pub(super) fn show_assistant_turn(ui: &mut egui::Ui, text: &str) {
    crate::widgets::markdown::show(ui, text);
}

/// Content surface for agent sessions. The session body sits directly on the
/// page background instead of inside a framed box, inset from the side edges
/// while the second-level tab bar above it runs flush with the window.
pub(super) fn session_content(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    let rect = ui.available_rect_before_wrap();
    let content_rect = egui::Rect::from_min_max(
        rect.min + egui::vec2(8.0, 4.0),
        egui::pos2((rect.max.x - 8.0).max(rect.min.x + 8.0), rect.max.y),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(content_rect)
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
        |ui| {
            let size = ui.available_size();
            ui.set_min_size(egui::vec2(size.x, (size.y - 4.0).max(0.0)));
            add_contents(ui);
        },
    );
}

/// Width of a selectable tab label as rendered by `selectable_value`.
fn tab_label_width(ui: &egui::Ui, label: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text_width = ui.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(label.to_owned(), font, egui::Color32::PLACEHOLDER)
            .size()
            .x
    });
    text_width + ui.spacing().button_padding.x * 2.0
}

/// Second-level session tab bar. The tabs are centered horizontally in a bar
/// with its own background, distinct from the session body behind it.
pub(super) fn session_tab_bar<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    panel: &mut T,
    tabs: &[(T, String)],
) {
    let palette = crate::theme::active_palette(ui);
    let spacing = ui.spacing().item_spacing.x;
    let total: f32 = tabs
        .iter()
        .map(|(_, label)| tab_label_width(ui, label))
        .sum::<f32>()
        + spacing * tabs.len().saturating_sub(1) as f32;
    let response = egui::Frame::new()
        .fill(palette.panel)
        .inner_margin(egui::Margin::symmetric(0, 6))
        .show(ui, |ui| {
            let bar_width = ui.available_width();
            let inset = ((bar_width - total) * 0.5).max(0.0);
            ui.set_min_width(bar_width);
            let item_spacing = ui.spacing().item_spacing;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = item_spacing;
                if inset > 0.0 {
                    ui.add_space(inset);
                }
                for (value, label) in tabs {
                    ui.selectable_value(panel, *value, label.as_str());
                }
            });
        });
    let rect = response.response.rect;
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(1.0, palette.border),
    );
}

/// Compact "current/total context" token ratio shared by status labels and
/// the model-log table.
pub(crate) fn context_ratio(tokens: u32, window: u32, estimated: bool) -> String {
    let estimated = if estimated { "~" } else { "" };
    format!(
        "{estimated}{}/{}",
        format_token_count(tokens),
        format_token_count(window)
    )
}

/// Format a token count as millions with three decimals (e.g. `1.235M`).
pub(crate) fn format_token_millions(tokens: u64) -> String {
    format!("{:.3}M", tokens as f64 / 1_000_000.0)
}

/// Append the run's total input and output tokens to an agent status line.
pub(super) fn append_token_totals(
    status: &mut String,
    usage: Option<&git_centola_types::ContextUsage>,
) {
    let Some(usage) = usage else {
        return;
    };
    if let Some(input) = usage.input_tokens {
        status.push_str(" · input ");
        status.push_str(&format_token_millions(input));
    }
    if let Some(output) = usage.output_tokens {
        status.push_str(" · output ");
        status.push_str(&format_token_millions(output));
    }
}

/// Append the compact "current/total context" meter to a model-log status.
pub(super) fn append_context_usage(
    status: &mut String,
    usage: Option<&git_centola_types::ContextUsage>,
) {
    let Some(usage) = usage else {
        return;
    };
    let Some(tokens) = usage.tokens else {
        return;
    };
    if usage.window == 0 {
        return;
    }
    status.push_str(" · ");
    status.push_str(&context_ratio(tokens, usage.window, usage.estimated));
}

fn format_token_count(tokens: u32) -> String {
    if tokens < 1_000 {
        return tokens.to_string();
    }
    if tokens < 1_000_000 {
        let k = tokens as f64 / 1_000.0;
        if k < 99.95 {
            return trim_token_decimal(k, "k");
        }
        if k < 999.5 {
            return format!("{k:.0}k");
        }
        return trim_token_decimal(tokens as f64 / 1_000_000.0, "M");
    }
    let m = tokens as f64 / 1_000_000.0;
    if m < 99.95 {
        trim_token_decimal(m, "M")
    } else {
        format!("{m:.0}M")
    }
}

fn trim_token_decimal(value: f64, unit: &str) -> String {
    let text = format!("{value:.1}");
    let text = text.strip_suffix(".0").unwrap_or(&text);
    format!("{text}{unit}")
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
    RebaseMerge,
    Rebase,
}

/// Label shown in place of Pause while a pause request is in flight.
pub(super) const PAUSING_LABEL: &str = "Pausing…";

fn run_control_parts(control: RunControl) -> (crate::icons::Icon, &'static str, &'static str) {
    match control {
        RunControl::Pause => (crate::icons::Icon::Pause, "Pause", "Pause"),
        RunControl::Resume => (crate::icons::Icon::Play, "Resume", "Resume"),
        RunControl::Cancel => (crate::icons::Icon::Close, "Cancel", "Cancel"),
        RunControl::Discard => (crate::icons::Icon::Close, "Discard", "Discard"),
        RunControl::RebaseMerge => (
            crate::icons::Icon::Branch,
            "Rebase & merge",
            "Rebase & merge",
        ),
        RunControl::Rebase => (crate::icons::Icon::Branch, "Rebase", "Rebase"),
    }
}

pub(super) fn run_control_label(control: RunControl) -> &'static str {
    run_control_parts(control).1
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_token_counts_compactly() {
        assert_eq!(format_token_count(0), "0");
        assert_eq!(format_token_count(999), "999");
        assert_eq!(format_token_count(1_000), "1k");
        assert_eq!(format_token_count(12_345), "12.3k");
        assert_eq!(format_token_count(128_000), "128k");
        assert_eq!(format_token_count(999_499), "999k");
        assert_eq!(format_token_count(999_999), "1M");
        assert_eq!(format_token_count(1_000_000), "1M");
        assert_eq!(format_token_count(1_234_567), "1.2M");
        assert_eq!(format_token_count(2_500_000), "2.5M");
    }

    #[test]
    fn appends_context_usage_only_when_complete() {
        let mut status = "Agent Running".to_owned();
        append_context_usage(&mut status, None);
        assert_eq!(status, "Agent Running");

        let no_tokens = git_centola_types::ContextUsage::new(8192);
        append_context_usage(&mut status, Some(&no_tokens));
        assert_eq!(status, "Agent Running");

        let usage = git_centola_types::ContextUsage {
            tokens: Some(12_345),
            window: 128_000,
            estimated: true,
            input_tokens: None,
            output_tokens: None,
        };
        append_context_usage(&mut status, Some(&usage));
        assert_eq!(status, "Agent Running · ~12.3k/128k");
    }

    #[test]
    fn appends_token_totals_in_millions_before_context() {
        let mut status = "Agent Running · 2 prompts".to_owned();
        let usage = git_centola_types::ContextUsage {
            tokens: Some(12_345),
            window: 128_000,
            estimated: false,
            input_tokens: Some(1_235_000),
            output_tokens: Some(60_600),
        };
        append_token_totals(&mut status, Some(&usage));
        append_context_usage(&mut status, Some(&usage));
        assert_eq!(
            status,
            "Agent Running · 2 prompts · input 1.235M · output 0.061M · 12.3k/128k"
        );
    }

    #[test]
    fn formats_token_totals_as_millions_with_three_decimals() {
        assert_eq!(format_token_millions(0), "0.000M");
        assert_eq!(format_token_millions(999), "0.001M");
        assert_eq!(format_token_millions(500_000), "0.500M");
        assert_eq!(format_token_millions(1_234_567), "1.235M");
        assert_eq!(format_token_millions(12_000_000), "12.000M");
    }
}

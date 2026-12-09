use eframe::egui;

use super::{DialogAction, DialogMaximize, header_in_rect};
use crate::review::show_changes;
use crate::widgets::diff::DiffViewer;

const DEFAULT_SIZE: egui::Vec2 = egui::vec2(1100.0, 760.0);
const MIN_SIZE: egui::Vec2 = egui::vec2(480.0, 320.0);

#[derive(Debug, Default)]
pub struct CompareDialog {
    pub open: bool,
    pub base: String,
    pub head: String,
    pub changes: Option<git_centola_types::ReviewChanges>,
    pub selected_file: usize,
    pub viewer: DiffViewer,
    pub status: String,
    pub maximize: DialogMaximize,
    just_opened: bool,
    opened_frame: Option<u64>,
}

impl CompareDialog {
    pub fn start(&mut self, base: String, head: String) {
        self.open = true;
        self.base = base;
        self.head = head;
        self.changes = None;
        self.selected_file = 0;
        self.status = "Loading diff…".to_owned();
        self.viewer.reset();
        self.just_opened = true;
    }

    pub fn load_changes(&mut self, changes: git_centola_types::ReviewChanges) {
        if !self.open || changes.compare.is_none() {
            return;
        }
        self.changes = Some(changes);
        self.selected_file = 0;
        self.status.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context, ai_available: bool) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let frame = ctx.cumulative_frame_nr();
        if self.just_opened {
            self.just_opened = false;
            self.opened_frame = Some(frame);
        }
        let suppress_outside_click = self.opened_frame == Some(frame);
        let mut close = false;
        let backdrop = egui::Id::unique("compare-dialog-backdrop");
        egui::Modal::new(backdrop)
            .area(egui::Modal::default_area(backdrop).order(egui::Order::Middle))
            .frame(egui::Frame::NONE)
            .show(ctx, |_| {});
        let content = ctx.content_rect();
        let available = content.size() * 0.9;
        let default_size = egui::vec2(DEFAULT_SIZE.x.min(available.x), available.y).max(MIN_SIZE);
        self.maximize.toggle_on_title_double_click(ctx);
        let force_rect = self.maximize.take_force_rect();
        let rect_just_changed = force_rect.is_some();
        let maximized = self.maximize.is_maximized();
        let mut window = egui::Window::new("compare-dialog")
            .id(egui::Id::unique("compare-dialog"))
            .title_bar(false)
            .collapsible(false)
            .movable(false)
            .resizable(!maximized)
            .order(egui::Order::Foreground)
            .default_pos(content.center() - default_size * 0.5)
            .default_size(default_size)
            .min_size(MIN_SIZE);
        if let Some(rect) = force_rect {
            window = window.fixed_rect(rect).constrain(false);
        }
        let window = window.show(ctx, |ui| {
            if maximized {
                let size = ui.available_size();
                ui.set_min_size(size);
            }
            let margin = ui.style().spacing.window_margin.top as f32;
            let header = header_in_rect(
                ui,
                &format!("{} → {}", self.base, self.head),
                "Compare with this branch",
                margin,
            );
            close = header.close;
            self.maximize.set_title_rect(header.title_rect);
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            ui.horizontal_wrapped(|ui| {
                if ai_available
                    && ui
                        .add_enabled(
                            self.changes.is_some(),
                            egui::Button::new((crate::icons::agent_icon(16.0), "Review with AI"))
                                .gap(6.0),
                        )
                        .clicked()
                {
                    actions.push(DialogAction::StartCompareReview {
                        base: self.base.clone(),
                        head: self.head.clone(),
                    });
                }
                if let Some(compare) = self
                    .changes
                    .as_ref()
                    .and_then(|changes| changes.compare.as_ref())
                {
                    ui.weak(format!(
                        "{:?} · {} ahead / {} behind",
                        compare.mode, compare.ahead, compare.behind
                    ));
                }
            });
            ui.add_space(6.0);
            if let Some(changes) = &self.changes {
                let height = ui.available_height().max(160.0);
                show_changes(
                    ui,
                    changes,
                    &mut self.selected_file,
                    &mut self.viewer,
                    height,
                    "compare-dialog-files",
                );
            } else {
                ui.weak("Loading changed files…");
            }
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
        });
        if let Some(window) = &window {
            self.maximize.observe_rect(window.response.rect);
        }
        let resize_margin = ctx.global_style().visuals.resize_corner_size;
        let clicked_outside = !suppress_outside_click
            && !rect_just_changed
            && window.is_some_and(|window| {
                let rect = window.response.rect.expand(resize_margin);
                ctx.input(|input| input.pointer.any_click())
                    && ctx
                        .input(|input| input.pointer.interact_pos())
                        .is_some_and(|pos| !rect.contains(pos))
            });
        let escape = !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if close || clicked_outside || escape {
            self.open = false;
        }
        actions
    }
}

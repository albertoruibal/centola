use eframe::egui;

use super::{DialogMaximize, header_in_rect};
use crate::widgets::diff::DiffViewer;

const DEFAULT_SIZE: egui::Vec2 = egui::vec2(1100.0, 760.0);
const MIN_SIZE: egui::Vec2 = egui::vec2(480.0, 320.0);

#[derive(Debug, Default)]
pub struct DiffDialog {
    pub open: bool,
    pub path: String,
    pub subtitle: String,
    pub patch: String,
    pub viewer: DiffViewer,
    pub status: String,
    pub maximize: DialogMaximize,
    just_opened: bool,
    opened_frame: Option<u64>,
}

impl DiffDialog {
    pub fn start(&mut self, path: String, subtitle: String, patch: String) {
        self.open = true;
        self.path = path;
        self.subtitle = subtitle;
        self.patch = patch;
        self.status.clear();
        self.viewer.reset();
        self.just_opened = true;
    }

    pub fn start_loading(&mut self, path: String, subtitle: String) {
        self.start(path, subtitle, String::new());
        self.status = "Loading diff…".to_owned();
    }

    pub fn load(&mut self, path: String, patch: String) {
        if !self.open || self.path != path {
            return;
        }
        self.patch = patch;
        self.status.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<super::DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let frame = ctx.cumulative_frame_nr();
        if self.just_opened {
            self.just_opened = false;
            self.opened_frame = Some(frame);
        }
        let suppress_outside_click = self.opened_frame == Some(frame);
        let mut close = false;
        let backdrop = egui::Id::unique("diff-dialog-backdrop");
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
        let mut window = egui::Window::new("diff-dialog")
            .id(egui::Id::unique("diff-dialog"))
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
            let header = header_in_rect(ui, &self.path, &self.subtitle, margin);
            close = header.close;
            self.maximize.set_title_rect(header.title_rect);
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(8.0);
                let size = ui.available_size();
                ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                    self.viewer.show(ui, &self.patch, &self.path);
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
        Vec::new()
    }
}

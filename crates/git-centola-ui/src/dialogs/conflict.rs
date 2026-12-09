use eframe::egui;
use git_centola_types::{ConflictResolution, ConflictSides, OperationKind};

use super::{DialogAction, DialogMaximize, header_in_rect};
use crate::widgets::conflict::ConflictResolver;

const DEFAULT_SIZE: egui::Vec2 = egui::vec2(1100.0, 760.0);
const MIN_SIZE: egui::Vec2 = egui::vec2(640.0, 520.0);

#[derive(Debug, Default)]
pub struct ConflictDialog {
    pub open: bool,
    pub resolver: ConflictResolver,
    pub status: String,
    pub operation: Option<OperationKind>,
    pub maximize: DialogMaximize,
    just_opened: bool,
    opened_frame: Option<u64>,
}

impl ConflictDialog {
    pub fn start(&mut self, path: String) {
        self.open = true;
        self.resolver.begin(path);
        self.status = "Loading conflict…".to_owned();
        self.just_opened = true;
    }

    pub fn load(&mut self, sides: ConflictSides) {
        if !self.open {
            return;
        }
        self.resolver.load(
            sides.path,
            sides.base,
            sides.ours,
            sides.theirs,
            sides.result,
            sides.binary,
        );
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
        let backdrop = egui::Id::unique("conflict-dialog-backdrop");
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
        let mut window = egui::Window::new("conflict-dialog")
            .id(egui::Id::unique("conflict-dialog"))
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
            let subtitle = if self.resolver.binary {
                "Binary conflict".to_owned()
            } else {
                format!("{} conflict block(s)", self.resolver.blocks.len())
            };
            let header = header_in_rect(ui, &self.resolver.path, &subtitle, margin);
            close = header.close;
            self.maximize.set_title_rect(header.title_rect);
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                !self.resolver.binary,
                                egui::Button::new("Save & mark resolved"),
                            )
                            .clicked()
                        {
                            actions.push(DialogAction::ResolveConflict {
                                path: self.resolver.path.clone(),
                                content: self.resolver.result.clone(),
                            });
                            self.open = false;
                        }
                        let path = self.resolver.path.clone();
                        if ui.button("Use incoming file").clicked() {
                            actions.push(DialogAction::ResolveSide {
                                path: path.clone(),
                                side: ConflictResolution::Theirs,
                            });
                            self.open = false;
                        }
                        if ui.button("Use current file").clicked() {
                            actions.push(DialogAction::ResolveSide {
                                path,
                                side: ConflictResolution::Ours,
                            });
                            self.open = false;
                        }
                        if ai_available
                            && ui
                                .add(
                                    egui::Button::new((
                                        crate::icons::agent_icon(16.0),
                                        "Fix with AI",
                                    ))
                                    .gap(6.0),
                                )
                                .clicked()
                        {
                            actions.push(DialogAction::ProposeConflictFix {
                                path: self.resolver.path.clone(),
                                provider_id: None,
                            });
                        }
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(8.0);
                let size = ui.available_size();
                ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                    self.resolver.show_body(ui, self.operation);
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

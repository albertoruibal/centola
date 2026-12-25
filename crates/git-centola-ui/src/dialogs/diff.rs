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
        if self.patch != patch {
            self.patch = patch;
            self.viewer.reset();
        }
        self.status.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<super::DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let (window, meta) = super::begin_modal_window(
            ctx,
            "diff-dialog",
            egui::Id::unique("diff-dialog"),
            DEFAULT_SIZE,
            MIN_SIZE,
            false,
            &mut self.maximize,
            &mut self.just_opened,
            &mut self.opened_frame,
        );
        let mut close = false;
        let window = window.show(ctx, |ui| {
            if meta.maximized {
                let size = ui.available_size();
                ui.set_min_size(size);
            }
            let margin = ui.style().spacing.window_margin.top as f32;
            let header = header_in_rect(ui, &self.path, &self.subtitle, margin);
            close = header.close;
            self.maximize.set_title_rect(header.title_rect);
            let status = self.status.clone();
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                super::footer_bar(ui, &status, |ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
                ui.add_space(8.0);
                let size = ui.available_size();
                ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                    self.viewer.show(ui, &self.patch, &self.path);
                });
            });
        });
        if super::finish_modal_window(
            ctx,
            &meta,
            &mut self.maximize,
            window.as_ref().map(|window| window.response.rect),
            close,
        ) {
            self.open = false;
        }
        Vec::new()
    }
}

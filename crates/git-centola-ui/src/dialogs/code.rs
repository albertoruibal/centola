use eframe::egui;
use git_centola_types::FileContents;

use super::header;
use crate::widgets::code_editor::{CodeViewer, show_readonly};
use crate::widgets::highlight::language_label;

#[derive(Debug, Default)]
pub struct CodeDialog {
    pub open: bool,
    pub hash: Option<String>,
    pub viewer: CodeViewer,
    pub status: String,
}

impl CodeDialog {
    pub fn start(&mut self, path: String, hash: Option<String>) {
        self.open = true;
        self.hash = hash;
        self.viewer = CodeViewer::default();
        self.viewer.path = path;
        self.status = "Loading file…".to_owned();
    }

    pub fn load(&mut self, contents: FileContents) {
        if !self.open {
            return;
        }
        let text = contents.modified.or(contents.original).unwrap_or_default();
        self.viewer.load(contents.path, text, contents.binary);
        self.status.clear();
    }

    pub fn load_working(&mut self, path: String, content: String) {
        if !self.open {
            return;
        }
        self.viewer.load(path, content, false);
        self.status.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<super::DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("code-dialog"), |ui| {
            ui.set_width(760.0);
            let subtitle = match &self.hash {
                Some(hash) => format!(
                    "{} · commit {} · read-only",
                    language_label(&self.viewer.path),
                    super::short(hash, 8)
                ),
                None => format!(
                    "{} · working tree · read-only",
                    language_label(&self.viewer.path)
                ),
            };
            close = header(ui, &self.viewer.path, &subtitle);
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            ui.allocate_ui(egui::vec2(ui.available_width(), 460.0), |ui| {
                show_readonly(
                    ui,
                    &self.viewer.path,
                    &self.viewer.content,
                    self.viewer.binary,
                );
            });
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        });
        if close || response.should_close() {
            self.open = false;
        }
        Vec::new()
    }
}

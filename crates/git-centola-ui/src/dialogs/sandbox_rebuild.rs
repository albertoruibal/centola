use eframe::egui;

use super::{DialogAction, DialogMaximize, header_in_rect};

const DEFAULT_SIZE: egui::Vec2 = egui::vec2(760.0, 560.0);
const MIN_SIZE: egui::Vec2 = egui::vec2(480.0, 300.0);
const LOG_MAX_LINES: usize = 4000;

/// Progress and build output while the shared sandbox image is rebuilt.
#[derive(Debug, Default)]
pub struct SandboxRebuildDialog {
    pub open: bool,
    pub running: bool,
    pub status: String,
    pub log: Vec<String>,
    pub image: Option<String>,
    pub error: Option<String>,
    pub clean: bool,
    pub maximize: DialogMaximize,
    just_opened: bool,
    opened_frame: Option<u64>,
}

impl SandboxRebuildDialog {
    pub fn start(&mut self, clean: bool) {
        self.open = true;
        self.running = true;
        self.clean = clean;
        self.status = if clean {
            "Preparing clean sandbox rebuild…".to_owned()
        } else {
            "Preparing sandbox rebuild…".to_owned()
        };
        self.log.clear();
        self.image = None;
        self.error = None;
        self.just_opened = true;
    }

    pub fn accepts_log(&self) -> bool {
        self.open && self.running
    }

    pub fn progress(&mut self, message: impl Into<String>) {
        if self.running {
            self.status = message.into();
        }
    }

    pub fn log(&mut self, line: impl Into<String>) {
        let line = line.into();
        if line.trim().is_empty() {
            return;
        }
        self.log.push(line);
        if self.log.len() > LOG_MAX_LINES {
            let drop = self.log.len() - LOG_MAX_LINES;
            self.log.drain(..drop);
        }
    }

    pub fn finish(&mut self, image: impl Into<String>) {
        let image = image.into();
        self.running = false;
        self.status = format!("Sandboxes rebuilt: {image}");
        self.error = None;
        self.image = Some(image);
    }

    pub fn fail(&mut self, error: impl Into<String>) {
        let error = error.into();
        self.running = false;
        self.status = format!("Sandbox rebuild failed: {error}");
        self.error = Some(error);
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let (window, meta) = super::begin_modal_window(
            ctx,
            "sandbox-rebuild-dialog",
            egui::Id::unique("sandbox-rebuild-dialog"),
            DEFAULT_SIZE,
            MIN_SIZE,
            true,
            &mut self.maximize,
            &mut self.just_opened,
            &mut self.opened_frame,
        );
        let mut close = false;
        let running = self.running;
        let failed = self.error.is_some();
        let title = if running && self.clean {
            "Rebuilding sandboxes (clean)"
        } else if running {
            "Rebuilding sandboxes"
        } else if failed {
            "Sandbox rebuild failed"
        } else {
            "Sandboxes rebuilt"
        };
        let status = self.status.clone();
        let log = &self.log;
        let window = window.show(ctx, |ui| {
            if meta.maximized {
                let size = ui.available_size();
                ui.set_min_size(size);
            }
            let margin = ui.style().spacing.window_margin.top as f32;
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
            ui.spacing_mut().button_padding = egui::vec2(12.0, 6.0);
            ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(30.0);
            ui.spacing_mut().extra_text_line_spacing = 2.0;
            let header = header_in_rect(
                ui,
                title,
                "The coder, reviewer, and auditor run commands in this image.",
                margin,
            );
            close = header.close;
            self.maximize.set_title_rect(header.title_rect);
            let palette = *crate::theme::active_palette(ui);
            ui.horizontal(|ui| {
                if running {
                    ui.add(egui::Spinner::new().size(16.0));
                } else if failed {
                    ui.label(
                        egui::RichText::new("Build failed")
                            .strong()
                            .color(palette.danger),
                    );
                } else {
                    ui.label(egui::RichText::new("Build complete").strong());
                }
                ui.add(
                    egui::Label::new(egui::RichText::new(&status))
                        .truncate()
                        .selectable(true),
                );
            });
            ui.add_space(6.0);
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                super::footer_bar(ui, "", |ui| {
                    if ui
                        .add_enabled(!running, egui::Button::new("Close"))
                        .clicked()
                    {
                        close = true;
                    }
                });
                ui.add_space(8.0);
                let size = ui.available_size();
                ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                    egui::Frame::new()
                        .fill(palette.control())
                        .stroke(egui::Stroke::new(1.0, palette.border))
                        .corner_radius(4.0)
                        .inner_margin(8)
                        .show(ui, |ui| {
                            let body_height = ui.available_height().max(80.0);
                            egui::ScrollArea::vertical()
                                .id_salt("sandbox-rebuild-log")
                                .auto_shrink([false, false])
                                .max_height(body_height)
                                .min_scrolled_height(body_height)
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    if log.is_empty() {
                                        ui.weak(if running {
                                            "Waiting for build output…"
                                        } else {
                                            "No build output."
                                        });
                                    } else {
                                        for line in log {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(line).monospace(),
                                                )
                                                .wrap()
                                                .selectable(true),
                                            );
                                        }
                                    }
                                });
                        });
                });
            });
        });
        let dismissed = super::finish_modal_window(
            ctx,
            &meta,
            &mut self.maximize,
            window.as_ref().map(|window| window.response.rect),
            close,
        );
        if dismissed && !running {
            self.open = false;
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_progress_log_and_completion() {
        let mut dialog = SandboxRebuildDialog::default();
        dialog.start(false);
        assert!(dialog.open && dialog.running);
        dialog.progress("Building base sandbox image…");
        assert_eq!(dialog.status, "Building base sandbox image…");
        dialog.log("STEP 1: FROM debian:stable-slim");
        dialog.log("   ");
        assert_eq!(dialog.log, vec!["STEP 1: FROM debian:stable-slim"]);
        assert!(dialog.accepts_log());

        dialog.finish("centola-coder-build:abc");
        assert!(dialog.open && !dialog.running);
        assert!(!dialog.accepts_log());
        assert_eq!(dialog.image.as_deref(), Some("centola-coder-build:abc"));
        assert!(dialog.status.contains("centola-coder-build:abc"));
    }

    #[test]
    fn failed_rebuild_keeps_the_log_and_clears_running() {
        let mut dialog = SandboxRebuildDialog::default();
        dialog.start(false);
        dialog.log("error: failed to solve");
        dialog.fail("failed to build the coder image");

        assert!(dialog.open && !dialog.running);
        assert_eq!(dialog.log, vec!["error: failed to solve"]);
        assert_eq!(
            dialog.error.as_deref(),
            Some("failed to build the coder image")
        );
        assert!(dialog.status.contains("failed to build the coder image"));
    }

    #[test]
    fn progress_after_completion_does_not_overwrite_the_result() {
        let mut dialog = SandboxRebuildDialog::default();
        dialog.start(false);
        dialog.finish("image:tag");
        dialog.progress("stale");

        assert!(dialog.status.contains("image:tag"));
    }

    #[test]
    fn caps_the_log_size() {
        let mut dialog = SandboxRebuildDialog::default();
        dialog.start(false);
        for index in 0..(LOG_MAX_LINES + 5) {
            dialog.log(format!("line {index}"));
        }
        assert_eq!(dialog.log.len(), LOG_MAX_LINES);
        assert_eq!(dialog.log.first().map(String::as_str), Some("line 5"));
    }
}

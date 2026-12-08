use std::borrow::Cow;

use eframe::egui::{self, Color32, FontId, TextStyle};

use crate::widgets::highlight::{HighlightPalette, append_highlighted, language_for_path};

/// Model logs embed whole diffs as JSON strings, so a single logical line can
/// be megabytes long. Laying out such a line freezes egui; clip it for display
/// while keeping the full text available to the rest of the app.
const MAX_DISPLAY_LINE_CHARS: usize = 4096;
const MAX_DISPLAY_LINE_BYTES: usize = MAX_DISPLAY_LINE_CHARS * 4;

fn display_line(line: &str) -> Cow<'_, str> {
    if line.len() <= MAX_DISPLAY_LINE_BYTES {
        return Cow::Borrowed(line);
    }
    let clipped: String = line.chars().take(MAX_DISPLAY_LINE_CHARS).collect();
    let remaining = line.chars().count().saturating_sub(MAX_DISPLAY_LINE_CHARS);
    Cow::Owned(format!(
        "{clipped} … [line clipped, {remaining} more chars]"
    ))
}

#[derive(Debug, Clone, Default)]
pub struct CodeViewer {
    pub path: String,
    pub content: String,
    pub binary: bool,
    pub editable: bool,
}

impl CodeViewer {
    pub fn load(&mut self, path: impl Into<String>, content: impl Into<String>, binary: bool) {
        self.path = path.into();
        self.content = content.into();
        self.binary = binary;
    }

    pub fn clear(&mut self) {
        self.path.clear();
        self.content.clear();
        self.binary = false;
    }

    pub fn is_empty(&self) -> bool {
        self.path.is_empty() && self.content.is_empty()
    }
}

/// Read-only, syntax-highlighted file viewer with line numbers and virtualized rows.
pub fn show_readonly(ui: &mut egui::Ui, path: &str, content: &str, binary: bool) {
    if binary {
        ui.label("Binary file — cannot display.");
        return;
    }
    let language = language_for_path(path);
    let palette = HighlightPalette::for_visuals(ui.visuals());
    let base = ui.visuals().text_color();
    let font = FontId::monospace(12.0);
    let row_height = ui.text_style_height(&TextStyle::Monospace).max(14.0);
    let lines: Vec<&str> = if content.is_empty() {
        Vec::new()
    } else {
        content.split('\n').collect()
    };
    let gutter_width = format!("{}", lines.len().max(1)).len().max(3);
    egui::ScrollArea::both()
        .id_salt(("code-viewer", path))
        .auto_shrink([false, false])
        .show_rows(ui, row_height, lines.len(), |ui, range| {
            for index in range {
                let line = lines.get(index).copied().unwrap_or_default();
                let display = display_line(line);
                let mut job = egui::text::LayoutJob::default();
                job.append(
                    &format!("{:>width$}  ", index + 1, width = gutter_width),
                    0.0,
                    egui::TextFormat {
                        font_id: font.clone(),
                        color: Color32::GRAY,
                        ..Default::default()
                    },
                );
                append_highlighted(&mut job, &display, language, &font, palette, base);
                if job.sections.is_empty() {
                    job.append(
                        " ",
                        0.0,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: base,
                            ..Default::default()
                        },
                    );
                }
                ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
            }
        });
}

/// Editable code area used by the conflict Result pane.
pub fn show_editable(ui: &mut egui::Ui, content: &mut String, rows: usize) -> egui::Response {
    egui::ScrollArea::both()
        .id_salt("code-editor")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(content)
                    .code_editor()
                    .desired_width(f32::INFINITY)
                    .desired_rows(rows),
            )
        })
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_and_clearing_content() {
        let mut viewer = CodeViewer::default();
        viewer.load("src/main.rs", "fn main() {}\n", false);
        assert_eq!(viewer.path, "src/main.rs");
        assert!(!viewer.is_empty());
        viewer.clear();
        assert!(viewer.is_empty());
    }
}

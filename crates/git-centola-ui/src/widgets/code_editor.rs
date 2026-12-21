use std::borrow::Cow;

use eframe::egui::{self, FontId, TextStyle};

use crate::widgets::highlight::{
    HighlightPalette, Language, append_highlighted, language_for_path,
};
use crate::widgets::line::{code_line_parts, show_line_parts};

/// Model logs embed whole diffs as JSON strings, so a single logical line can
/// be megabytes long. Laying out such a line freezes egui; clip it for display
/// while keeping the full text available to the rest of the app.
const MAX_DISPLAY_LINE_CHARS: usize = 4096;
const MAX_DISPLAY_LINE_BYTES: usize = MAX_DISPLAY_LINE_CHARS * 4;

fn display_line(line: &str) -> Cow<'_, str> {
    if line.len() <= MAX_DISPLAY_LINE_CHARS {
        return Cow::Borrowed(line);
    }
    let chars = line.chars().count();
    if line.len() <= MAX_DISPLAY_LINE_BYTES && chars <= MAX_DISPLAY_LINE_CHARS {
        return Cow::Borrowed(line);
    }
    let clipped: String = line.chars().take(MAX_DISPLAY_LINE_CHARS).collect();
    let remaining = chars.saturating_sub(MAX_DISPLAY_LINE_CHARS);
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
                let parts = code_line_parts(
                    index + 1,
                    gutter_width,
                    &display,
                    language,
                    &palette,
                    base,
                    &font,
                );
                show_line_parts(ui, parts, egui::TextWrapMode::Extend);
            }
        });
}

/// Read-only viewer that wraps long lines instead of scrolling horizontally.
///
/// Wrapped lines have variable visual height, so this cannot use the fixed-height
/// row virtualization in [`show_readonly`]. It is meant for prose-like content
/// such as the model output, not for large source files.
pub fn show_readonly_wrapped(ui: &mut egui::Ui, path: &str, content: &str, binary: bool) {
    if binary {
        ui.label("Binary file — cannot display.");
        return;
    }
    let language = language_for_path(path);
    let palette = HighlightPalette::for_visuals(ui.visuals());
    let base = ui.visuals().text_color();
    let font = FontId::monospace(12.0);
    let lines: Vec<&str> = if content.is_empty() {
        Vec::new()
    } else {
        content.split('\n').collect()
    };
    let gutter_width = format!("{}", lines.len().max(1)).len().max(3);
    egui::ScrollArea::vertical()
        .id_salt(("code-viewer-wrapped", path))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (index, line) in lines.iter().enumerate() {
                let display = display_line(line);
                let mut parts = code_line_parts(
                    index + 1,
                    gutter_width,
                    &display,
                    language,
                    &palette,
                    base,
                    &font,
                );
                parts.content.wrap.break_anywhere = true;
                show_line_parts(ui, parts, egui::TextWrapMode::Wrap);
            }
        });
}

/// Editable code area used by the conflict Result pane.
///
/// When `scroll_y` is set, the surrounding scroll area is forced to that
/// offset (used to follow the source panes). It returns the offset the editor
/// actually settled on and the largest offset it supports.
pub fn show_editable(
    ui: &mut egui::Ui,
    path: &str,
    content: &mut String,
    rows: usize,
    scroll_y: Option<f32>,
) -> (f32, f32) {
    let language = language_for_path(path);
    let font_id = egui::TextStyle::Monospace.resolve(ui.style());
    let line_height =
        ui.fonts_mut(|fonts| fonts.row_height(&font_id)) + ui.spacing().extra_text_line_spacing;
    let mut layouter = |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, wrap_width: f32| {
        let job = highlighted_code_job(ui, buffer.as_str(), language, wrap_width);
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    let mut area = egui::ScrollArea::both()
        .id_salt("code-editor")
        .auto_shrink([false, false]);
    if let Some(scroll_y) = scroll_y {
        area = area.vertical_scroll_offset(scroll_y);
    }
    let output = area.show(ui, |ui| {
        let numbers = line_number_job(ui, content.as_str(), &font_id, line_height);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add(
                egui::Label::new(numbers)
                    .selectable(false)
                    .wrap_mode(egui::TextWrapMode::Extend),
            );
            ui.add(
                egui::TextEdit::multiline(content)
                    .code_editor()
                    .desired_width(f32::INFINITY)
                    .desired_rows(rows)
                    .margin(egui::Margin {
                        left: 6,
                        right: 4,
                        top: 0,
                        bottom: 0,
                    })
                    .layouter(&mut layouter),
            );
        });
    });
    (
        output.state.clamped_offset().y,
        (output.content_size.y - output.inner_rect.height()).max(0.0),
    )
}

/// Build the line-number gutter with the same line height as the editor text.
fn line_number_job(
    ui: &egui::Ui,
    content: &str,
    font_id: &egui::FontId,
    line_height: f32,
) -> egui::text::LayoutJob {
    let count = content.split('\n').count().max(1);
    let width = count.to_string().len();
    let mut text = String::new();
    for number in 1..=count {
        if number > 1 {
            text.push('\n');
        }
        text.push_str(&format!("{number:>width$} "));
    }
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    job.keep_trailing_whitespace = true;
    job.append(
        &text,
        0.0,
        egui::TextFormat {
            font_id: font_id.clone(),
            color: ui.visuals().text_color().gamma_multiply(0.5),
            line_height: Some(line_height),
            ..Default::default()
        },
    );
    job
}

/// Build a syntax-highlighted layout job that keeps the source text intact, so
/// the editable text area still maps clicks and carets to the right characters.
fn highlighted_code_job(
    ui: &egui::Ui,
    text: &str,
    language: Language,
    wrap_width: f32,
) -> egui::text::LayoutJob {
    let font_id = egui::TextStyle::Monospace.resolve(ui.style());
    let palette = HighlightPalette::for_visuals(ui.visuals());
    let base = ui.visuals().text_color();
    let line_height =
        ui.fonts_mut(|fonts| fonts.row_height(&font_id)) + ui.spacing().extra_text_line_spacing;
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;
    job.keep_trailing_whitespace = true;
    for segment in text.split_inclusive('\n') {
        let (line, newline) = match segment.strip_suffix('\n') {
            Some(line) => (line, true),
            None => (segment, false),
        };
        append_highlighted(&mut job, line, language, &font_id, palette, base);
        if newline {
            job.append(
                "\n",
                0.0,
                egui::TextFormat {
                    font_id: font_id.clone(),
                    color: base,
                    ..Default::default()
                },
            );
        }
    }
    if job.sections.is_empty() {
        job.append(
            "",
            0.0,
            egui::TextFormat {
                font_id: font_id.clone(),
                color: base,
                ..Default::default()
            },
        );
    }
    for section in &mut job.sections {
        section.format.line_height = Some(line_height);
    }
    job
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

    #[test]
    fn editable_editor_keeps_the_text_and_highlights_it() {
        egui::__run_test_ui(|ui| {
            let text = "fn main() {\n    let x = 42;\n}\n";
            let job = highlighted_code_job(ui, text, Language::Rust, f32::INFINITY);
            assert_eq!(job.text, text);
            let palette = HighlightPalette::for_visuals(ui.visuals());
            let colors: Vec<_> = job
                .sections
                .iter()
                .map(|section| section.format.color)
                .collect();
            assert!(
                colors.contains(&palette.keyword),
                "keywords should be highlighted: {colors:?}"
            );
            assert!(
                colors.contains(&palette.number),
                "numbers should be highlighted: {colors:?}"
            );
        });
    }

    #[test]
    fn line_number_gutter_matches_the_editor_lines() {
        egui::__run_test_ui(|ui| {
            let font_id = TextStyle::Monospace.resolve(ui.style());
            let line_height = ui.fonts_mut(|fonts| fonts.row_height(&font_id));
            let job = line_number_job(ui, "a\nb\nc", &font_id, line_height);
            assert_eq!(job.text, "1 \n2 \n3 ");
            let job = line_number_job(ui, "a\n", &font_id, line_height);
            assert_eq!(job.text, "1 \n2 ");
        });
    }

    #[test]
    fn empty_editor_text_still_lays_out_one_line() {
        egui::__run_test_ui(|ui| {
            let job = highlighted_code_job(ui, "", Language::Plain, 120.0);
            assert_eq!(job.text, "");
            assert!(!job.sections.is_empty());
        });
    }

    #[test]
    fn line_numbers_stay_out_of_the_selectable_content() {
        let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(12.0);
        let base = egui::Color32::from_rgb(232, 236, 242);

        let parts = code_line_parts(
            12,
            3,
            "let x = 1;",
            language_for_path("x.rs"),
            &palette,
            base,
            &font,
        );
        assert!(parts.gutter.text.contains("12"));
        assert_eq!(parts.content.text, "let x = 1;");
        assert!(!parts.content.text.contains("12"));
    }
}

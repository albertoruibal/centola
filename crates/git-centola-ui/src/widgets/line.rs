use std::borrow::Cow;

use eframe::egui::{self, Color32, FontId};

use crate::widgets::highlight::{HighlightPalette, Language, append_highlighted};

/// Model logs embed whole diffs as JSON strings, so a single logical line can
/// be megabytes long. Laying out such a line freezes egui; clip it for display
/// while keeping the full text available to the rest of the app.
pub(crate) const MAX_DISPLAY_LINE_CHARS: usize = 4096;

pub(crate) fn display_line(line: &str) -> Cow<'_, str> {
    if line.len() <= MAX_DISPLAY_LINE_CHARS {
        return Cow::Borrowed(line);
    }
    let Some((end, _)) = line.char_indices().nth(MAX_DISPLAY_LINE_CHARS) else {
        return Cow::Borrowed(line);
    };
    let clipped = &line[..end];
    let remaining_bytes = line.len() - end;
    Cow::Owned(format!(
        "{clipped} … [line clipped, {remaining_bytes} more bytes]"
    ))
}

/// A rendered line split into its non-selectable gutter (line numbers and diff
/// markers) and its selectable content (the code itself).
pub(crate) struct LineParts {
    pub gutter: egui::text::LayoutJob,
    pub content: egui::text::LayoutJob,
}

impl LineParts {
    /// Combine the gutter and content back into one layout job. Only used by
    /// tests that inspect a row as a single text layout.
    #[cfg(test)]
    pub(crate) fn combined(self) -> egui::text::LayoutJob {
        let mut job = self.gutter;
        let offset = job.text.len();
        job.text.push_str(&self.content.text);
        for mut section in self.content.sections {
            section.byte_range =
                (section.byte_range.start + offset)..(section.byte_range.end + offset);
            job.sections.push(section);
        }
        job
    }
}

/// Ensure a content job has at least one glyph so an empty line still lays out
/// with the correct height and stays selectable.
pub(crate) fn ensure_content(
    job: &mut egui::text::LayoutJob,
    font: &FontId,
    color: Color32,
    background: Color32,
) {
    if job.sections.is_empty() {
        job.append(
            " ",
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                background,
                ..Default::default()
            },
        );
    }
}

/// Highlighted code for a line of the read-only viewer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn code_line_parts(
    number: usize,
    gutter_width: usize,
    display: &str,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) -> LineParts {
    let mut gutter = egui::text::LayoutJob::default();
    gutter.append(
        &format!("{:>width$}  ", number, width = gutter_width),
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            color: Color32::GRAY,
            ..Default::default()
        },
    );
    let mut content = egui::text::LayoutJob::default();
    append_highlighted(&mut content, display, language, font, *palette, base);
    ensure_content(&mut content, font, base, Color32::TRANSPARENT);
    LineParts { gutter, content }
}

/// Render a line's non-selectable gutter next to its selectable content.
///
/// egui only records selectable labels for text selection, so the gutter can
/// never be included in a selection or a copy, while selecting across several
/// content labels still works.
pub(crate) fn show_line_parts(
    ui: &mut egui::Ui,
    parts: LineParts,
    wrap: egui::TextWrapMode,
) -> egui::Response {
    // `Ui::horizontal` reserves `interact_size.y` as its initial height. That
    // leaves a gap taller than half a text row, which egui treats as a paragraph
    // break when copying a multi-line selection. Size the row to its text so a
    // selection across lines copies one line per row.
    let interact_height = ui.spacing().interact_size.y;
    ui.spacing_mut().interact_size.y = 0.0;
    let mut response = None;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if !parts.gutter.text.is_empty() {
            ui.add(
                egui::Label::new(parts.gutter)
                    .selectable(false)
                    .wrap_mode(egui::TextWrapMode::Extend),
            );
        }
        response = Some(ui.add(egui::Label::new(parts.content).wrap_mode(wrap)));
    });
    ui.spacing_mut().interact_size.y = interact_height;
    response.expect("a line row always has content")
}

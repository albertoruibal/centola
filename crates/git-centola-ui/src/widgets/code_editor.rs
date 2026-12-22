use std::borrow::Cow;
use std::ops::Range;

use eframe::egui::{self, Color32, FontId, TextStyle};
use git_centola_types::BlameLine;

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

fn editor_text_frame(ui: &egui::Ui) -> egui::Frame {
    let visuals = ui.visuals();
    egui::Frame::new()
        .fill(visuals.text_edit_bg_color())
        .stroke(egui::Stroke::NONE)
        .corner_radius(visuals.widgets.inactive.corner_radius)
        .inner_margin(egui::Margin {
            left: 6,
            right: 4,
            top: 0,
            bottom: 0,
        })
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
        let job = highlighted_code_job(ui, buffer.as_str(), language, wrap_width, None);
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    let mut area = egui::ScrollArea::both()
        .id_salt("code-editor")
        .auto_shrink([false, false]);
    if let Some(scroll_y) = scroll_y {
        area = area.vertical_scroll_offset(scroll_y);
    }
    let output = area.show(ui, |ui| {
        let numbers = line_number_job(ui, content.as_str(), &font_id, line_height, 1);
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
                    .frame(editor_text_frame(ui))
                    .layouter(&mut layouter),
            );
        });
    });
    (
        output.state.clamped_offset().y,
        (output.content_size.y - output.inner_rect.height()).max(0.0),
    )
}

/// Editable code area with line numbers starting at `first_line` and optional
/// line background styling. Used inline by the reviewer suggestion editor.
pub fn show_editable_numbered(
    ui: &mut egui::Ui,
    id_salt: &str,
    path: &str,
    content: &mut String,
    rows: usize,
    first_line: u32,
    line_background: Option<Color32>,
) -> egui::Response {
    let language = language_for_path(path);
    let font_id = egui::TextStyle::Monospace.resolve(ui.style());
    let line_height =
        ui.fonts_mut(|fonts| fonts.row_height(&font_id)) + ui.spacing().extra_text_line_spacing;
    let mut layouter = |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, wrap_width: f32| {
        let job = highlighted_code_job(ui, buffer.as_str(), language, wrap_width, line_background);
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    let visible_rows = content.split('\n').count().max(rows).min(12);
    let max_height = line_height * visible_rows as f32 + 12.0;
    egui::ScrollArea::both()
        .id_salt(("code-editor", id_salt))
        .auto_shrink([false, true])
        .max_height(max_height)
        .show(ui, |ui| {
            let numbers = line_number_job(ui, content.as_str(), &font_id, line_height, first_line);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add(
                    egui::Label::new(numbers)
                        .selectable(false)
                        .wrap_mode(egui::TextWrapMode::Extend),
                );
                ui.add(
                    egui::TextEdit::multiline(content)
                        .id_salt(id_salt)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(rows)
                        .frame(editor_text_frame(ui))
                        .layouter(&mut layouter),
                )
            })
            .inner
        })
        .inner
}

/// Read-only syntax-highlighted content with line numbers starting at
/// `first_line` and optional line background styling.
pub fn show_readonly_numbered(
    ui: &mut egui::Ui,
    id_salt: &str,
    path: &str,
    content: &str,
    first_line: u32,
    line_background: Option<Color32>,
) {
    let language = language_for_path(path);
    let palette = HighlightPalette::for_visuals(ui.visuals());
    let base = ui.visuals().text_color();
    let font = FontId::monospace(12.0);
    let lines: Vec<&str> = content.split('\n').collect();
    let last_line = first_line.saturating_add(lines.len().saturating_sub(1) as u32);
    let gutter_width = last_line.to_string().len().max(3);
    egui::ScrollArea::horizontal()
        .id_salt(("code-viewer", id_salt))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (index, line) in lines.iter().enumerate() {
                let display = display_line(line);
                let mut parts = code_line_parts(
                    first_line as usize + index,
                    gutter_width,
                    &display,
                    language,
                    &palette,
                    base,
                    &font,
                );
                if let Some(background) = line_background {
                    for section in &mut parts.content.sections {
                        section.format.background = background;
                    }
                }
                show_line_parts(ui, parts, egui::TextWrapMode::Extend);
            }
        });
}

pub struct EditorView<'a> {
    pub id_salt: &'a str,
    pub path: &'a str,
    pub content: &'a mut String,
    pub rows: usize,
    pub matches: &'a [Range<usize>],
    pub current_match: Option<usize>,
    pub blame: Option<&'a [BlameLine]>,
    pub scroll_to_line: Option<u32>,
}

pub struct EditorOutput {
    pub response: egui::Response,
    pub blame_commit_clicked: Option<String>,
}

/// Editable syntax-highlighted code area with line numbers, optional search
/// match highlighting, optional blame annotations, and scroll-to-line support.
pub fn show_editor(ui: &mut egui::Ui, view: EditorView<'_>) -> EditorOutput {
    let language = language_for_path(view.path);
    let font_id = egui::TextStyle::Monospace.resolve(ui.style());
    let line_height =
        ui.fonts_mut(|fonts| fonts.row_height(&font_id)) + ui.spacing().extra_text_line_spacing;
    let row_height = layout_row_height(ui, line_height);
    let matches = view.matches;
    let current_match = view.current_match;
    let mut layouter = |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, wrap_width: f32| {
        let job = highlighted_editor_job(
            ui,
            buffer.as_str(),
            language,
            wrap_width,
            matches,
            current_match,
        );
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    let mut area = egui::ScrollArea::both()
        .id_salt(("code-editor", view.id_salt))
        .auto_shrink([false, false]);
    if let Some(line) = view.scroll_to_line {
        area = area.vertical_scroll_offset((line.saturating_sub(1) as f32) * row_height);
    }
    let blame = view.blame;
    let content = view.content;
    let rows = view.rows;
    let id_salt = view.id_salt;
    let mut blame_commit_clicked = None;
    let output = area.show(ui, |ui| {
        let count = content.split('\n').count().max(1);
        let numbers = editor_gutter_job(ui, content, &font_id, line_height);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if let Some(blame) = blame {
                blame_commit_clicked = blame_gutter(ui, blame, count, row_height, &font_id);
            }
            ui.add(
                egui::Label::new(numbers)
                    .selectable(false)
                    .wrap_mode(egui::TextWrapMode::Extend),
            );
            ui.add(
                egui::TextEdit::multiline(content)
                    .id_salt(id_salt)
                    .code_editor()
                    .desired_width(f32::INFINITY)
                    .desired_rows(rows)
                    .frame(editor_text_frame(ui))
                    .layouter(&mut layouter),
            )
        })
        .inner
    });
    EditorOutput {
        response: output.inner,
        blame_commit_clicked,
    }
}

/// egui rounds every laid-out text row to a whole pixel, so geometry drawn
/// next to the editor must use the same rounded row pitch to stay aligned.
fn layout_row_height(ui: &egui::Ui, line_height: f32) -> f32 {
    let pixels_per_point = ui.ctx().pixels_per_point();
    if pixels_per_point > 0.0 {
        (line_height * pixels_per_point).round() / pixels_per_point
    } else {
        line_height
    }
}

const BLAME_GUTTER_WIDTH: f32 = 108.0;
const BLAME_PADDING: f32 = 6.0;
const BLAME_AVATAR_SIZE: f32 = 16.0;

fn editor_gutter_job(
    ui: &egui::Ui,
    content: &str,
    font_id: &egui::FontId,
    line_height: f32,
) -> egui::text::LayoutJob {
    let count = content.split('\n').count().max(1);
    let width = count.to_string().len().max(3);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    job.keep_trailing_whitespace = true;
    for offset in 0..count {
        if offset > 0 {
            job.append(
                "\n",
                0.0,
                egui::TextFormat {
                    font_id: font_id.clone(),
                    line_height: Some(line_height),
                    color: Color32::TRANSPARENT,
                    ..Default::default()
                },
            );
        }
        let number = offset + 1;
        job.append(
            &format!("{number:>width$} "),
            0.0,
            egui::TextFormat {
                font_id: font_id.clone(),
                color: ui.visuals().text_color().gamma_multiply(0.5),
                line_height: Some(line_height),
                ..Default::default()
            },
        );
    }
    job
}

fn blame_info_text(entry: &BlameLine, now: i64, hovered: bool) -> String {
    if hovered {
        return entry.short_commit.clone();
    }
    if entry.author_time > 0 {
        crate::dates::relative_time(entry.author_time, now)
    } else {
        String::new()
    }
}

fn blame_line_at(
    rect: egui::Rect,
    count: usize,
    line_height: f32,
    pos: egui::Pos2,
) -> Option<usize> {
    if line_height <= 0.0 || !rect.contains(pos) {
        return None;
    }
    let row = ((pos.y - rect.top()) / line_height).floor() as isize;
    if row < 0 {
        return None;
    }
    let row = row as usize;
    (row < count).then_some(row)
}

fn blame_gutter(
    ui: &mut egui::Ui,
    blame: &[BlameLine],
    count: usize,
    line_height: f32,
    font_id: &egui::FontId,
) -> Option<String> {
    let mut by_line: Vec<Option<&BlameLine>> = vec![None; count];
    for entry in blame {
        if let Some(slot) = by_line.get_mut(entry.line.saturating_sub(1) as usize) {
            *slot = Some(entry);
        }
    }
    let height = count as f32 * line_height;
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(BLAME_GUTTER_WIDTH, height), egui::Sense::click());
    let pointer = ui.input(|input| input.pointer.hover_pos());
    let hovered_line = if response.hovered() {
        pointer.and_then(|pos| blame_line_at(rect, count, line_height, pos))
    } else {
        None
    };
    let hovered_entry = hovered_line.and_then(|line| by_line.get(line).copied().flatten());
    let clickable_hover = hovered_entry.is_some_and(|entry| !entry.uncommitted);
    let palette = *crate::theme::active_palette(ui);
    let painter = ui.painter().clone();
    let now = crate::dates::now_unix();
    let blame_font = egui::FontId::new(11.5, font_id.family.clone());
    for (line, entry) in by_line.iter().enumerate() {
        let Some(entry) = entry else { continue };
        let row_top = rect.top() + line as f32 * line_height;
        let row_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left(), row_top),
            egui::vec2(rect.width(), line_height),
        );
        let row_center = row_rect.center().y;
        let hovered = hovered_line == Some(line);
        if hovered && !entry.uncommitted {
            painter.rect_filled(
                row_rect.shrink2(egui::vec2(2.0, 1.0)),
                egui::CornerRadius::same(4),
                palette.hover,
            );
        }
        if entry.uncommitted {
            let galley = painter.layout_no_wrap(
                "Not committed".to_owned(),
                blame_font.clone(),
                palette.text_muted,
            );
            let pos = egui::pos2(
                rect.left() + BLAME_PADDING,
                row_center - galley.size().y / 2.0,
            );
            painter
                .with_clip_rect(row_rect)
                .galley(pos, galley, palette.text_muted);
            continue;
        }
        let avatar_center = egui::pos2(
            rect.left() + BLAME_PADDING + BLAME_AVATAR_SIZE / 2.0,
            row_center,
        );
        let avatar_color = crate::icons::avatar_color(&entry.author);
        painter.circle_filled(
            avatar_center,
            BLAME_AVATAR_SIZE / 2.0 - 0.5,
            avatar_color.gamma_multiply(0.85),
        );
        painter.text(
            avatar_center,
            egui::Align2::CENTER_CENTER,
            crate::icons::initials(&entry.author),
            egui::FontId::proportional(7.5),
            egui::Color32::from_rgb(16, 18, 22),
        );
        let right = rect.right() - BLAME_PADDING;
        let info_text = blame_info_text(entry, now, hovered);
        let info_color = if hovered {
            palette.text
        } else {
            palette.text_muted
        };
        let info_galley = painter.layout_no_wrap(info_text, blame_font.clone(), info_color);
        let info_left = right - info_galley.size().x;
        painter.galley(
            egui::pos2(info_left, row_center - info_galley.size().y / 2.0),
            info_galley,
            info_color,
        );
    }
    if clickable_hover {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let clicked = if response.clicked() {
        hovered_entry
            .filter(|entry| !entry.uncommitted)
            .map(|entry| entry.commit.clone())
    } else {
        None
    };
    if let Some(entry) = hovered_entry.filter(|entry| !entry.uncommitted) {
        let _ = response.on_hover_text_at_pointer(format!(
            "{}\n{} {}",
            entry.commit, entry.author, entry.summary
        ));
    }
    clicked
}

fn highlighted_editor_job(
    ui: &egui::Ui,
    text: &str,
    language: Language,
    wrap_width: f32,
    matches: &[Range<usize>],
    current_match: Option<usize>,
) -> egui::text::LayoutJob {
    let font_id = egui::TextStyle::Monospace.resolve(ui.style());
    let palette = HighlightPalette::for_visuals(ui.visuals());
    let base = ui.visuals().text_color();
    let line_height =
        ui.fonts_mut(|fonts| fonts.row_height(&font_id)) + ui.spacing().extra_text_line_spacing;
    let match_color = ui.visuals().selection.bg_fill.gamma_multiply(0.55);
    let current_color = ui.visuals().selection.bg_fill;
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;
    job.keep_trailing_whitespace = true;
    let mut offset = 0usize;
    for segment in text.split_inclusive('\n') {
        let (line, newline) = match segment.strip_suffix('\n') {
            Some(line) => (line, true),
            None => (segment, false),
        };
        let line_start = offset;
        offset += segment.len();
        let mut line_job = egui::text::LayoutJob::default();
        append_highlighted(&mut line_job, line, language, &font_id, palette, base);
        job.text.push_str(line);
        for section in line_job.sections {
            let start = section.byte_range.start.0;
            let end = section.byte_range.end.0;
            let mut boundaries = vec![start, end];
            for range in matches {
                let local_start = range.start.saturating_sub(line_start);
                let local_end = range.end.saturating_sub(line_start);
                if local_end <= start || local_start >= end || local_start >= line.len() {
                    continue;
                }
                boundaries.push(local_start.clamp(start, end));
                boundaries.push(local_end.clamp(start, end));
            }
            boundaries.sort_unstable();
            boundaries.dedup();
            for pair in boundaries.windows(2) {
                let piece_start = pair[0];
                let piece_end = pair[1];
                if piece_start >= piece_end {
                    continue;
                }
                let mut format = section.format.clone();
                let global_start = line_start + piece_start;
                if let Some((index, _)) = matches
                    .iter()
                    .enumerate()
                    .find(|(_, range)| range.start <= global_start && global_start < range.end)
                {
                    format.background = if Some(index) == current_match {
                        current_color
                    } else {
                        match_color
                    };
                }
                job.sections.push(egui::text::LayoutSection::new(
                    (line_start + piece_start).into()..(line_start + piece_end).into(),
                    format,
                ));
            }
        }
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

/// Build the line-number gutter with the same line height as the editor text.
fn line_number_job(
    ui: &egui::Ui,
    content: &str,
    font_id: &egui::FontId,
    line_height: f32,
    first_line: u32,
) -> egui::text::LayoutJob {
    let count = content.split('\n').count().max(1);
    let last_line = first_line.saturating_add(count.saturating_sub(1) as u32);
    let width = last_line.to_string().len();
    let mut text = String::new();
    for offset in 0..count {
        if offset > 0 {
            text.push('\n');
        }
        let number = first_line.saturating_add(offset as u32);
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
    line_background: Option<Color32>,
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
        let start = job.sections.len();
        append_highlighted(&mut job, line, language, &font_id, palette, base);
        if let Some(background) = line_background {
            for section in &mut job.sections[start..] {
                section.format.background = background;
            }
        }
        if newline {
            job.append(
                "\n",
                0.0,
                egui::TextFormat {
                    font_id: font_id.clone(),
                    color: base,
                    background: line_background.unwrap_or(Color32::TRANSPARENT),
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
                background: line_background.unwrap_or(Color32::TRANSPARENT),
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
            let job = highlighted_code_job(ui, text, Language::Rust, f32::INFINITY, None);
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
            let job = line_number_job(ui, "a\nb\nc", &font_id, line_height, 1);
            assert_eq!(job.text, "1 \n2 \n3 ");
            let job = line_number_job(ui, "a\n", &font_id, line_height, 1);
            assert_eq!(job.text, "1 \n2 ");
            let job = line_number_job(ui, "a\nb", &font_id, line_height, 42);
            assert_eq!(job.text, "42 \n43 ");
            let job = line_number_job(ui, "a\nb\nc", &font_id, line_height, 98);
            assert_eq!(job.text, " 98 \n 99 \n100 ");
        });
    }

    #[test]
    fn highlighted_editor_applies_line_background_without_changing_text() {
        egui::__run_test_ui(|ui| {
            let text = "fn main() {\n    let x = 42;\n}\n";
            let background = Color32::from_rgb(1, 2, 3);
            let job =
                highlighted_code_job(ui, text, Language::Rust, f32::INFINITY, Some(background));
            assert_eq!(job.text, text);
            assert!(
                job.sections
                    .iter()
                    .all(|section| section.format.background == background)
            );
            let palette = HighlightPalette::for_visuals(ui.visuals());
            assert!(
                job.sections
                    .iter()
                    .any(|section| section.format.color == palette.keyword)
            );
        });
    }

    #[test]
    fn empty_editor_text_still_lays_out_one_line() {
        egui::__run_test_ui(|ui| {
            let job = highlighted_code_job(ui, "", Language::Plain, 120.0, None);
            assert_eq!(job.text, "");
            assert!(!job.sections.is_empty());
        });
    }

    #[test]
    fn editor_job_highlights_search_matches_and_keeps_text_intact() {
        egui::__run_test_ui(|ui| {
            let text = "one two one\nthree\n";
            let job = highlighted_editor_job(
                ui,
                text,
                Language::Plain,
                f32::INFINITY,
                &[0..3, 8..11],
                Some(1),
            );
            assert_eq!(job.text, text);
            let backgrounds = job
                .sections
                .iter()
                .filter(|section| section.format.background != Color32::TRANSPARENT)
                .count();
            assert!(backgrounds > 0);
            let selected = ui.visuals().selection.bg_fill;
            assert!(
                job.sections
                    .iter()
                    .any(|section| section.format.background == selected)
            );
        });
    }

    #[test]
    fn editor_gutter_keeps_line_numbers_without_blame_text() {
        egui::__run_test_ui(|ui| {
            let font_id = TextStyle::Monospace.resolve(ui.style());
            let line_height = ui.fonts_mut(|fonts| fonts.row_height(&font_id));
            let job = editor_gutter_job(ui, "a\nb", &font_id, line_height);
            assert!(job.text.contains("1 "));
            assert!(job.text.contains("2 "));
            assert!(!job.text.contains("aaaaaaaa"));
        });
    }

    #[test]
    fn blame_hash_is_only_shown_when_hovered() {
        let entry = BlameLine {
            line: 1,
            commit: "a".repeat(40),
            short_commit: "aaaaaaaa".to_owned(),
            author: "Ada".to_owned(),
            author_email: "ada@example.com".to_owned(),
            author_time: 0,
            summary: "Initial".to_owned(),
            uncommitted: false,
        };
        let normal = blame_info_text(&entry, 1_000, false);
        let hovered = blame_info_text(&entry, 1_000, true);
        assert!(!normal.contains(&entry.short_commit));
        assert_eq!(hovered, entry.short_commit);
    }

    #[test]
    fn blame_line_lookup_maps_pointer_rows() {
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(190.0, 60.0));
        assert_eq!(blame_line_at(rect, 3, 20.0, egui::pos2(5.0, 0.0)), Some(0));
        assert_eq!(blame_line_at(rect, 3, 20.0, egui::pos2(5.0, 25.0)), Some(1));
        assert_eq!(blame_line_at(rect, 3, 20.0, egui::pos2(5.0, 59.0)), Some(2));
        assert_eq!(blame_line_at(rect, 3, 20.0, egui::pos2(5.0, 60.0)), None);
        assert_eq!(blame_line_at(rect, 3, 20.0, egui::pos2(200.0, 5.0)), None);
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

    #[test]
    fn blame_rows_follow_rounded_text_row_pitch() {
        egui::__run_test_ui(|ui| {
            let font_id = TextStyle::Monospace.resolve(ui.style());
            let line_height = ui.fonts_mut(|fonts| fonts.row_height(&font_id))
                + ui.spacing().extra_text_line_spacing;
            let content = (1..=30)
                .map(|index| format!("line {index}"))
                .collect::<Vec<_>>()
                .join("\n");
            let job =
                highlighted_editor_job(ui, &content, Language::Plain, f32::INFINITY, &[], None);
            let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
            let row_height = layout_row_height(ui, line_height);
            assert_eq!(galley.rows.len(), 30);
            assert!((galley.rows[29].pos.y - 29.0 * row_height).abs() < 0.01);
            assert!((galley.size().y - 30.0 * row_height).abs() < 0.01);
        });
    }
}

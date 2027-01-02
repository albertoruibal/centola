use eframe::egui::{self, Color32, FontId, TextStyle};

use crate::widgets::highlight::{HighlightPalette, Language, append_highlighted};

#[derive(Debug, Clone, Copy, Default)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    link: bool,
}

pub fn show(ui: &mut egui::Ui, text: &str) {
    let lines: Vec<&str> = text.lines().collect();
    let mut index = 0;
    let mut wrote_block = false;
    while index < lines.len() {
        if lines[index].trim().is_empty() {
            index += 1;
            continue;
        }
        if wrote_block {
            ui.add_space(8.0);
        }

        if let Some((fence, language)) = fence_start(lines[index]) {
            index += 1;
            let start = index;
            while index < lines.len() && !is_fence_end(lines[index], fence) {
                index += 1;
            }
            let code = lines[start..index].join("\n");
            if index < lines.len() {
                index += 1;
            }
            show_code_block(ui, &code, language);
            wrote_block = true;
            continue;
        }

        if let Some((level, heading)) = heading(lines[index]) {
            show_inline(
                ui,
                heading,
                heading_font(level, TextStyle::Body.resolve(ui.style()).size),
                crate::theme::active_palette(ui).conversation().body_text,
                InlineStyle {
                    bold: true,
                    ..Default::default()
                },
            );
            index += 1;
            wrote_block = true;
            continue;
        }

        if is_horizontal_rule(lines[index]) {
            ui.separator();
            index += 1;
            wrote_block = true;
            continue;
        }

        if let Some(table) = table_start(&lines, index) {
            index = show_table(ui, table);
            wrote_block = true;
            continue;
        }

        if lines[index].trim_start().starts_with('>') {
            let mut quoted = Vec::new();
            while index < lines.len() {
                let trimmed = lines[index].trim_start();
                let Some(rest) = trimmed.strip_prefix('>') else {
                    break;
                };
                quoted.push(rest.strip_prefix(' ').unwrap_or(rest));
                index += 1;
            }
            show_quote(ui, &quoted.join("\n"));
            wrote_block = true;
            continue;
        }

        if list_item(lines[index]).is_some() {
            show_list(ui, &lines, &mut index);
            wrote_block = true;
            continue;
        }

        let start = index;
        index += 1;
        while index < lines.len()
            && !lines[index].trim().is_empty()
            && fence_start(lines[index]).is_none()
            && heading(lines[index]).is_none()
            && !is_horizontal_rule(lines[index])
            && !lines[index].trim_start().starts_with('>')
            && list_item(lines[index]).is_none()
            && table_start(&lines, index).is_none()
        {
            index += 1;
        }
        let paragraph = lines[start..index].join("\n");
        show_inline(
            ui,
            &paragraph,
            TextStyle::Body.resolve(ui.style()),
            crate::theme::active_palette(ui).conversation().body_text,
            InlineStyle::default(),
        );
        wrote_block = true;
    }
}

/// Heading size relative to the body text it sits above, so headings follow the
/// conversation's reading size instead of standing at fixed points.
fn heading_font(level: usize, body_size: f32) -> FontId {
    let size = match level {
        1 => body_size + 7.0,
        2 => body_size + 4.0,
        3 => body_size + 2.0,
        4 => body_size + 0.5,
        _ => body_size - 0.5,
    };
    FontId::new(size, crate::theme::semibold_family())
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start();
    let level = trimmed
        .chars()
        .take_while(|character| *character == '#')
        .count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &trimmed[level..];
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some((level, rest.trim()))
}

fn is_horizontal_rule(line: &str) -> bool {
    let compact: String = line
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    let mut chars = compact.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    compact.len() >= 3
        && matches!(first, '-' | '*' | '_')
        && chars.all(|character| character == first)
}

fn fence_start(line: &str) -> Option<(&str, Language)> {
    let trimmed = line.trim_start();
    let fence_char = trimmed
        .chars()
        .next()
        .filter(|ch| matches!(ch, '`' | '~'))?;
    let marker_len = trimmed
        .chars()
        .take_while(|character| *character == fence_char)
        .count();
    if marker_len < 3 {
        return None;
    }
    let marker = &trimmed[..marker_len];
    let tag = trimmed[marker_len..].trim();
    Some((marker, language_for_tag(tag)))
}

fn is_fence_end(line: &str, marker: &str) -> bool {
    let trimmed = line.trim();
    trimmed.len() >= marker.len()
        && trimmed
            .chars()
            .all(|character| character == marker.chars().next().unwrap_or('`'))
}

fn language_for_tag(tag: &str) -> Language {
    let tag = tag
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .trim_matches(|character| character == '{' || character == '}')
        .to_ascii_lowercase();
    match tag.as_str() {
        "rs" | "rust" => Language::Rust,
        "js" | "jsx" | "javascript" => Language::JavaScript,
        "ts" | "tsx" | "typescript" => Language::TypeScript,
        "py" | "python" => Language::Python,
        "go" => Language::Go,
        "c" => Language::C,
        "cc" | "cpp" | "cxx" | "c++" => Language::Cpp,
        "java" | "kotlin" | "kt" => Language::Java,
        "sh" | "bash" | "shell" | "zsh" => Language::Shell,
        "json" | "jsonc" => Language::Json,
        "toml" => Language::Toml,
        "yaml" | "yml" => Language::Yaml,
        "md" | "markdown" => Language::Markdown,
        _ => Language::Plain,
    }
}

enum ListItem<'a> {
    Unordered {
        depth: usize,
        text: &'a str,
    },
    Ordered {
        depth: usize,
        marker: &'a str,
        text: &'a str,
    },
}

fn list_item(line: &str) -> Option<ListItem<'_>> {
    let trimmed_start = line.trim_start();
    let indent = line.len() - trimmed_start.len();
    let depth = indent / 2;
    for marker in ["- ", "* ", "+ "] {
        if let Some(text) = trimmed_start.strip_prefix(marker) {
            return Some(ListItem::Unordered {
                depth,
                text: text.trim(),
            });
        }
    }
    let digits = trimmed_start
        .chars()
        .take_while(char::is_ascii_digit)
        .count();
    if digits == 0 {
        return None;
    }
    let rest = &trimmed_start[digits..];
    let separator = rest.chars().next()?;
    if !matches!(separator, '.' | ')') {
        return None;
    }
    let text = rest[separator.len_utf8()..].strip_prefix(' ')?.trim();
    Some(ListItem::Ordered {
        depth,
        marker: &trimmed_start[..digits + separator.len_utf8()],
        text,
    })
}

fn list_marker<'a>(item: &'a ListItem<'a>) -> &'a str {
    match item {
        ListItem::Unordered { .. } => "•",
        ListItem::Ordered { marker, .. } => marker,
    }
}

/// Width of the widest marker in the list starting at `start`, so every item's
/// text begins at the same x regardless of whether its marker is a bullet or
/// a multi-digit number.
fn list_marker_gutter(
    ui: &egui::Ui,
    lines: &[&str],
    start: usize,
    font: &FontId,
    color: Color32,
) -> f32 {
    let mut width: f32 = 0.0;
    for line in &lines[start..] {
        let Some(item) = list_item(line) else {
            break;
        };
        let measured = ui
            .painter()
            .layout_no_wrap(list_marker(&item).to_owned(), font.clone(), color)
            .size()
            .x;
        width = width.max(measured);
    }
    width.max(1.0)
}

/// One line box shared by the marker and the prose so the bullet/number sits on
/// the same baseline as the first line of the item text.
fn list_marker_job(
    marker: &str,
    font: &FontId,
    color: Color32,
    line_height: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        marker,
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            color,
            line_height: Some(line_height),
            ..Default::default()
        },
    );
    job
}

fn show_list(ui: &mut egui::Ui, lines: &[&str], index: &mut usize) {
    let font = TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let conversation = crate::theme::active_palette(ui).conversation();
    let line_height = crate::theme::conversation_line_height(ui, &font);
    let gutter = list_marker_gutter(ui, lines, *index, &font, conversation.marker);
    let mut first = true;
    while *index < lines.len() {
        let Some(item) = list_item(lines[*index]) else {
            break;
        };
        if !first {
            ui.add_space(2.0);
        }
        first = false;
        let depth = match &item {
            ListItem::Unordered { depth, .. } | ListItem::Ordered { depth, .. } => *depth,
        };
        let marker = list_marker(&item);
        let text = match &item {
            ListItem::Unordered { text, .. } | ListItem::Ordered { text, .. } => *text,
        };
        let marker_job = list_marker_job(marker, &font, conversation.marker, line_height);
        ui.horizontal_top(|ui| {
            if depth > 0 {
                ui.add_space((depth as f32) * 12.0);
            }
            // Reserve the same gutter for every item and top-align both cells:
            // the marker's shared line box then puts its glyph on the text's
            // first baseline instead of floating above it.
            ui.allocate_ui_with_layout(
                egui::vec2(gutter, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    selectable_label(
                        ui,
                        egui::Label::new(marker_job)
                            .wrap_mode(egui::TextWrapMode::Extend)
                            .halign(egui::Align::LEFT),
                    );
                },
            );
            let width = ui.available_width().max(1.0);
            show_inline_with_width(ui, text, width, font.clone(), color, InlineStyle::default());
        });
        *index += 1;
    }
}

fn show_quote(ui: &mut egui::Ui, text: &str) {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = ui.available_width().max(1.0);
    let color = ui.visuals().weak_text_color();
    let conversation = crate::theme::active_palette(ui).conversation();
    let font = TextStyle::Body.resolve(ui.style());
    job.append(
        "│ ",
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            color: conversation.quote_stroke,
            ..Default::default()
        },
    );
    append_inline(
        &mut job,
        ui,
        text,
        &font,
        color,
        InlineStyle {
            italic: true,
            ..Default::default()
        },
    );
    selectable_label(ui, egui::Label::new(job).wrap());
}

const COLUMN_SPACING: f32 = 12.0;
const ROW_SPACING: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableAlignment {
    Left,
    Center,
    Right,
}

struct Table {
    header: Vec<String>,
    rows: Vec<Vec<String>>,
    alignments: Vec<TableAlignment>,
    next_index: usize,
}

fn table_start(lines: &[&str], index: usize) -> Option<Table> {
    let header_line = lines.get(index)?;
    if !header_line.contains('|') || is_block_start(header_line) {
        return None;
    }
    let alignments = table_delimiter_row(lines.get(index + 1)?)?;
    let header = split_table_row(header_line);
    if header.is_empty() || header.len() != alignments.len() {
        return None;
    }
    let columns = header.len();
    let mut rows = Vec::new();
    let mut next_index = index + 2;
    while let Some(line) = lines.get(next_index) {
        if line.trim().is_empty() || !line.contains('|') || is_block_start(line) {
            break;
        }
        let mut row = split_table_row(line);
        row.resize(columns, String::new());
        rows.push(row);
        next_index += 1;
    }
    Some(Table {
        header,
        rows,
        alignments,
        next_index,
    })
}

fn is_block_start(line: &str) -> bool {
    fence_start(line).is_some()
        || heading(line).is_some()
        || line.trim_start().starts_with('>')
        || list_item(line).is_some()
}

fn table_delimiter_row(line: &str) -> Option<Vec<TableAlignment>> {
    if !line.contains('|') {
        return None;
    }
    let cells = split_table_row(line);
    if cells.is_empty() {
        return None;
    }
    let mut alignments = Vec::with_capacity(cells.len());
    for cell in &cells {
        let dashes = cell.trim_start_matches(':').trim_end_matches(':');
        if dashes.is_empty() || !dashes.chars().all(|character| character == '-') {
            return None;
        }
        alignments.push(
            match (cell.starts_with(':'), cell.ends_with(':') && cell.len() > 1) {
                (true, true) => TableAlignment::Center,
                (false, true) => TableAlignment::Right,
                _ => TableAlignment::Left,
            },
        );
    }
    Some(alignments)
}

fn split_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let trimmed = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let trimmed = match trimmed.strip_suffix('|') {
        Some(rest) if !rest.ends_with('\\') => rest,
        _ => trimmed,
    };
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut in_code = false;
    let mut chars = trimmed.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\\' if !in_code && chars.peek() == Some(&'|') => {
                chars.next();
                current.push('|');
            }
            '`' => {
                in_code = !in_code;
                current.push(character);
            }
            '|' if !in_code => {
                cells.push(current.trim().to_owned());
                current.clear();
            }
            _ => current.push(character),
        }
    }
    cells.push(current.trim().to_owned());
    cells
}

fn show_table(ui: &mut egui::Ui, table: Table) -> usize {
    let columns = table.header.len();
    let widths = table_column_widths(ui, &table, columns);
    let body_font = TextStyle::Body.resolve(ui.style());
    let header_font = FontId::new(body_font.size, crate::theme::semibold_family());
    let header_color = ui.visuals().strong_text_color();
    let body_color = ui.visuals().text_color();
    let conversation = crate::theme::active_palette(ui).conversation();
    ui.scope(|ui| {
        ui.visuals_mut().override_text_color = Some(body_color);
        egui::Frame::new()
            .fill(ui.visuals().widgets.noninteractive.bg_fill)
            .corner_radius(egui::CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                // Lay rows out by hand instead of with `egui::Grid`: a grid
                // measures cells from its own cached column widths, and a cell
                // whose text wraps to more lines than the grid reserved then
                // painted straight over the row below. Explicit rows size each
                // row to its tallest wrapped cell.
                ui.spacing_mut().item_spacing = egui::vec2(COLUMN_SPACING, ROW_SPACING);
                for (row_index, row) in std::iter::once(&table.header)
                    .chain(table.rows.iter())
                    .enumerate()
                {
                    let header = row_index == 0;
                    let font = if header {
                        header_font.clone()
                    } else {
                        body_font.clone()
                    };
                    let color = if header { header_color } else { body_color };
                    let show_row = |ui: &mut egui::Ui| {
                        ui.horizontal_top(|ui| {
                            for column in 0..columns {
                                let cell = row.get(column).map(String::as_str).unwrap_or_default();
                                let width = widths.get(column).copied().unwrap_or(1.0).max(1.0);
                                let align = match table.alignments.get(column) {
                                    Some(TableAlignment::Center) => egui::Align::Center,
                                    Some(TableAlignment::Right) => egui::Align::RIGHT,
                                    _ => egui::Align::LEFT,
                                };
                                ui.allocate_ui_with_layout(
                                    egui::vec2(width, 0.0),
                                    egui::Layout::top_down(align),
                                    |ui| {
                                        // Pin the wrap width to this column so a
                                        // long cell wraps inside its box and the
                                        // row grows to fit it.
                                        ui.set_max_width(width);
                                        let mut job = egui::text::LayoutJob::default();
                                        job.wrap.max_width = width;
                                        append_inline(
                                            &mut job,
                                            ui,
                                            cell,
                                            &font,
                                            color,
                                            InlineStyle {
                                                bold: header,
                                                ..Default::default()
                                            },
                                        );
                                        selectable_label(ui, egui::Label::new(job).wrap());
                                    },
                                );
                            }
                        });
                    };
                    if header {
                        egui::Frame::new()
                            .fill(conversation.table_header_fill)
                            .corner_radius(egui::CornerRadius::same(4))
                            .inner_margin(egui::Margin::symmetric(0, 2))
                            .show(ui, show_row);
                    } else {
                        show_row(ui);
                    }
                }
            });
    });
    table.next_index
}

fn table_column_widths(ui: &egui::Ui, table: &Table, columns: usize) -> Vec<f32> {
    const MIN_COLUMN_WIDTH: f32 = 48.0;
    let font = TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let mut natural = vec![0.0_f32; columns];
    for (row_index, row) in std::iter::once(&table.header)
        .chain(table.rows.iter())
        .enumerate()
    {
        let font = if row_index == 0 {
            FontId::new(font.size, crate::theme::semibold_family())
        } else {
            font.clone()
        };
        for (column, cell) in row.iter().enumerate().take(columns) {
            let width = ui
                .painter()
                .layout_no_wrap(cell.clone(), font.clone(), color)
                .size()
                .x;
            natural[column] = natural[column].max(width);
        }
    }
    let available = ui.available_width().max(1.0)
        - 2.0 * 10.0
        - (columns.saturating_sub(1) as f32) * COLUMN_SPACING;
    let available = available.max(columns as f32 * MIN_COLUMN_WIDTH);
    let minimums: Vec<f32> = natural
        .iter()
        .map(|width| (width + 2.0).max(MIN_COLUMN_WIDTH))
        .collect();
    let total: f32 = minimums.iter().sum();
    if total <= available {
        minimums
            .iter()
            .map(|width| width * available / total)
            .collect()
    } else {
        vec![available / columns as f32; columns]
    }
}

fn show_inline(ui: &mut egui::Ui, text: &str, font: FontId, color: Color32, style: InlineStyle) {
    let width = ui.available_width().max(1.0);
    show_inline_with_width(ui, text, width, font, color, style);
}

fn show_inline_with_width(
    ui: &mut egui::Ui,
    text: &str,
    width: f32,
    font: FontId,
    color: Color32,
    style: InlineStyle,
) {
    let job = inline_job(ui, text, width, font, color, style);
    selectable_label(ui, egui::Label::new(job).wrap());
}

/// Add a selectable transcript label.
///
/// [`egui::Label`] only registers its text selection while its rect
/// intersects the clip rect. Wheel-scrolling the conversation can move one
/// end of a selection out of view, and egui then drops the whole selection.
/// This always registers the label with egui's selection state; painting is
/// still clipped by the enclosing scroll area.
pub(crate) fn selectable_label(ui: &mut egui::Ui, label: egui::Label) -> egui::Response {
    let (galley_pos, galley, response) = label.layout_in_ui(ui);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), galley.text())
    });
    let color = ui.style().visuals.text_color();
    let underline = if response.has_focus() || response.highlighted() {
        egui::Stroke::new(1.0, color)
    } else {
        egui::Stroke::NONE
    };
    egui::text_selection::LabelSelectionState::label_text_selection(
        ui, &response, galley_pos, galley, color, underline,
    );
    response
}

fn inline_job(
    ui: &egui::Ui,
    text: &str,
    width: f32,
    font: FontId,
    color: Color32,
    style: InlineStyle,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    append_inline(&mut job, ui, text, &font, color, style);
    job
}

fn append_inline(
    job: &mut egui::text::LayoutJob,
    ui: &egui::Ui,
    text: &str,
    base_font: &FontId,
    base_color: Color32,
    style: InlineStyle,
) {
    let mut index = 0;
    while index < text.len() {
        let rest = &text[index..];
        if rest.starts_with('`')
            && let Some(end) = rest[1..].find('`')
        {
            append_text(
                job,
                ui,
                &rest[1..1 + end],
                base_font,
                base_color,
                InlineStyle {
                    code: true,
                    ..style
                },
            );
            index += end + 2;
            continue;
        }
        if let Some((marker, next_style)) = emphasis_marker(rest, style) {
            let inner = &rest[marker.len()..];
            if let Some(end) = inner.find(marker) {
                append_inline(job, ui, &inner[..end], base_font, base_color, next_style);
                index += marker.len() + end + marker.len();
                continue;
            }
        }
        if rest.starts_with('[')
            && let Some(label_end) = rest[1..].find("](")
        {
            let label_end = label_end + 1;
            let url_start = label_end + 2;
            if let Some(url_end) = rest[url_start..].find(')') {
                append_inline(
                    job,
                    ui,
                    &rest[1..label_end],
                    base_font,
                    base_color,
                    InlineStyle {
                        link: true,
                        ..style
                    },
                );
                index += url_start + url_end + 1;
                continue;
            }
        }
        let mut end = rest.len();
        for (offset, character) in rest.char_indices().skip(1) {
            if matches!(character, '*' | '_' | '`' | '[' | '~') {
                end = offset;
                break;
            }
        }
        append_text(job, ui, &rest[..end], base_font, base_color, style);
        index += end;
    }
}

fn emphasis_marker(rest: &str, style: InlineStyle) -> Option<(&'static str, InlineStyle)> {
    let (marker, next_style) = if rest.starts_with("**") {
        (
            "**",
            InlineStyle {
                bold: true,
                ..style
            },
        )
    } else if rest.starts_with("__") {
        (
            "__",
            InlineStyle {
                bold: true,
                ..style
            },
        )
    } else if rest.starts_with("~~") {
        (
            "~~",
            InlineStyle {
                strike: true,
                ..style
            },
        )
    } else if rest.starts_with('*') {
        (
            "*",
            InlineStyle {
                italic: true,
                ..style
            },
        )
    } else if rest.starts_with('_') {
        (
            "_",
            InlineStyle {
                italic: true,
                ..style
            },
        )
    } else {
        return None;
    };
    Some((marker, next_style))
}

fn append_text(
    job: &mut egui::text::LayoutJob,
    ui: &egui::Ui,
    text: &str,
    base_font: &FontId,
    base_color: Color32,
    style: InlineStyle,
) {
    // Share one line box across prose and inline code so both baselines stay
    // aligned: without an explicit line height epaint bottom-aligns the shorter
    // section. The taller box is also what spaces conversation paragraphs out.
    let line_height = crate::theme::conversation_line_height(ui, base_font);
    let conversation = crate::theme::active_palette(ui).conversation();
    let mut format = if style.code {
        let monospace = TextStyle::Monospace.resolve(ui.style());
        // Match the surrounding text size so code scales with headings and bold text.
        let font_id = FontId::new(base_font.size, monospace.family);
        egui::TextFormat {
            font_id,
            color: base_color,
            line_height: Some(line_height),
            background: conversation.code_inline_fill,
            background_margin: egui::Margin::symmetric(2, 0),
            background_corner_radius: egui::CornerRadius::same(3),
            ..Default::default()
        }
    } else {
        let font_id = if style.bold {
            FontId::new(base_font.size, crate::theme::semibold_family())
        } else {
            base_font.clone()
        };
        egui::TextFormat {
            font_id,
            color: base_color,
            line_height: Some(line_height),
            italics: style.italic,
            ..Default::default()
        }
    };
    if style.link {
        let link = conversation.link;
        format.color = link;
        format.underline = egui::Stroke::new(1.0, link);
    }
    if style.strike {
        format.strikethrough = egui::Stroke::new(1.0, format.color);
    }
    job.append(text, 0.0, format);
}

fn show_code_block(ui: &mut egui::Ui, code: &str, language: Language) {
    let conversation = crate::theme::active_palette(ui).conversation();
    egui::Frame::new()
        .fill(conversation.code_fill)
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            // Sit just under the prose size so code reads as part of the same
            // page rather than shrinking away from it.
            let body = TextStyle::Body.resolve(ui.style());
            let mono = TextStyle::Monospace.resolve(ui.style());
            let font = FontId::new((body.size - 1.0).max(mono.size), mono.family);
            let palette = HighlightPalette::for_ui(ui);
            let base = ui.visuals().text_color();
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = ui.available_width().max(1.0);
            job.keep_trailing_whitespace = true;
            if code.is_empty() {
                job.append(
                    " ",
                    0.0,
                    egui::TextFormat {
                        font_id: font,
                        color: base,
                        ..Default::default()
                    },
                );
            } else {
                for segment in code.split_inclusive('\n') {
                    let (line, newline) = match segment.strip_suffix('\n') {
                        Some(line) => (line, true),
                        None => (segment, false),
                    };
                    append_highlighted(&mut job, line, language, &font, palette, base);
                    if newline {
                        job.append(
                            "\n",
                            0.0,
                            egui::TextFormat {
                                font_id: font.clone(),
                                color: base,
                                ..Default::default()
                            },
                        );
                    }
                }
            }
            selectable_label(ui, egui::Label::new(job).wrap());
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inline(text: &str) -> egui::text::LayoutJob {
        let mut output = None;
        egui::__run_test_ui(|ui| {
            let mut job = egui::text::LayoutJob::default();
            append_inline(
                &mut job,
                ui,
                text,
                &TextStyle::Body.resolve(ui.style()),
                ui.visuals().text_color(),
                InlineStyle::default(),
            );
            output = Some(job);
        });
        output.expect("ui")
    }

    #[test]
    fn parses_table_delimiters_and_alignment() {
        assert_eq!(
            table_delimiter_row("| --- | :---: | ---: |"),
            Some(vec![
                TableAlignment::Left,
                TableAlignment::Center,
                TableAlignment::Right
            ])
        );
        assert_eq!(
            table_delimiter_row("--- | ---"),
            Some(vec![TableAlignment::Left, TableAlignment::Left])
        );
        assert_eq!(table_delimiter_row("---"), None);
        assert_eq!(table_delimiter_row("| a | b |"), None);
    }

    #[test]
    fn splits_table_rows_with_escapes_and_code_spans() {
        assert_eq!(
            split_table_row("| `a | b` | c \\| d |"),
            vec!["`a | b`".to_owned(), "c | d".to_owned()]
        );
        assert_eq!(
            split_table_row("name | value"),
            vec!["name".to_owned(), "value".to_owned()]
        );
    }

    #[test]
    fn detects_tables_and_normalizes_rows() {
        let text = "| Name | Value |\n| --- | ---: |\n| a | 1 |\n| b |\n\nafter";
        let lines: Vec<&str> = text.lines().collect();
        let table = table_start(&lines, 0).expect("table");
        assert_eq!(table.header, vec!["Name".to_owned(), "Value".to_owned()]);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[1], vec!["b".to_owned(), String::new()]);
        assert_eq!(table.next_index, 4);
        assert!(table_start(&lines, 4).is_none());
        assert!(table_start(&lines, 1).is_none());
        let paragraph: Vec<&str> = vec!["a | b", "---"];
        assert!(table_start(&paragraph, 0).is_none());
    }

    #[test]
    fn parses_block_markers() {
        assert_eq!(heading("# Plan"), Some((1, "Plan")));
        assert_eq!(heading("### Details"), Some((3, "Details")));
        assert_eq!(heading("#not-heading"), None);
        assert!(is_horizontal_rule("---"));
        assert!(is_horizontal_rule("* * *"));
        assert!(!is_horizontal_rule("--"));
        let (fence, language) = fence_start("```rust").expect("fence");
        assert_eq!(fence, "```");
        assert_eq!(language, Language::Rust);
        assert!(is_fence_end("```", fence));
    }

    #[test]
    fn parses_unordered_and_ordered_lists() {
        assert!(matches!(
            list_item("- first"),
            Some(ListItem::Unordered {
                depth: 0,
                text: "first"
            })
        ));
        assert!(matches!(
            list_item("  2. second"),
            Some(ListItem::Ordered {
                depth: 1,
                marker: "2.",
                text: "second"
            })
        ));
    }

    #[test]
    fn strips_inline_markers_and_styles_text() {
        let job = inline("Use **bold** and *italic* with `code` and [link](https://example.com)");
        assert_eq!(job.text, "Use bold and italic with code and link");
        assert!(job.sections.iter().any(|section| section.format.italics));
        assert!(
            job.sections
                .iter()
                .any(|section| section.format.underline != egui::Stroke::NONE)
        );
        assert!(
            job.sections
                .iter()
                .any(|section| { section.format.font_id.family == egui::FontFamily::Monospace })
        );
        assert!(
            job.sections.iter().any(|section| {
                section.format.font_id.family == crate::theme::semibold_family()
            })
        );
    }

    #[test]
    fn inline_code_matches_body_line_box_and_size() {
        let job = inline("text `code` text");
        let body_row = {
            let mut height = 0.0;
            egui::__run_test_ui(|ui| {
                height = crate::theme::conversation_line_height(
                    ui,
                    &TextStyle::Body.resolve(ui.style()),
                );
            });
            height
        };
        let code = job
            .sections
            .iter()
            .find(|section| section.format.font_id.family == egui::FontFamily::Monospace)
            .expect("code section");
        assert_eq!(code.format.font_id.size, 13.0);
        assert_eq!(code.format.line_height, Some(body_row));
    }

    #[test]
    fn inline_code_keeps_the_body_baseline() {
        // The real Inter and JetBrains Mono fonts differ in ascent ratio and row height.
        let mut baselines = Vec::new();
        egui::__run_test_ui(|ui| {
            crate::theme::apply(ui.ctx(), git_centola_backend::Theme::Dark);
            let mut job = egui::text::LayoutJob::default();
            append_inline(
                &mut job,
                ui,
                "text `code`",
                &TextStyle::Body.resolve(ui.style()),
                ui.visuals().text_color(),
                InlineStyle::default(),
            );
            let galley = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
            let glyphs = &galley.rows[0].row.glyphs;
            let body = glyphs.iter().find(|glyph| glyph.chr == 't').expect("body");
            let code = glyphs.iter().find(|glyph| glyph.chr == 'c').expect("code");
            assert_ne!(
                body.font_face_height, code.font_face_height,
                "expected different fonts"
            );
            baselines = vec![body.pos.y, code.pos.y];
        });
        let delta = (baselines[0] - baselines[1]).abs();
        assert!(delta < 0.1, "baselines off by {delta}");
    }

    #[test]
    fn headings_scale_from_the_body_size() {
        let sizes = |body| -> Vec<f32> {
            (1..=5)
                .map(|level| heading_font(level, body).size)
                .collect()
        };
        assert_eq!(sizes(14.0), vec![21.0, 18.0, 16.0, 14.5, 13.5]);
        assert_eq!(sizes(16.0), vec![23.0, 20.0, 18.0, 16.5, 15.5]);
        assert_eq!(
            heading_font(1, 14.0).family,
            crate::theme::semibold_family()
        );
    }

    #[test]
    fn prose_styles_get_the_conversation_line_height() {
        let job = inline("plain prose");
        let expected = {
            let mut height = 0.0;
            egui::__run_test_ui(|ui| {
                height = crate::theme::conversation_line_height(
                    ui,
                    &TextStyle::Body.resolve(ui.style()),
                );
            });
            height
        };
        assert!(expected > 0.0);
        for section in &job.sections {
            assert_eq!(section.format.line_height, Some(expected));
        }
    }

    #[test]
    fn list_markers_share_a_gutter_wider_than_the_longest_marker() {
        let lines = ["1. first", "2. second", "10. tenth"];
        let mut widths = Vec::new();
        egui::__run_test_ui(|ui| {
            let font = TextStyle::Body.resolve(ui.style());
            let color = ui.visuals().text_color();
            let gutter = list_marker_gutter(ui, &lines, 0, &font, color);
            for line in lines {
                let item = list_item(line).expect("list item");
                let width = ui
                    .painter()
                    .layout_no_wrap(list_marker(&item).to_owned(), font.clone(), color)
                    .size()
                    .x;
                widths.push((width, gutter));
            }
        });
        for (width, gutter) in widths {
            assert!(
                gutter >= width,
                "gutter {gutter} narrower than marker {width}"
            );
        }
    }

    #[test]
    fn list_markers_sit_on_the_item_text_baseline() {
        // The bullet used to be laid out in its own row height, which dropped
        // it above the first line of the wrapped prose.
        let mut baselines = Vec::new();
        egui::__run_test_ui(|ui| {
            crate::theme::apply(ui.ctx(), git_centola_backend::Theme::Dark);
            let body = crate::theme::conversation_body_font();
            ui.style_mut()
                .text_styles
                .insert(TextStyle::Body, body.clone());
            let color = ui.visuals().text_color();
            let line_height = crate::theme::conversation_line_height(ui, &body);
            let marker_job = list_marker_job("•", &body, color, line_height);
            let text_job = inline_job(
                ui,
                "item text",
                400.0,
                body.clone(),
                color,
                InlineStyle::default(),
            );
            let first_glyph_y = |ui: &egui::Ui, job: egui::text::LayoutJob| {
                ui.ctx().fonts_mut(|fonts| fonts.layout_job(job)).rows[0]
                    .row
                    .glyphs
                    .first()
                    .expect("glyph")
                    .pos
                    .y
            };
            baselines = vec![first_glyph_y(ui, marker_job), first_glyph_y(ui, text_job)];
        });
        let delta = (baselines[0] - baselines[1]).abs();
        assert!(delta < 0.1, "bullet off the text baseline by {delta}");
    }

    #[test]
    fn keeps_a_selection_when_scrolling_one_end_out_of_view() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable as _;

        let mut harness = Harness::builder()
            .with_size([320.0, 120.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                egui::ScrollArea::vertical()
                    .id_salt("selection-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for index in 0..40 {
                            selectable_label(ui, egui::Label::new(format!("line {index}")));
                        }
                    });
            });
        harness.run();

        let top = harness.get_by_label("line 1").rect().left_center();
        let bottom = harness.get_by_label("line 3").rect().left_center();
        harness.hover_at(top);
        harness.step();
        harness.drag_at(top);
        harness.step();
        harness.hover_at(bottom);
        harness.step();
        harness.event(egui::Event::PointerButton {
            pos: bottom,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
        harness.event(egui::Event::Copy);
        harness.step();
        let before = copied_text(&harness);
        assert!(
            before
                .as_deref()
                .is_some_and(|text| text.contains("line 2")),
            "expected a selection before scrolling, got {before:?}"
        );

        // Wheel-scroll the selection's anchor out of the viewport.
        harness.hover_at(egui::pos2(160.0, 60.0));
        for _ in 0..12 {
            harness.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -60.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
            harness.step();
        }
        let anchor = harness.get_by_label("line 1").rect();
        assert!(
            anchor.bottom() <= 0.0,
            "line 1 should have scrolled out of view, got {anchor:?}"
        );

        harness.event(egui::Event::Copy);
        harness.step();
        let after = copied_text(&harness);
        assert_eq!(
            after, before,
            "wheel-scrolling must not drop the text selection"
        );
    }

    #[test]
    fn wrapped_table_cells_do_not_overlap_the_next_row() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable as _;

        let long = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi";
        let doc = format!("| Name | Notes |\n| --- | --- |\n| first | {long} |\n| second | tail |");
        let mut harness = Harness::builder()
            .with_size([300.0, 400.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(move |ui| {
                show(ui, &doc);
            });
        harness.run();
        harness.run();

        let first = harness.get_by_label("first").rect();
        let long_rect = harness.get_by_label(long).rect();
        let second = harness.get_by_label("second").rect();
        let tail = harness.get_by_label("tail").rect();
        assert!(
            long_rect.max.y <= second.min.y + 0.5,
            "long cell {long_rect:?} overlaps next row cell {second:?}"
        );
        assert!(
            long_rect.max.y <= tail.min.y + 0.5,
            "long cell {long_rect:?} overlaps next row cell {tail:?}"
        );
        assert!(
            first.min.y < long_rect.min.y || first.min.y <= long_rect.min.y,
            "header/first row sanity: {first:?} {long_rect:?}"
        );
    }

    fn copied_text(harness: &egui_kittest::Harness<'_>) -> Option<String> {
        harness
            .output()
            .platform_output
            .commands
            .iter()
            .find_map(|cmd| match cmd {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
    }
}

use super::*;

/// Lines of context kept on each side of the line a comment targets.
pub const EXCERPT_CONTEXT: usize = 3;

pub(super) fn excerpt_index(
    hunk: &DiffHunk,
    old_line: Option<u32>,
    new_line: Option<u32>,
) -> Option<usize> {
    new_line
        .and_then(|new| hunk.lines.iter().position(|line| line.new_no == Some(new)))
        .or_else(|| {
            old_line.and_then(|old| hunk.lines.iter().position(|line| line.old_no == Some(old)))
        })
}

/// Return the diff lines around the line a comment targets, clamped to its hunk.
pub fn excerpt_lines(
    patch: &str,
    old_line: Option<u32>,
    new_line: Option<u32>,
    context: usize,
) -> Vec<DiffLine> {
    for section in parse_patch(patch) {
        for hunk in section.hunks {
            if let Some(index) = excerpt_index(&hunk, old_line, new_line) {
                let start = index.saturating_sub(context);
                let end = (index + context + 1).min(hunk.lines.len());
                return hunk.lines[start..end].to_vec();
            }
        }
    }
    Vec::new()
}

fn show_line_frame(ui: &mut egui::Ui, columns: Gutter, path: &str, lines: &[DiffLine]) {
    let language = language_for_path(path);
    let palette = HighlightPalette::for_visuals(ui.visuals());
    let base = ui.visuals().text_color();
    let font = FontId::monospace(12.0);
    let code = ui.visuals().code;
    egui::Frame::new()
        .fill(code.bg_color)
        .stroke(code.stroke)
        .corner_radius(code.corner_radius)
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            for line in lines {
                let parts = line_parts(line, columns, language, &palette, base, &font);
                show_line_parts(ui, parts, egui::TextWrapMode::Truncate).on_hover_text(&line.text);
            }
        });
}

/// Render the code around a comment's anchor line. Returns false when no line matches.
pub fn show_code_excerpt(
    ui: &mut egui::Ui,
    patch: &str,
    path: &str,
    old_line: Option<u32>,
    new_line: Option<u32>,
) -> bool {
    let lines = excerpt_lines(patch, old_line, new_line, EXCERPT_CONTEXT);
    if lines.is_empty() {
        return false;
    }
    show_line_frame(ui, Gutter::Both, path, &lines);
    true
}

/// Build the colored lines previewing a suggestion: the replaced target range
/// as removed lines, followed by the replacement as added lines.
pub(super) fn suggestion_preview_lines(
    patch: &str,
    start_line: u32,
    end_line: u32,
    suggestion: &str,
) -> Vec<DiffLine> {
    let (start, end) = if start_line <= end_line {
        (start_line, end_line)
    } else {
        (end_line, start_line)
    };
    let mut lines = Vec::new();
    for section in parse_patch(patch) {
        for hunk in section.hunks {
            for line in hunk.lines {
                if let Some(no) = line.new_no
                    && (start..=end).contains(&no)
                {
                    lines.push(DiffLine {
                        kind: LineKind::Del,
                        old_no: None,
                        new_no: Some(no),
                        text: line.text,
                    });
                }
            }
        }
    }
    lines.sort_by_key(|line| line.new_no);
    lines.dedup_by_key(|line| line.new_no);
    if !suggestion.is_empty() {
        for (offset, text) in suggestion.trim_end_matches('\n').split('\n').enumerate() {
            lines.push(DiffLine {
                kind: LineKind::Add,
                old_no: None,
                new_no: Some(start.saturating_add(offset as u32)),
                text: text.to_owned(),
            });
        }
    }
    lines
}

/// Render a suggested change with removed target lines in red and replacement
/// lines in green, both with line numbers. Returns false when there is nothing
/// to show.
pub fn show_suggestion_preview(
    ui: &mut egui::Ui,
    patch: &str,
    path: &str,
    start_line: u32,
    end_line: u32,
    suggestion: &str,
) -> bool {
    let lines = suggestion_preview_lines(patch, start_line, end_line, suggestion);
    if lines.is_empty() {
        return false;
    }
    show_line_frame(ui, Gutter::New, path, &lines);
    true
}

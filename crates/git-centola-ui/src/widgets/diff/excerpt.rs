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

/// Lowest and highest new-side line numbers present in the diff.
pub fn new_side_line_bounds(patch: &str) -> Option<(u32, u32)> {
    let mut bounds: Option<(u32, u32)> = None;
    for section in parse_patch(patch) {
        for hunk in section.hunks {
            for line in hunk.lines {
                if let Some(no) = line.new_no {
                    bounds = Some(match bounds {
                        Some((min, max)) => (min.min(no), max.max(no)),
                        None => (no, no),
                    });
                }
            }
        }
    }
    bounds
}

/// New-side lines in the inclusive replacement range, styled as removed.
pub fn suggestion_target_lines(patch: &str, start_line: u32, end_line: u32) -> Vec<DiffLine> {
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
    lines
}

/// Render the lines a suggestion replaces in red. Returns false when none match.
pub fn show_suggestion_targets(
    ui: &mut egui::Ui,
    patch: &str,
    path: &str,
    start_line: u32,
    end_line: u32,
) -> bool {
    let lines = suggestion_target_lines(patch, start_line, end_line);
    if lines.is_empty() {
        return false;
    }
    let language = language_for_path(path);
    let palette = HighlightPalette::for_ui(ui);
    let base = ui.visuals().text_color();
    let font = FontId::monospace(12.0);
    let code = ui.visuals().code;
    let conversation = crate::theme::active_palette(ui).conversation();
    egui::Frame::new()
        .fill(conversation.code_fill)
        .stroke(code.stroke)
        .corner_radius(code.corner_radius)
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            for line in &lines {
                let parts = line_parts(line, Gutter::New, language, &palette, base, &font);
                show_line_parts(ui, parts, egui::TextWrapMode::Truncate).on_hover_text(&line.text);
            }
        });
    true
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
    let language = language_for_path(path);
    let palette = HighlightPalette::for_ui(ui);
    let base = ui.visuals().text_color();
    let font = FontId::monospace(12.0);
    let code = ui.visuals().code;
    let conversation = crate::theme::active_palette(ui).conversation();
    egui::Frame::new()
        .fill(conversation.code_fill)
        .stroke(code.stroke)
        .corner_radius(code.corner_radius)
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            for line in &lines {
                let parts = line_parts(line, Gutter::Both, language, &palette, base, &font);
                show_line_parts(ui, parts, egui::TextWrapMode::Truncate).on_hover_text(&line.text);
            }
        });
    true
}

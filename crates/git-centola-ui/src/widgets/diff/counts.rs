use super::*;

pub fn hunk_count(sections: &[DiffSection]) -> usize {
    sections.iter().map(|section| section.hunks.len()).sum()
}

pub(crate) fn is_change_kind(kind: LineKind) -> bool {
    matches!(kind, LineKind::Add | LineKind::Del)
}

pub(super) fn change_block_end(lines: &[DiffLine], start: usize) -> usize {
    let mut end = start + 1;
    while end < lines.len() {
        match lines[end].kind {
            LineKind::Add | LineKind::Del | LineKind::NoNewline => end += 1,
            _ => break,
        }
    }
    end
}

pub(super) fn hunk_change_count(hunk: &DiffHunk) -> usize {
    let mut count = 0;
    let mut index = 0;
    while index < hunk.lines.len() {
        if is_change_kind(hunk.lines[index].kind) {
            count += 1;
            index = change_block_end(&hunk.lines, index);
        } else {
            index += 1;
        }
    }
    count
}

/// The number of contiguous added/removed blocks across every hunk.
pub fn change_count(sections: &[DiffSection]) -> usize {
    sections
        .iter()
        .flat_map(|section| &section.hunks)
        .map(hunk_change_count)
        .sum()
}

pub fn diff_line_counts(patch: &str) -> (u32, u32) {
    let mut additions = 0;
    let mut deletions = 0;
    for section in parse_patch(patch) {
        for hunk in &section.hunks {
            for line in &hunk.lines {
                match line.kind {
                    LineKind::Add => additions += 1,
                    LineKind::Del => deletions += 1,
                    _ => {}
                }
            }
        }
    }
    (additions, deletions)
}

pub fn diff_is_binary(patch: &str) -> bool {
    patch.contains("GIT binary patch")
        || patch.lines().any(|line| line.starts_with("Binary files "))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChangeCounts {
    pub additions: u32,
    pub deletions: u32,
    pub binary: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChangeCountWidths {
    pub additions: usize,
    pub numbers: usize,
}

pub fn change_count_widths(counts: &[ChangeCounts]) -> ChangeCountWidths {
    let additions = counts
        .iter()
        .filter(|counts| !counts.binary)
        .map(|counts| counts.additions.to_string().len())
        .max()
        .unwrap_or(0);
    let numbers = counts
        .iter()
        .map(|counts| {
            if counts.binary {
                "binary".len()
            } else {
                format!("+{:<additions$} -{}", counts.additions, counts.deletions).len()
            }
        })
        .max()
        .unwrap_or(0);
    ChangeCountWidths { additions, numbers }
}

pub fn change_count_job(
    label: &str,
    counts: ChangeCounts,
    widths: ChangeCountWidths,
    font: &egui::FontId,
    base: egui::Color32,
    additions_color: egui::Color32,
    deletions_color: egui::Color32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let push = |job: &mut egui::text::LayoutJob, text: &str, color: egui::Color32| {
        job.append(
            text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                ..Default::default()
            },
        );
    };
    if counts.binary {
        let numbers = format!("{:<width$}", "binary", width = widths.numbers);
        push(&mut job, &numbers, base);
        push(&mut job, " ", base);
        push(&mut job, label, base);
        return job;
    }
    let added = format!("+{:<width$}", counts.additions, width = widths.additions);
    let deleted = format!("-{}", counts.deletions);
    let padding = widths
        .numbers
        .saturating_sub(added.len() + 1 + deleted.len());
    push(&mut job, &added, additions_color);
    push(&mut job, " ", base);
    push(&mut job, &deleted, deletions_color);
    for _ in 0..padding {
        push(&mut job, " ", base);
    }
    push(&mut job, " ", base);
    push(&mut job, label, base);
    job
}

/// Truncates text from the left, keeping the tail visible (such as the file
/// name) and prefixing an ellipsis.
pub fn ellipsize_left(text: &str, max_chars: usize) -> String {
    let len = text.chars().count();
    if len <= max_chars {
        return text.to_owned();
    }
    if max_chars == 0 {
        return String::new();
    }
    if max_chars == 1 {
        return "…".to_owned();
    }
    let tail: String = text.chars().skip(len - (max_chars - 1)).collect();
    format!("…{tail}")
}

/// Builds a change-count label whose path is left-ellipsized to fit the
/// available width. `prefix` is rendered before the path, such as a status
/// marker.
#[allow(clippy::too_many_arguments)]
pub fn change_count_job_fitted(
    ui: &mut egui::Ui,
    path: &str,
    prefix: &str,
    counts: ChangeCounts,
    widths: ChangeCountWidths,
    font: &egui::FontId,
    base: egui::Color32,
    additions_color: egui::Color32,
    deletions_color: egui::Color32,
) -> egui::text::LayoutJob {
    let char_width = ui
        .ctx()
        .fonts_mut(|fonts| fonts.glyph_width(font, '0'))
        .max(1.0);
    let padding = ui.spacing().button_padding.x * 2.0 + 4.0;
    let label_cols = ((ui.available_width() - padding).max(0.0) / char_width).floor() as usize;
    let name_cols = label_cols.saturating_sub(widths.numbers + 1 + prefix.chars().count());
    let name = ellipsize_left(path, name_cols);
    change_count_job(
        &format!("{prefix}{name}"),
        counts,
        widths,
        font,
        base,
        additions_color,
        deletions_color,
    )
}

/// Builds a status-and-path label whose path is left-ellipsized to fit the
/// available width. Matches [`change_count_job_fitted`] without the change
/// counts, for lists whose entries have no line statistics.
pub fn file_path_job_fitted(
    ui: &mut egui::Ui,
    path: &str,
    prefix: &str,
    font: &egui::FontId,
    base: egui::Color32,
) -> egui::text::LayoutJob {
    let char_width = ui
        .ctx()
        .fonts_mut(|fonts| fonts.glyph_width(font, '0'))
        .max(1.0);
    let padding = ui.spacing().button_padding.x * 2.0 + 4.0;
    let label_cols = ((ui.available_width() - padding).max(0.0) / char_width).floor() as usize;
    let name_cols = label_cols.saturating_sub(prefix.chars().count());
    let name = ellipsize_left(path, name_cols);
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &format!("{prefix}{name}"),
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            color: base,
            ..Default::default()
        },
    );
    job
}

pub fn pair_hunk(hunk: &DiffHunk) -> Vec<(Option<DiffLine>, Option<DiffLine>)> {
    let mut rows = Vec::new();
    let lines = &hunk.lines;
    let mut index = 0;
    while index < lines.len() {
        let line = &lines[index];
        if line.kind == LineKind::Context {
            rows.push((Some(line.clone()), Some(line.clone())));
            index += 1;
            continue;
        }
        if line.kind == LineKind::NoNewline {
            index += 1;
            continue;
        }
        let mut deleted = Vec::new();
        let mut added = Vec::new();
        while index < lines.len() {
            let current = &lines[index];
            if current.kind == LineKind::NoNewline {
                index += 1;
                continue;
            }
            if current.kind != LineKind::Add && current.kind != LineKind::Del {
                break;
            }
            if current.kind == LineKind::Del {
                deleted.push(current.clone());
            } else {
                added.push(current.clone());
            }
            index += 1;
        }
        let count = deleted.len().max(added.len());
        for offset in 0..count {
            rows.push((deleted.get(offset).cloned(), added.get(offset).cloned()));
        }
    }
    rows
}

use super::*;

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn split_row_job(
    row: &(Option<DiffLine>, Option<DiffLine>),
    side: Side,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) -> egui::text::LayoutJob {
    split_row_parts(row, side, language, palette, base, font).combined()
}

pub(super) fn split_filler_parts(columns: Gutter, font: &FontId) -> LineParts {
    let mut gutter = egui::text::LayoutJob::default();
    let line = DiffLine {
        kind: LineKind::Context,
        old_no: None,
        new_no: None,
        text: String::new(),
    };
    append_gutter(
        &mut gutter,
        &line,
        columns,
        font,
        Color32::TRANSPARENT,
        Color32::TRANSPARENT,
    );
    let mut content = egui::text::LayoutJob::default();
    ensure_content(
        &mut content,
        font,
        Color32::TRANSPARENT,
        Color32::TRANSPARENT,
    );
    LineParts { gutter, content }
}

pub(crate) fn split_filler(font: &FontId) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        " ",
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            ..Default::default()
        },
    );
    job
}

pub(super) fn gutter(no: Option<u32>) -> String {
    match no {
        Some(no) => format!("{no:>5} "),
        None => "      ".to_owned(),
    }
}

/// Which line-number columns a diff line renders.
#[derive(Clone, Copy)]
pub(super) enum Gutter {
    Both,
    Old,
    New,
    Unified,
}

pub(super) fn append_gutter(
    job: &mut egui::text::LayoutJob,
    line: &DiffLine,
    columns: Gutter,
    font: &FontId,
    color: Color32,
    background: Color32,
) {
    let mut push = |no: Option<u32>| {
        job.append(
            &gutter(no),
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                background,
                ..Default::default()
            },
        );
    };
    match columns {
        Gutter::Both => {
            push(line.old_no);
            push(line.new_no);
        }
        Gutter::Old => push(line.old_no),
        Gutter::New => push(line.new_no),
        Gutter::Unified => push(line.new_no.or(line.old_no)),
    }
}

pub(super) fn line_background(palette: &HighlightPalette, kind: LineKind) -> Color32 {
    match kind {
        LineKind::Add => palette.diff_add_fill,
        LineKind::Del => palette.diff_del_fill,
        LineKind::Hunk => palette.diff_hunk_fill,
        _ => Color32::TRANSPARENT,
    }
}

pub(super) fn line_parts(
    line: &DiffLine,
    columns: Gutter,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) -> LineParts {
    let mut gutter = egui::text::LayoutJob::default();
    let mut content = egui::text::LayoutJob::default();
    let display = display_line(&line.text);
    if line.kind == LineKind::Hunk || line.kind == LineKind::Meta {
        let (color, background) = if line.kind == LineKind::Hunk {
            (palette.diff_hunk_text, palette.diff_hunk_fill)
        } else {
            (base.gamma_multiply(0.55), Color32::TRANSPARENT)
        };
        content.append(
            &display,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                background,
                ..Default::default()
            },
        );
        ensure_content(&mut content, font, base, background);
        return LineParts { gutter, content };
    }
    let (prefix, color) = match line.kind {
        LineKind::Add => ("+", palette.diff_add_text),
        LineKind::Del => ("-", palette.diff_del_text),
        _ => (" ", base),
    };
    let gutter_color = base.gamma_multiply(0.5);
    let background = line_background(palette, line.kind);
    append_gutter(&mut gutter, line, columns, font, gutter_color, background);
    gutter.append(
        prefix,
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            color,
            background,
            ..Default::default()
        },
    );
    if line.kind == LineKind::Add || line.kind == LineKind::Del {
        append_highlighted_with_background(
            &mut content,
            &display,
            language,
            font,
            *palette,
            base,
            background,
        );
    } else {
        append_highlighted(&mut content, &display, language, font, *palette, base);
    }
    ensure_content(&mut content, font, base, background);
    LineParts { gutter, content }
}

#[cfg(test)]
pub(super) fn line_job(
    line: &DiffLine,
    columns: Gutter,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) -> egui::text::LayoutJob {
    line_parts(line, columns, language, palette, base, font).combined()
}

#[derive(Debug, Clone, Copy)]
pub(super) enum WordSide {
    Removed,
    Added,
}

const MAX_WORD_DIFF_CHARS: usize = 2048;

fn within_word_diff_limit(text: &str) -> bool {
    if text.len() > MAX_WORD_DIFF_CHARS * 4 {
        return false;
    }
    text.chars().take(MAX_WORD_DIFF_CHARS + 1).count() <= MAX_WORD_DIFF_CHARS
}

#[allow(clippy::too_many_arguments)]
pub(super) fn word_parts(
    line: &DiffLine,
    old_text: &str,
    new_text: &str,
    side: WordSide,
    columns: Gutter,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) -> LineParts {
    let mut gutter = egui::text::LayoutJob::default();
    let mut content = egui::text::LayoutJob::default();
    let gutter_color = base.gamma_multiply(0.5);
    let (prefix, line_color, highlight, background) = match side {
        WordSide::Removed => (
            "-",
            palette.diff_del_text,
            palette.diff_del_word,
            line_background(palette, LineKind::Del),
        ),
        WordSide::Added => (
            "+",
            palette.diff_add_text,
            palette.diff_add_word,
            line_background(palette, LineKind::Add),
        ),
    };
    append_gutter(&mut gutter, line, columns, font, gutter_color, background);
    gutter.append(
        prefix,
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            color: line_color,
            background,
            ..Default::default()
        },
    );

    let old_display = display_line(old_text);
    let new_display = display_line(new_text);
    if !within_word_diff_limit(&old_display) || !within_word_diff_limit(&new_display) {
        return line_parts(line, columns, language, palette, base, font);
    }
    let diff = TextDiff::from_words(&old_display, &new_display);
    for change in diff.iter_all_changes() {
        let include = match side {
            WordSide::Removed => change.tag() != ChangeTag::Insert,
            WordSide::Added => change.tag() != ChangeTag::Delete,
        };
        if include {
            let changed = change.tag() != ChangeTag::Equal;
            append_highlighted_with_background(
                &mut content,
                change.value(),
                language,
                font,
                *palette,
                base,
                if changed { highlight } else { background },
            );
        }
    }
    ensure_content(&mut content, font, base, background);
    LineParts { gutter, content }
}

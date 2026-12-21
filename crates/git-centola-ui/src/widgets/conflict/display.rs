use super::*;

/// A line inside a conflict block, paired with its index in the stage file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedLine {
    pub index: usize,
    pub line: DiffLine,
}

/// One aligned row of a conflict block: current (`ours`) on the left, incoming on the right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockRow {
    pub ours: Option<IndexedLine>,
    pub theirs: Option<IndexedLine>,
}

/// One row of the two-pane display. `block` is `None` for content outside the markers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayRow {
    pub block: Option<usize>,
    pub row: BlockRow,
}

/// Which stage-2 (`ours`) and stage-3 (`theirs`) lines are picked for the result.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlockSelection {
    pub ours: Vec<bool>,
    pub theirs: Vec<bool>,
    pub chosen: Option<ConflictSide>,
}

pub(super) fn trimmed_text(lines: &[String]) -> String {
    lines
        .iter()
        .map(|line| line.trim_end_matches('\r'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Map each conflict block's lines back to their 1-based line numbers in the
/// full side file. Falls back to block-relative numbers when a run cannot be found.
pub(super) fn side_line_numbers(
    blocks: &[ConflictBlock],
    text: Option<&str>,
    side: ConflictSide,
) -> Vec<Vec<u32>> {
    let mut numbers = vec![Vec::new(); blocks.len()];
    let Some(text) = text else {
        return numbers;
    };
    let file_lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .collect();
    let mut cursor = 0usize;
    for (block_index, block) in blocks.iter().enumerate() {
        let wanted: Vec<&str> = match side {
            ConflictSide::Ours => block
                .ours
                .iter()
                .map(|line| line.trim_end_matches('\r'))
                .collect(),
            ConflictSide::Theirs => block
                .theirs
                .iter()
                .map(|line| line.trim_end_matches('\r'))
                .collect(),
            ConflictSide::Base => block
                .base
                .as_ref()
                .map(|lines| {
                    lines
                        .iter()
                        .map(|line| line.trim_end_matches('\r'))
                        .collect()
                })
                .unwrap_or_default(),
        };
        if wanted.is_empty() {
            continue;
        }
        let mut found = None;
        if wanted.len() <= file_lines.len() {
            'outer: for start in cursor..=file_lines.len() - wanted.len() {
                for offset in 0..wanted.len() {
                    if file_lines[start + offset] != wanted[offset] {
                        continue 'outer;
                    }
                }
                found = Some(start);
                break;
            }
        }
        let start = found.unwrap_or(cursor.min(file_lines.len()));
        numbers[block_index] = (0..wanted.len())
            .map(|offset| (start + offset + 1) as u32)
            .collect();
        if found.is_some() {
            cursor = start + wanted.len();
        }
    }
    numbers
}

pub(super) fn indexed_line(mut line: DiffLine, ours: bool, numbers: &[u32]) -> IndexedLine {
    let index = if ours { line.old_no } else { line.new_no }.unwrap_or(0) as usize;
    let number = numbers.get(index).copied().unwrap_or((index + 1) as u32);
    if ours {
        line.old_no = Some(number);
        line.new_no = None;
    } else {
        line.new_no = Some(number);
        line.old_no = None;
    }
    IndexedLine { index, line }
}

/// Align a conflict block's two sides the way the split diff does: equal lines are
/// context rows, and removed/added lines are paired by position.
pub(super) fn pair_block_lines(
    ours: &[String],
    theirs: &[String],
    ours_numbers: &[u32],
    theirs_numbers: &[u32],
) -> Vec<BlockRow> {
    let ours_text = trimmed_text(ours);
    let theirs_text = trimmed_text(theirs);
    let diff = TextDiff::from_lines(&ours_text, &theirs_text);
    let mut lines = Vec::new();
    let mut ours_index = 0u32;
    let mut theirs_index = 0u32;
    for change in diff.iter_all_changes() {
        let text = change.value().trim_end_matches(['\n', '\r']).to_owned();
        match change.tag() {
            ChangeTag::Equal => {
                lines.push(DiffLine {
                    kind: LineKind::Context,
                    old_no: Some(ours_index),
                    new_no: Some(theirs_index),
                    text,
                });
                ours_index += 1;
                theirs_index += 1;
            }
            ChangeTag::Delete => {
                lines.push(DiffLine {
                    kind: LineKind::Del,
                    old_no: Some(ours_index),
                    new_no: None,
                    text,
                });
                ours_index += 1;
            }
            ChangeTag::Insert => {
                lines.push(DiffLine {
                    kind: LineKind::Add,
                    old_no: None,
                    new_no: Some(theirs_index),
                    text,
                });
                theirs_index += 1;
            }
        }
    }
    let hunk = DiffHunk {
        header: String::new(),
        old_start: 1,
        new_start: 1,
        lines,
    };
    diff::pair_hunk(&hunk)
        .into_iter()
        .map(|(ours_line, theirs_line)| BlockRow {
            ours: ours_line.map(|line| indexed_line(line, true, ours_numbers)),
            theirs: theirs_line.map(|line| indexed_line(line, false, theirs_numbers)),
        })
        .collect()
}

pub(super) fn common_row(line: &str, ours_no: u32, theirs_no: u32) -> DisplayRow {
    let text = line.trim_end_matches('\r').to_owned();
    let ours = DiffLine {
        kind: LineKind::Context,
        old_no: Some(ours_no),
        new_no: None,
        text: text.clone(),
    };
    let theirs = DiffLine {
        kind: LineKind::Context,
        old_no: None,
        new_no: Some(theirs_no),
        text,
    };
    DisplayRow {
        block: None,
        row: BlockRow {
            ours: Some(IndexedLine {
                index: 0,
                line: ours,
            }),
            theirs: Some(IndexedLine {
                index: 0,
                line: theirs,
            }),
        },
    }
}

/// Show the whole file in both panes: content outside the markers is shared, and
/// each marker block contributes its paired rows.
pub(super) fn build_display(
    original: &str,
    blocks: &[ConflictBlock],
    block_rows: &[Vec<BlockRow>],
) -> Vec<DisplayRow> {
    let lines: Vec<&str> = original.split('\n').collect();
    let mut display = Vec::new();
    let mut cursor = 0usize;
    let mut ours_line = 0u32;
    let mut theirs_line = 0u32;
    for (index, block) in blocks.iter().enumerate() {
        if block.start_line < cursor || block.end_line > lines.len() {
            continue;
        }
        for line in &lines[cursor..block.start_line] {
            ours_line = ours_line.saturating_add(1);
            theirs_line = theirs_line.saturating_add(1);
            display.push(common_row(line, ours_line, theirs_line));
        }
        if let Some(rows) = block_rows.get(index) {
            display.extend(rows.iter().cloned().map(|row| DisplayRow {
                block: Some(index),
                row,
            }));
        }
        ours_line = ours_line.saturating_add(block.ours.len() as u32);
        theirs_line = theirs_line.saturating_add(block.theirs.len() as u32);
        cursor = block.end_line;
    }
    for line in &lines[cursor..] {
        ours_line = ours_line.saturating_add(1);
        theirs_line = theirs_line.saturating_add(1);
        display.push(common_row(line, ours_line, theirs_line));
    }
    display
}

pub(super) fn side_lines(text: Option<&str>) -> Vec<String> {
    match text {
        Some(text) if !text.is_empty() => text.split('\n').map(|line| line.to_owned()).collect(),
        _ => Vec::new(),
    }
}

/// Show the full current and incoming files side by side. Used once every
/// marker block is gone, so the source panes stay visible while the result is
/// edited by hand.
pub(super) fn build_side_display(ours: Option<&str>, theirs: Option<&str>) -> Vec<DisplayRow> {
    let ours_lines = side_lines(ours);
    let theirs_lines = side_lines(theirs);
    let ours_numbers: Vec<u32> = (1..=ours_lines.len() as u32).collect();
    let theirs_numbers: Vec<u32> = (1..=theirs_lines.len() as u32).collect();
    pair_block_lines(&ours_lines, &theirs_lines, &ours_numbers, &theirs_numbers)
        .into_iter()
        .map(|row| DisplayRow { block: None, row })
        .collect()
}

pub(super) fn display_pair(row: &BlockRow) -> (Option<DiffLine>, Option<DiffLine>) {
    (
        row.ours.as_ref().map(|line| line.line.clone()),
        row.theirs.as_ref().map(|line| line.line.clone()),
    )
}

pub(super) fn is_context_row(row: &BlockRow) -> bool {
    row.ours
        .as_ref()
        .is_some_and(|line| line.line.kind == LineKind::Context)
        && row
            .theirs
            .as_ref()
            .is_some_and(|line| line.line.kind == LineKind::Context)
}

pub(super) fn is_selected(
    selection: Option<&BlockSelection>,
    side: ConflictSide,
    index: usize,
) -> bool {
    match (selection, side) {
        (Some(selection), ConflictSide::Ours) => {
            selection.ours.get(index).copied().unwrap_or(false)
        }
        (Some(selection), ConflictSide::Theirs) => {
            selection.theirs.get(index).copied().unwrap_or(false)
        }
        _ => false,
    }
}

pub(super) fn is_activated(selection: &BlockSelection) -> bool {
    selection.chosen.is_some()
        || selection
            .ours
            .iter()
            .chain(selection.theirs.iter())
            .any(|picked| *picked)
}

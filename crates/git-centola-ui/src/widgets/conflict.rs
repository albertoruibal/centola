use eframe::egui::{self, Align, Color32, FontId};
use git_centola_types::OperationKind;
use similar::{ChangeTag, TextDiff};

use crate::widgets::code_editor;
use crate::widgets::diff::{self, DiffHunk, DiffLine, LineKind, Side};
use crate::widgets::highlight::{HighlightPalette, Language, language_for_path};
use crate::widgets::line::show_line_parts;

#[cfg(test)]
const EDITOR_SCROLL_TEST_KEY: &str = "centola.conflict-editor-scroll";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictSide {
    Ours,
    Base,
    Theirs,
}

/// One `<<<<<<<` … `>>>>>>>` region with the Ours / Base / Theirs lines inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictBlock {
    pub start_line: usize,
    pub end_line: usize,
    pub ours: Vec<String>,
    pub base: Option<Vec<String>>,
    pub theirs: Vec<String>,
}

fn has_marker(line: &str, marker: char) -> bool {
    let line = line.trim_end_matches('\r');
    let mut count = 0;
    let mut next = None;
    for character in line.chars() {
        if character == marker {
            count += 1;
        } else {
            next = Some(character);
            break;
        }
    }
    count >= 7 && next.is_none_or(|character| character == ' ' || character == '\t')
}

fn is_ours(line: &str) -> bool {
    has_marker(line, '<')
}

fn is_base(line: &str) -> bool {
    has_marker(line, '|')
}

fn is_theirs(line: &str) -> bool {
    has_marker(line, '>')
}

fn is_separator(line: &str) -> bool {
    let line = line.trim_end_matches(['\r', ' ', '\t']);
    line.len() >= 7 && line.chars().all(|character| character == '=')
}

/// Split conflict-marker text into blocks. Text outside marker regions is ignored;
/// malformed or unterminated runs are skipped rather than throwing.
pub fn parse_conflict_blocks(text: &str) -> Vec<ConflictBlock> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut blocks = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if !is_ours(lines[index]) {
            index += 1;
            continue;
        }
        let start = index;
        let mut ours = Vec::new();
        let mut theirs = Vec::new();
        let mut base: Option<Vec<String>> = None;
        let mut saw_separator = false;
        let mut cursor = index + 1;
        let mut closed = false;
        while cursor < lines.len() {
            let line = lines[cursor];
            if !saw_separator && base.is_none() && is_base(line) {
                base = Some(Vec::new());
                cursor += 1;
                continue;
            }
            if !saw_separator && is_separator(line) {
                saw_separator = true;
                cursor += 1;
                continue;
            }
            if saw_separator && is_theirs(line) {
                closed = true;
                break;
            }
            if !saw_separator && (is_ours(line) || is_theirs(line)) {
                break;
            }
            if saw_separator {
                theirs.push(line.to_owned());
            } else if let Some(base_lines) = base.as_mut() {
                base_lines.push(line.to_owned());
            } else {
                ours.push(line.to_owned());
            }
            cursor += 1;
        }
        if closed {
            blocks.push(ConflictBlock {
                start_line: start,
                end_line: cursor + 1,
                ours,
                base,
                theirs,
            });
            index = cursor + 1;
        } else {
            index = start + 1;
        }
    }
    blocks
}

/// Replace each marker block with its chosen side; untouched blocks keep their markers.
pub fn splice_conflict(
    text: &str,
    blocks: &[ConflictBlock],
    choices: &[Option<ConflictSide>],
) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut output: Vec<String> = Vec::new();
    let mut cursor = 0usize;
    for (index, block) in blocks.iter().enumerate() {
        if block.start_line < cursor || block.end_line > lines.len() {
            continue;
        }
        output.extend(
            lines[cursor..block.start_line]
                .iter()
                .map(|line| (*line).to_owned()),
        );
        match choices.get(index).copied().flatten() {
            None => output.extend(
                lines[block.start_line..block.end_line]
                    .iter()
                    .map(|line| (*line).to_owned()),
            ),
            Some(ConflictSide::Ours) => output.extend(block.ours.iter().cloned()),
            Some(ConflictSide::Theirs) => output.extend(block.theirs.iter().cloned()),
            Some(ConflictSide::Base) => {
                output.extend(block.base.clone().unwrap_or_default());
            }
        }
        cursor = block.end_line;
    }
    output.extend(lines[cursor..].iter().map(|line| (*line).to_owned()));
    output.join("\n")
}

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
}

fn trimmed_text(lines: &[String]) -> String {
    lines
        .iter()
        .map(|line| line.trim_end_matches('\r'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Map each conflict block's lines back to their 1-based line numbers in the
/// full side file. Falls back to block-relative numbers when a run cannot be found.
fn side_line_numbers(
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

fn indexed_line(mut line: DiffLine, ours: bool, numbers: &[u32]) -> IndexedLine {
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
fn pair_block_lines(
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

fn common_row(line: &str, number: u32) -> DisplayRow {
    let text = line.trim_end_matches('\r').to_owned();
    let ours = DiffLine {
        kind: LineKind::Context,
        old_no: Some(number),
        new_no: None,
        text: text.clone(),
    };
    let theirs = DiffLine {
        kind: LineKind::Context,
        old_no: None,
        new_no: Some(number),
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
fn build_display(
    original: &str,
    blocks: &[ConflictBlock],
    block_rows: &[Vec<BlockRow>],
) -> Vec<DisplayRow> {
    let lines: Vec<&str> = original.split('\n').collect();
    let mut display = Vec::new();
    let mut cursor = 0usize;
    for (index, block) in blocks.iter().enumerate() {
        if block.start_line < cursor || block.end_line > lines.len() {
            continue;
        }
        for (offset, line) in lines[cursor..block.start_line].iter().enumerate() {
            display.push(common_row(line, (cursor + offset + 1) as u32));
        }
        if let Some(rows) = block_rows.get(index) {
            display.extend(rows.iter().cloned().map(|row| DisplayRow {
                block: Some(index),
                row,
            }));
        }
        cursor = block.end_line;
    }
    for (offset, line) in lines[cursor..].iter().enumerate() {
        display.push(common_row(line, (cursor + offset + 1) as u32));
    }
    display
}

fn side_lines(text: Option<&str>) -> Vec<String> {
    match text {
        Some(text) if !text.is_empty() => text.split('\n').map(|line| line.to_owned()).collect(),
        _ => Vec::new(),
    }
}

/// Show the full current and incoming files side by side. Used once every
/// marker block is gone, so the source panes stay visible while the result is
/// edited by hand.
fn build_side_display(ours: Option<&str>, theirs: Option<&str>) -> Vec<DisplayRow> {
    let ours_lines = side_lines(ours);
    let theirs_lines = side_lines(theirs);
    let ours_numbers: Vec<u32> = (1..=ours_lines.len() as u32).collect();
    let theirs_numbers: Vec<u32> = (1..=theirs_lines.len() as u32).collect();
    pair_block_lines(&ours_lines, &theirs_lines, &ours_numbers, &theirs_numbers)
        .into_iter()
        .map(|row| DisplayRow { block: None, row })
        .collect()
}

fn display_pair(row: &BlockRow) -> (Option<DiffLine>, Option<DiffLine>) {
    (
        row.ours.as_ref().map(|line| line.line.clone()),
        row.theirs.as_ref().map(|line| line.line.clone()),
    )
}

fn is_context_row(row: &BlockRow) -> bool {
    row.ours
        .as_ref()
        .is_some_and(|line| line.line.kind == LineKind::Context)
        && row
            .theirs
            .as_ref()
            .is_some_and(|line| line.line.kind == LineKind::Context)
}

fn is_selected(selection: Option<&BlockSelection>, side: ConflictSide, index: usize) -> bool {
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

fn is_activated(selection: &BlockSelection) -> bool {
    selection
        .ours
        .iter()
        .chain(selection.theirs.iter())
        .any(|picked| *picked)
}

/// Build the result from per-line picks. A block with no picks keeps its markers,
/// so an untouched conflict stays unresolved.
pub fn splice_selected(
    text: &str,
    blocks: &[ConflictBlock],
    rows: &[Vec<BlockRow>],
    selections: &[BlockSelection],
) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut output: Vec<String> = Vec::new();
    let mut cursor = 0usize;
    for (index, block) in blocks.iter().enumerate() {
        if block.start_line < cursor || block.end_line > lines.len() {
            continue;
        }
        output.extend(
            lines[cursor..block.start_line]
                .iter()
                .map(|line| (*line).to_owned()),
        );
        let selection = selections.get(index);
        let keep_markers = selection.is_none_or(|selection| !is_activated(selection));
        if keep_markers {
            output.extend(
                lines[block.start_line..block.end_line]
                    .iter()
                    .map(|line| (*line).to_owned()),
            );
        } else {
            for row in rows.get(index).into_iter().flatten() {
                if is_context_row(row) {
                    if let Some(ours) = &row.ours
                        && let Some(line) = block.ours.get(ours.index)
                    {
                        output.push(line.clone());
                    }
                    continue;
                }
                if let Some(ours) = &row.ours
                    && is_selected(selection, ConflictSide::Ours, ours.index)
                    && let Some(line) = block.ours.get(ours.index)
                {
                    output.push(line.clone());
                }
                if let Some(theirs) = &row.theirs
                    && is_selected(selection, ConflictSide::Theirs, theirs.index)
                    && let Some(line) = block.theirs.get(theirs.index)
                {
                    output.push(line.clone());
                }
            }
        }
        cursor = block.end_line;
    }
    output.extend(lines[cursor..].iter().map(|line| (*line).to_owned()));
    output.join("\n")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictOutcome {
    Save { path: String, content: String },
    UseSide { path: String, side: ConflictSide },
    AiFix { path: String },
    Close,
}

#[derive(Debug, Clone, Default)]
pub struct ConflictResolver {
    pub open: bool,
    pub path: String,
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
    pub original: String,
    pub result: String,
    computed_result: String,
    pub binary: bool,
    pub blocks: Vec<ConflictBlock>,
    pub selections: Vec<BlockSelection>,
    block_rows: Vec<Vec<BlockRow>>,
    display: Vec<DisplayRow>,
    pub active: usize,
    scroll_fraction: f32,
    top_scroll_max: f32,
    editor_scroll_max: f32,
    pending_scroll_block: Option<usize>,
}

impl ConflictResolver {
    pub fn begin(&mut self, path: impl Into<String>) {
        self.open = true;
        self.path = path.into();
        self.base = None;
        self.ours = None;
        self.theirs = None;
        self.original.clear();
        self.result.clear();
        self.computed_result.clear();
        self.binary = false;
        self.blocks.clear();
        self.selections.clear();
        self.block_rows.clear();
        self.display.clear();
        self.active = 0;
        self.scroll_fraction = 0.0;
        self.top_scroll_max = 0.0;
        self.editor_scroll_max = 0.0;
        self.pending_scroll_block = None;
    }

    pub fn load(
        &mut self,
        path: impl Into<String>,
        base: Option<String>,
        ours: Option<String>,
        theirs: Option<String>,
        result: impl Into<String>,
        binary: bool,
    ) {
        self.open = true;
        self.path = path.into();
        self.base = base;
        self.ours = ours;
        self.theirs = theirs;
        self.original = result.into();
        self.binary = binary;
        self.rebuild_blocks();
        self.active = 0;
        self.scroll_fraction = 0.0;
        self.top_scroll_max = 0.0;
        self.editor_scroll_max = 0.0;
        self.pending_scroll_block = None;
        self.recompute();
    }

    /// Re-parse the marker blocks from `original` and rebuild the panes and
    /// per-line selections. Used both after loading and when the editable
    /// result is adopted as the new baseline.
    fn rebuild_blocks(&mut self) {
        self.blocks = parse_conflict_blocks(&self.original);
        let ours_numbers =
            side_line_numbers(&self.blocks, self.ours.as_deref(), ConflictSide::Ours);
        let theirs_numbers =
            side_line_numbers(&self.blocks, self.theirs.as_deref(), ConflictSide::Theirs);
        self.block_rows = self
            .blocks
            .iter()
            .enumerate()
            .map(|(index, block)| {
                pair_block_lines(
                    &block.ours,
                    &block.theirs,
                    &ours_numbers[index],
                    &theirs_numbers[index],
                )
            })
            .collect();
        self.display = if self.blocks.is_empty() && !self.binary {
            let side = build_side_display(self.ours.as_deref(), self.theirs.as_deref());
            if side.is_empty() {
                build_display(&self.original, &self.blocks, &self.block_rows)
            } else {
                side
            }
        } else {
            build_display(&self.original, &self.blocks, &self.block_rows)
        };
        self.selections = self
            .blocks
            .iter()
            .map(|block| BlockSelection {
                ours: vec![false; block.ours.len()],
                theirs: vec![false; block.theirs.len()],
            })
            .collect();
    }

    /// The result editor is editable, so its text can change outside a pane
    /// pick. Adopt those edits as the new baseline instead of throwing them
    /// away the next time a line is picked from another conflict block.
    fn adopt_result_edits(&mut self) {
        self.original = self.result.clone();
        if self.blocks.is_empty() {
            // Nothing left to resolve; keep the source panes as they are.
            self.computed_result = self.result.clone();
            return;
        }
        self.rebuild_blocks();
        if self.blocks.is_empty() {
            self.active = 0;
        } else {
            self.active = self.active.min(self.blocks.len() - 1);
        }
        self.pending_scroll_block = None;
        self.computed_result = self.result.clone();
    }

    pub fn editable(&self) -> bool {
        !self.binary && !self.blocks.is_empty()
    }

    fn recompute(&mut self) {
        self.result = splice_selected(
            &self.original,
            &self.blocks,
            &self.block_rows,
            &self.selections,
        );
        self.computed_result = self.result.clone();
    }

    pub fn toggle_line(&mut self, block: usize, side: ConflictSide, index: usize) {
        let Some(selection) = self.selections.get_mut(block) else {
            return;
        };
        let picked = match side {
            ConflictSide::Ours => selection.ours.get_mut(index),
            ConflictSide::Theirs => selection.theirs.get_mut(index),
            ConflictSide::Base => None,
        };
        let Some(picked) = picked else {
            return;
        };
        *picked = !*picked;
        self.active = block;
        self.recompute();
    }

    pub fn choose(&mut self, block: usize, side: ConflictSide) {
        let Some(selection) = self.selections.get_mut(block) else {
            return;
        };
        match side {
            ConflictSide::Ours => {
                selection.ours.fill(true);
                selection.theirs.fill(false);
            }
            ConflictSide::Theirs => {
                selection.theirs.fill(true);
                selection.ours.fill(false);
            }
            ConflictSide::Base => return,
        }
        self.active = block;
        self.recompute();
    }

    pub fn choose_all(&mut self, side: ConflictSide) {
        for selection in &mut self.selections {
            match side {
                ConflictSide::Ours => {
                    selection.ours.fill(true);
                    selection.theirs.fill(false);
                }
                ConflictSide::Theirs => {
                    selection.theirs.fill(true);
                    selection.ours.fill(false);
                }
                ConflictSide::Base => return,
            }
        }
        self.recompute();
    }

    pub fn choose_active(&mut self, side: ConflictSide) {
        if !self.blocks.is_empty() {
            let index = self.active.min(self.blocks.len() - 1);
            self.choose(index, side);
        }
    }

    pub fn next_block(&mut self) {
        if !self.blocks.is_empty() {
            self.active = (self.active + 1).min(self.blocks.len() - 1);
            self.pending_scroll_block = Some(self.active);
        }
    }

    pub fn previous_block(&mut self) {
        if !self.blocks.is_empty() {
            self.active = self.active.saturating_sub(1);
            self.pending_scroll_block = Some(self.active);
        }
    }

    pub fn show_body(
        &mut self,
        ui: &mut egui::Ui,
        operation: Option<OperationKind>,
    ) -> Option<ConflictOutcome> {
        if self.result != self.computed_result {
            // The Result pane is editable; adopt any manual edits as the new
            // baseline before handling picks, so earlier fixes are not lost.
            self.adopt_result_edits();
        }
        let language = language_for_path(&self.path);
        let palette = HighlightPalette::for_visuals(ui.visuals());
        let base_color = ui.visuals().text_color();
        let font = FontId::monospace(12.0);
        let (current_label, current_hint, incoming_label, incoming_hint) = side_labels(operation);

        if self.blocks.is_empty() {
            ui.label(if self.binary {
                "Binary content — choose a side to resolve this file."
            } else if self.display.is_empty() {
                "No conflict markers found. Edit the result, or choose a side."
            } else {
                "No conflict markers remain — edit the result below."
            });
        } else {
            let block_count = self.blocks.len();
            let active = self.active;
            let mut previous = false;
            let mut next = false;
            let mut all_current = false;
            let mut all_incoming = false;
            egui::Sides::new().shrink_left().show(
                ui,
                |ui| {
                    ui.label(format!("{block_count} conflict block(s)"));
                },
                |ui| {
                    // The right side is laid out right-to-left, so add the
                    // controls in reverse to read left-to-right on screen.
                    if ui
                        .small_button("All incoming blocks")
                        .on_hover_text(
                            "Resolve every conflict block using the incoming (theirs) side",
                        )
                        .clicked()
                    {
                        all_incoming = true;
                    }
                    if ui
                        .small_button("All current blocks")
                        .on_hover_text("Resolve every conflict block using the current (ours) side")
                        .clicked()
                    {
                        all_current = true;
                    }
                    ui.add_space(8.0);
                    if ui
                        .small_button("↓")
                        .on_hover_text("Next conflict")
                        .clicked()
                    {
                        next = true;
                    }
                    ui.label(format!("{} / {block_count}", active + 1));
                    if ui
                        .small_button("↑")
                        .on_hover_text("Previous conflict")
                        .clicked()
                    {
                        previous = true;
                    }
                },
            );
            if previous {
                self.previous_block();
            }
            if next {
                self.next_block();
            }
            if all_current {
                self.choose_all(ConflictSide::Ours);
            }
            if all_incoming {
                self.choose_all(ConflictSide::Theirs);
            }
        }

        let has_panes = !self.binary && !self.display.is_empty();
        let body_height = ui.available_height().max(220.0);
        let chrome_height = 96.0;
        let flexible_height = (body_height - chrome_height).max(180.0);
        let pane_height = if has_panes {
            (flexible_height * 0.5).clamp(140.0, (flexible_height - 110.0).max(140.0))
        } else {
            0.0
        };

        let pending_block = self.pending_scroll_block.take();
        if let Some(block) = pending_block
            && has_panes
        {
            if self.top_scroll_max > 0.0 {
                if let Some(row) = self.display.iter().position(|row| row.block == Some(block)) {
                    let row_height = source_row_height(ui, &font);
                    let target = (row as f32 * row_height - pane_height * 0.5)
                        .clamp(0.0, self.top_scroll_max);
                    self.scroll_fraction = (target / self.top_scroll_max).clamp(0.0, 1.0);
                }
            } else {
                // Wait until the first layout has measured the pane height.
                self.pending_scroll_block = Some(block);
            }
        }

        let top_target = self.scroll_fraction * self.top_scroll_max;
        let mut top_wheel = 0.0;
        let mut top_pointer_down = false;
        let mut top_actual = top_target;
        let mut top_max_actual = self.top_scroll_max;

        if has_panes {
            ui.horizontal_top(|ui| {
                let width = (ui.available_width() - 12.0).max(240.0) / 2.0;
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 0.0),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_width(width);
                        ui.strong(current_label).on_hover_text(current_hint);
                    },
                );
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 0.0),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_width(width);
                        ui.strong(incoming_label).on_hover_text(incoming_hint);
                    },
                );
            });
            ui.add_space(4.0);

            let panes_rect = egui::Rect::from_min_size(
                ui.available_rect_before_wrap().min,
                egui::vec2(ui.available_width(), pane_height),
            );
            ui.ctx().input(|input| {
                if input
                    .pointer
                    .hover_pos()
                    .is_some_and(|pos| panes_rect.contains(pos))
                {
                    top_wheel = input.smooth_scroll_delta.y;
                    top_pointer_down = input.pointer.any_down();
                }
            });

            let mut toggled = None;
            ui.horizontal_top(|ui| {
                let width = (ui.available_width() - 12.0).max(240.0) / 2.0;
                let left = ui.allocate_ui_with_layout(
                    egui::vec2(width, pane_height),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        egui::ScrollArea::both()
                            .id_salt("conflict-current-pane")
                            .auto_shrink([false, false])
                            .vertical_scroll_offset(top_target)
                            .show(ui, |ui| {
                                show_side(
                                    ui,
                                    &self.display,
                                    &self.selections,
                                    Side::Old,
                                    language,
                                    &palette,
                                    base_color,
                                    &font,
                                    &mut toggled,
                                );
                            })
                    },
                );
                let left_actual = left.inner.state.clamped_offset().y;
                top_max_actual =
                    (left.inner.content_size.y - left.inner.inner_rect.height()).max(0.0);

                let right = ui.allocate_ui_with_layout(
                    egui::vec2(width, pane_height),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        egui::ScrollArea::both()
                            .id_salt("conflict-incoming-pane")
                            .auto_shrink([false, false])
                            .vertical_scroll_offset(top_target)
                            .show(ui, |ui| {
                                show_side(
                                    ui,
                                    &self.display,
                                    &self.selections,
                                    Side::New,
                                    language,
                                    &palette,
                                    base_color,
                                    &font,
                                    &mut toggled,
                                );
                            })
                    },
                );
                let right_actual = right.inner.state.clamped_offset().y;
                top_max_actual = top_max_actual
                    .max((right.inner.content_size.y - right.inner.inner_rect.height()).max(0.0));
                top_actual = if (right_actual - top_target).abs() > (left_actual - top_target).abs()
                {
                    right_actual
                } else {
                    left_actual
                };
            });
            if let Some((block, side, index)) = toggled {
                self.toggle_line(block, side, index);
            }
        }

        ui.add_space(8.0);
        if self.blocks.is_empty() {
            ui.strong("Result — edit to resolve");
        } else {
            let mut use_current = false;
            let mut use_incoming = false;
            egui::Sides::new().shrink_left().show(
                ui,
                |ui| {
                    ui.strong("Result — edit to resolve");
                },
                |ui| {
                    // Laid out right-to-left; add incoming first so the pair
                    // reads "current, incoming" from left to right.
                    if ui
                        .small_button("Use incoming block")
                        .on_hover_text(
                            "Resolve only the active block using the incoming (theirs) lines",
                        )
                        .clicked()
                    {
                        use_incoming = true;
                    }
                    if ui
                        .small_button("Use current block")
                        .on_hover_text(
                            "Resolve only the active block using the current (ours) lines",
                        )
                        .clicked()
                    {
                        use_current = true;
                    }
                },
            );
            if use_current {
                self.choose_active(ConflictSide::Ours);
            }
            if use_incoming {
                self.choose_active(ConflictSide::Theirs);
            }
        }
        let editor_height = if has_panes {
            (flexible_height - pane_height).max(110.0)
        } else {
            (body_height - 48.0).max(110.0)
        };
        let editor_rect = egui::Rect::from_min_size(
            ui.available_rect_before_wrap().min,
            egui::vec2(ui.available_width(), editor_height),
        );
        let mut editor_wheel = 0.0;
        let mut editor_pointer_down = false;
        ui.ctx().input(|input| {
            if input
                .pointer
                .hover_pos()
                .is_some_and(|pos| editor_rect.contains(pos))
            {
                editor_wheel = input.smooth_scroll_delta.y;
                editor_pointer_down = input.pointer.any_down();
            }
        });
        let editor_target = self.scroll_fraction * self.editor_scroll_max;
        let editor = ui.allocate_ui(egui::vec2(ui.available_width(), editor_height), |ui| {
            code_editor::show_editable(ui, &self.path, &mut self.result, 10, Some(editor_target))
        });
        let (editor_actual, editor_max_actual) = editor.inner;
        self.top_scroll_max = top_max_actual;
        self.editor_scroll_max = editor_max_actual;

        // A panel that deviates from the shared fraction was scrolled by the
        // user; update the fraction so the other panels follow it.
        let top_dev = top_actual - top_target;
        let editor_dev = editor_actual - editor_target;
        let top_moved = if top_wheel < 0.0 {
            top_dev > 0.5
        } else if top_wheel > 0.0 {
            top_dev < -0.5
        } else {
            top_dev.abs() > 0.5
        };
        let editor_moved = if editor_wheel < 0.0 {
            editor_dev > 0.5
        } else if editor_wheel > 0.0 {
            editor_dev < -0.5
        } else {
            editor_dev.abs() > 0.5
        };
        let top_candidate =
            (top_wheel != 0.0 || top_pointer_down) && top_moved && top_max_actual > 0.0;
        let editor_candidate =
            (editor_wheel != 0.0 || editor_pointer_down) && editor_moved && editor_max_actual > 0.0;
        let next_fraction =
            if top_candidate && (!editor_candidate || top_dev.abs() >= editor_dev.abs()) {
                Some((top_actual / top_max_actual).clamp(0.0, 1.0))
            } else if editor_candidate {
                Some((editor_actual / editor_max_actual).clamp(0.0, 1.0))
            } else {
                None
            };
        if let Some(fraction) = next_fraction {
            self.scroll_fraction = fraction;
            ui.ctx().request_repaint();
        }
        #[cfg(test)]
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                egui::Id::unique(EDITOR_SCROLL_TEST_KEY),
                (top_actual, editor_actual, editor_max_actual),
            );
        });
        None
    }
}

fn side_labels(
    operation: Option<OperationKind>,
) -> (&'static str, &'static str, &'static str, &'static str) {
    let (current_hint, incoming_hint) = match operation {
        Some(OperationKind::Merge) => ("Current branch", "Branch being merged"),
        Some(OperationKind::Rebase) => ("Onto / upstream", "Commit being replayed"),
        Some(OperationKind::CherryPick) => ("Current branch", "Cherry-picked commit"),
        Some(OperationKind::Revert) => ("Current branch", "Reverted commit"),
        None => ("Ours (stage 2)", "Theirs (stage 3)"),
    };
    (
        "Current (ours)",
        current_hint,
        "Incoming (theirs)",
        incoming_hint,
    )
}

fn source_row_height(ui: &egui::Ui, font: &FontId) -> f32 {
    ui.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(" ".to_owned(), font.clone(), Color32::WHITE)
            .size()
            .y
    })
}

#[allow(clippy::too_many_arguments)]
fn show_side(
    ui: &mut egui::Ui,
    display: &[DisplayRow],
    selections: &[BlockSelection],
    side: Side,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
    toggled: &mut Option<(usize, ConflictSide, usize)>,
) {
    let conflict_side = match side {
        Side::Old => ConflictSide::Ours,
        Side::New => ConflictSide::Theirs,
    };
    let item_spacing = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing.y = 0.0;
    // Reserve the same fixed slot for every row in both panes. The row contents
    // are selectable labels, and pinning the slot height keeps the two panes
    // from drifting apart line by line.
    let row_height = source_row_height(ui, font);
    let row_size = egui::vec2(ui.available_width().max(1.0), row_height);
    for display_row in display {
        let (_, row_rect) = ui.allocate_space(row_size);
        let mut row_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row_rect)
                .layout(egui::Layout::left_to_right(Align::Min)),
        );
        let ui = &mut row_ui;
        let pair = display_pair(&display_row.row);
        let indexed = match side {
            Side::Old => display_row.row.ours.as_ref(),
            Side::New => display_row.row.theirs.as_ref(),
        };
        let clickable = display_row.block.is_some()
            && indexed.is_some_and(|line| diff::is_change_kind(line.line.kind));
        if clickable {
            let block = display_row.block.expect("clickable rows belong to a block");
            let line = indexed.expect("clickable rows have a line");
            let selected = is_selected(selections.get(block), conflict_side, line.index);
            if selected {
                let clip = ui.clip_rect();
                ui.painter().rect_filled(
                    egui::Rect::from_x_y_ranges(clip.x_range(), row_rect.y_range()),
                    0.0,
                    ui.visuals().selection.bg_fill,
                );
                ui.painter().rect_filled(
                    egui::Rect::from_min_max(
                        row_rect.left_top(),
                        egui::pos2(row_rect.left() + 3.0, row_rect.bottom()),
                    ),
                    0.0,
                    ui.visuals().selection.stroke.color,
                );
            }
            let parts = diff::split_row_parts(&pair, side, language, palette, base, font);
            let response = show_line_parts(ui, parts, egui::TextWrapMode::Extend)
                .on_hover_text("Click to include or exclude this line");
            if response.clicked() {
                *toggled = Some((block, conflict_side, line.index));
            }
        } else if indexed.is_some() {
            let parts = diff::split_row_parts(&pair, side, language, palette, base, font);
            show_line_parts(ui, parts, egui::TextWrapMode::Extend);
        } else {
            ui.add(
                egui::Label::new(diff::split_filler(font)).wrap_mode(egui::TextWrapMode::Extend),
            );
        }
    }
    ui.spacing_mut().item_spacing = item_spacing;
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARKED: &str = "one\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> branch\nthree\n";

    fn selections_for(blocks: &[ConflictBlock]) -> Vec<BlockSelection> {
        blocks
            .iter()
            .map(|block| BlockSelection {
                ours: vec![false; block.ours.len()],
                theirs: vec![false; block.theirs.len()],
            })
            .collect()
    }

    fn numbers(len: usize) -> Vec<u32> {
        (1..=len as u32).collect()
    }

    fn rows_for(blocks: &[ConflictBlock]) -> Vec<Vec<BlockRow>> {
        blocks
            .iter()
            .map(|block| {
                pair_block_lines(
                    &block.ours,
                    &block.theirs,
                    &numbers(block.ours.len()),
                    &numbers(block.theirs.len()),
                )
            })
            .collect()
    }

    #[test]
    fn parses_two_way_conflict_blocks() {
        let blocks = parse_conflict_blocks(MARKED);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].start_line, 1);
        assert_eq!(blocks[0].end_line, 6);
        assert_eq!(blocks[0].ours, vec!["ours"]);
        assert_eq!(blocks[0].theirs, vec!["theirs"]);
        assert_eq!(blocks[0].base, None);
    }

    #[test]
    fn parses_diff3_base_section() {
        let text = "<<<<<<< HEAD\na\n||||||| base\nb\n=======\nc\n>>>>>>> other\n";
        let blocks = parse_conflict_blocks(text);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].base.as_deref(), Some(&["b".to_owned()][..]));
    }

    #[test]
    fn ignores_unterminated_markers() {
        assert!(parse_conflict_blocks("<<<<<<< HEAD\nours\n").is_empty());
    }

    #[test]
    fn splices_chosen_sides_and_keeps_markers_when_untouched() {
        let blocks = parse_conflict_blocks(MARKED);
        let untouched = splice_conflict(MARKED, &blocks, &[None]);
        assert_eq!(untouched, MARKED);
        let ours = splice_conflict(MARKED, &blocks, &[Some(ConflictSide::Ours)]);
        assert_eq!(ours, "one\nours\nthree\n");
        let theirs = splice_conflict(MARKED, &blocks, &[Some(ConflictSide::Theirs)]);
        assert_eq!(theirs, "one\ntheirs\nthree\n");
    }

    #[test]
    fn handles_multiple_blocks() {
        let text =
            "<<<<<<< a\n1\n=======\n2\n>>>>>>> b\nmid\n<<<<<<< a\n3\n=======\n4\n>>>>>>> b\n";
        let blocks = parse_conflict_blocks(text);
        assert_eq!(blocks.len(), 2);
        let result = splice_conflict(
            text,
            &blocks,
            &[Some(ConflictSide::Ours), Some(ConflictSide::Theirs)],
        );
        assert_eq!(result, "1\nmid\n4\n");
    }

    #[test]
    fn pairs_context_and_changed_lines() {
        let rows = pair_block_lines(
            &["same".to_owned(), "old".to_owned()],
            &["same".to_owned(), "new".to_owned(), "extra".to_owned()],
            &numbers(2),
            &numbers(3),
        );
        assert_eq!(rows.len(), 3);
        assert!(is_context_row(&rows[0]));
        assert_eq!(rows[1].ours.as_ref().unwrap().line.kind, LineKind::Del);
        assert_eq!(rows[1].theirs.as_ref().unwrap().line.kind, LineKind::Add);
        assert!(rows[2].ours.is_none());
        assert_eq!(rows[2].theirs.as_ref().unwrap().line.kind, LineKind::Add);
    }

    #[test]
    fn uses_side_file_line_numbers() {
        let text = "one\n<<<<<<< HEAD\na\nb\n=======\nx\n>>>>>>> branch\nthree\n";
        let mut resolver = ConflictResolver::default();
        resolver.load(
            "src/main.rs",
            None,
            Some("zero\none\na\nb\nthree\n".to_owned()),
            Some("zero\none\nx\nthree\n".to_owned()),
            text,
            false,
        );
        let row = &resolver.block_rows[0][0];
        assert_eq!(row.ours.as_ref().unwrap().line.old_no, Some(3));
        assert_eq!(row.theirs.as_ref().unwrap().line.new_no, Some(3));
        assert_eq!(
            resolver.display[0].row.ours.as_ref().unwrap().line.old_no,
            Some(1)
        );
        assert_eq!(
            resolver.display[0].row.theirs.as_ref().unwrap().line.new_no,
            Some(1)
        );
    }

    #[test]
    fn keeps_markers_until_a_line_is_picked() {
        let blocks = parse_conflict_blocks(MARKED);
        let rows = rows_for(&blocks);
        let selections = selections_for(&blocks);
        assert_eq!(splice_selected(MARKED, &blocks, &rows, &selections), MARKED);
    }

    #[test]
    fn picks_individual_lines_from_either_side() {
        let text = "one\n<<<<<<< HEAD\na\nb\n=======\nx\n>>>>>>> branch\nthree\n";
        let blocks = parse_conflict_blocks(text);
        let rows = rows_for(&blocks);
        let mut selections = selections_for(&blocks);

        selections[0].ours[1] = true;
        assert_eq!(
            splice_selected(text, &blocks, &rows, &selections),
            "one\nb\nthree\n"
        );

        selections[0].theirs[0] = true;
        assert_eq!(
            splice_selected(text, &blocks, &rows, &selections),
            "one\nx\nb\nthree\n"
        );
    }

    #[test]
    fn picks_both_sides_of_the_same_row_in_order() {
        let text = "<<<<<<< HEAD\na\n=======\nx\n>>>>>>> branch\n";
        let blocks = parse_conflict_blocks(text);
        let rows = rows_for(&blocks);
        let mut selections = selections_for(&blocks);
        selections[0].ours[0] = true;
        selections[0].theirs[0] = true;
        assert_eq!(splice_selected(text, &blocks, &rows, &selections), "a\nx\n");
    }

    #[test]
    fn includes_shared_lines_once_when_a_block_is_activated() {
        let text = "<<<<<<< HEAD\nsame\nours\n=======\nsame\ntheirs\n>>>>>>> branch\n";
        let blocks = parse_conflict_blocks(text);
        let rows = rows_for(&blocks);
        let mut selections = selections_for(&blocks);
        selections[0].theirs[1] = true;
        assert_eq!(
            splice_selected(text, &blocks, &rows, &selections),
            "same\ntheirs\n"
        );
    }

    #[test]
    fn choosing_a_side_selects_all_of_its_lines() {
        let text = "one\n<<<<<<< HEAD\na\nb\n=======\nx\n>>>>>>> branch\nthree\n";
        let mut resolver = ConflictResolver::default();
        resolver.load(
            "src/main.rs",
            None,
            Some("one\na\nb\nthree\n".to_owned()),
            Some("one\nx\nthree\n".to_owned()),
            text,
            false,
        );
        resolver.choose(0, ConflictSide::Ours);
        assert_eq!(resolver.result, "one\na\nb\nthree\n");
        resolver.choose(0, ConflictSide::Theirs);
        assert_eq!(resolver.result, "one\nx\nthree\n");
    }

    #[test]
    fn toggling_a_line_mixes_sides() {
        let text = "one\n<<<<<<< HEAD\na\nb\n=======\nx\n>>>>>>> branch\nthree\n";
        let mut resolver = ConflictResolver::default();
        resolver.load(
            "src/main.rs",
            None,
            Some("one\na\nb\nthree\n".to_owned()),
            Some("one\nx\nthree\n".to_owned()),
            text,
            false,
        );
        resolver.toggle_line(0, ConflictSide::Ours, 0);
        resolver.toggle_line(0, ConflictSide::Theirs, 0);
        assert_eq!(resolver.result, "one\na\nx\nthree\n");
    }

    #[test]
    fn navigating_blocks_scrolls_the_source_panes() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        let mut result =
            String::from("<<<<<<< HEAD\nfirst ours\n=======\nfirst theirs\n>>>>>>> branch\n");
        let mut ours = String::from("first ours\n");
        let mut theirs = String::from("first theirs\n");
        for index in 0..80 {
            let line = format!("common {index}");
            result.push_str(&line);
            result.push('\n');
            ours.push_str(&line);
            ours.push('\n');
            theirs.push_str(&line);
            theirs.push('\n');
        }
        result.push_str("<<<<<<< HEAD\nsecond ours\n=======\nsecond theirs\n>>>>>>> branch\n");
        ours.push_str("second ours\n");
        theirs.push_str("second theirs\n");

        let mut resolver = ConflictResolver::default();
        resolver.load("src/main.rs", None, Some(ours), Some(theirs), result, false);

        let mut harness = Harness::builder()
            .with_size([900.0, 700.0])
            .with_max_steps(64)
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_ui_state(
                |ui, resolver: &mut ConflictResolver| {
                    resolver.show_body(ui, None);
                },
                resolver,
            );
        harness.run();

        assert_eq!(harness.state().active, 0);
        let before = harness.state().scroll_fraction;
        harness.get_by_label("↓").click();
        harness.run();

        assert_eq!(harness.state().active, 1);
        assert!(
            harness.state().scroll_fraction > before,
            "panes did not scroll to the next block: {before} -> {}",
            harness.state().scroll_fraction
        );
    }

    #[test]
    fn scrolling_the_incoming_pane_moves_the_current_pane() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        let mut result = String::from("<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> branch\n");
        let mut ours = String::from("ours\n");
        let mut theirs = String::from("theirs\n");
        for index in 0..80 {
            let line = format!("common {index}");
            result.push_str(&line);
            result.push('\n');
            ours.push_str(&line);
            ours.push('\n');
            theirs.push_str(&line);
            theirs.push('\n');
        }
        let mut resolver = ConflictResolver::default();
        resolver.load("src/main.rs", None, Some(ours), Some(theirs), result, false);

        let mut harness = Harness::builder()
            .with_size([900.0, 700.0])
            .with_max_steps(64)
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_ui_state(
                |ui, resolver: &mut ConflictResolver| {
                    resolver.show_body(ui, None);
                },
                resolver,
            );
        harness.run();

        let before = harness
            .query_all_by_label("common 10")
            .next()
            .expect("current line")
            .rect()
            .top();
        let incoming = harness
            .query_all_by_label("common 10")
            .nth(1)
            .expect("incoming line")
            .rect()
            .center();
        harness.hover_at(incoming);
        harness.run();
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -300.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();

        let after = harness
            .query_all_by_label("common 10")
            .next()
            .expect("current line")
            .rect()
            .top();
        assert!(
            after < before - 1.0,
            "current pane did not follow the incoming pane: {before} -> {after}"
        );
    }

    #[test]
    fn scrolling_a_source_pane_scrolls_the_result_editor() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        let mut result = String::from("<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> branch\n");
        let mut ours = String::from("ours\n");
        let mut theirs = String::from("theirs\n");
        for index in 0..160 {
            let line = format!("common {index}");
            result.push_str(&line);
            result.push('\n');
            ours.push_str(&line);
            ours.push('\n');
            theirs.push_str(&line);
            theirs.push('\n');
        }
        let mut resolver = ConflictResolver::default();
        resolver.load("src/main.rs", None, Some(ours), Some(theirs), result, false);

        let mut harness = Harness::builder()
            .with_size([900.0, 700.0])
            .with_max_steps(16)
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_ui_state(
                |ui, resolver: &mut ConflictResolver| {
                    resolver.show_body(ui, None);
                },
                resolver,
            );
        harness.run();

        let target = harness
            .query_all_by_label_contains("common 1")
            .next()
            .expect("common line in a source pane")
            .rect()
            .center();
        harness.hover_at(target);
        harness.run();
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();

        let (top, editor, _) = editor_scroll(&harness);
        assert!(top > 0.0, "source pane did not scroll: {top}");
        assert!(editor > 0.0, "result editor did not follow: {editor}");

        // The editor keeps its own scroll position, so it must be able to reach
        // its own bottom even when it is taller than the source panes.
        let editor_pos = harness
            .get_by_label("Result — edit to resolve")
            .rect()
            .center()
            + egui::vec2(0.0, 30.0);
        harness.hover_at(editor_pos);
        harness.run();
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -100_000.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();

        let (top_after, editor_after, editor_max) = editor_scroll(&harness);
        assert!(
            editor_after >= editor_max - 0.5,
            "result editor did not reach the bottom: {editor_after} / {editor_max}"
        );
        assert!(
            top_after > top,
            "source panes did not follow the editor: {top} -> {top_after}"
        );
    }

    fn editor_scroll(harness: &egui_kittest::Harness<'_, ConflictResolver>) -> (f32, f32, f32) {
        harness
            .ctx
            .data(|data| data.get_temp::<(f32, f32, f32)>(egui::Id::unique(EDITOR_SCROLL_TEST_KEY)))
            .expect("scroll offsets recorded")
    }
}

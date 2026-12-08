use eframe::egui::{self, Align, Color32, FontId};
use git_centola_types::OperationKind;
use similar::{ChangeTag, TextDiff};

use crate::widgets::code_editor;
use crate::widgets::diff::{self, DiffHunk, DiffLine, LineKind, Side};
use crate::widgets::highlight::{HighlightPalette, Language, language_for_path};
use crate::widgets::line::show_line_parts;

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
    pub binary: bool,
    pub blocks: Vec<ConflictBlock>,
    pub selections: Vec<BlockSelection>,
    block_rows: Vec<Vec<BlockRow>>,
    display: Vec<DisplayRow>,
    pub active: usize,
    pane_scroll_y: f32,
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
        self.binary = false;
        self.blocks.clear();
        self.selections.clear();
        self.block_rows.clear();
        self.display.clear();
        self.active = 0;
        self.pane_scroll_y = 0.0;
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
        self.display = build_display(&self.original, &self.blocks, &self.block_rows);
        self.selections = self
            .blocks
            .iter()
            .map(|block| BlockSelection {
                ours: vec![false; block.ours.len()],
                theirs: vec![false; block.theirs.len()],
            })
            .collect();
        self.active = 0;
        self.pane_scroll_y = 0.0;
        self.recompute();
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
        }
    }

    pub fn previous_block(&mut self) {
        self.active = self.active.saturating_sub(1);
    }

    pub fn show_body(
        &mut self,
        ui: &mut egui::Ui,
        operation: Option<OperationKind>,
    ) -> Option<ConflictOutcome> {
        let language = language_for_path(&self.path);
        let palette = HighlightPalette::for_visuals(ui.visuals());
        let base_color = ui.visuals().text_color();
        let font = FontId::monospace(12.0);
        let (current_label, current_hint, incoming_label, incoming_hint) = side_labels(operation);

        if self.blocks.is_empty() {
            ui.label(if self.binary {
                "Binary content — choose a side to resolve this file."
            } else {
                "No conflict markers found. Edit the result, or choose a side."
            });
        } else {
            ui.horizontal(|ui| {
                ui.label(format!("{} conflict block(s)", self.blocks.len()));
                if ui
                    .small_button("↑")
                    .on_hover_text("Previous conflict")
                    .clicked()
                {
                    self.previous_block();
                }
                ui.label(format!("{} / {}", self.active + 1, self.blocks.len()));
                if ui
                    .small_button("↓")
                    .on_hover_text("Next conflict")
                    .clicked()
                {
                    self.next_block();
                }
                if ui.small_button("All current").clicked() {
                    self.choose_all(ConflictSide::Ours);
                }
                if ui.small_button("All incoming").clicked() {
                    self.choose_all(ConflictSide::Theirs);
                }
            });
        }

        let has_panes = !self.blocks.is_empty() && !self.display.is_empty();
        let body_height = ui.available_height().max(220.0);
        let chrome_height = 96.0;
        let flexible_height = (body_height - chrome_height).max(180.0);
        let pane_height = if has_panes {
            (flexible_height * 0.6).clamp(140.0, (flexible_height - 100.0).max(140.0))
        } else {
            0.0
        };

        if has_panes {
            ui.horizontal_top(|ui| {
                let width = (ui.available_width() - 12.0).max(240.0) / 2.0;
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 0.0),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        ui.strong(current_label).on_hover_text(current_hint);
                    },
                );
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 0.0),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        ui.strong(incoming_label).on_hover_text(incoming_hint);
                    },
                );
            });
            ui.add_space(4.0);

            let mut shared_scroll = self.pane_scroll_y;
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
                            .vertical_scroll_offset(shared_scroll)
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
                let left_scroll = left.inner.state.clamped_offset().y;
                if (left_scroll - shared_scroll).abs() > 0.5 {
                    shared_scroll = left_scroll;
                }

                let right = ui.allocate_ui_with_layout(
                    egui::vec2(width, pane_height),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        egui::ScrollArea::both()
                            .id_salt("conflict-incoming-pane")
                            .auto_shrink([false, false])
                            .vertical_scroll_offset(shared_scroll)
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
                let right_scroll = right.inner.state.clamped_offset().y;
                if (right_scroll - shared_scroll).abs() > 0.5 {
                    shared_scroll = right_scroll;
                    ui.ctx().request_repaint();
                }
            });
            self.pane_scroll_y = shared_scroll;
            if let Some((block, side, index)) = toggled {
                self.toggle_line(block, side, index);
            }
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong("Result — edit to resolve");
            if !self.blocks.is_empty() {
                if ui.small_button("Use current lines").clicked() {
                    self.choose_active(ConflictSide::Ours);
                }
                if ui.small_button("Use incoming lines").clicked() {
                    self.choose_active(ConflictSide::Theirs);
                }
            }
        });
        let before = self.result.clone();
        let editor_height = if has_panes {
            (flexible_height - pane_height).max(110.0)
        } else {
            (body_height - 48.0).max(110.0)
        };
        ui.allocate_ui(egui::vec2(ui.available_width(), editor_height), |ui| {
            code_editor::show_editable(ui, &mut self.result, 10);
        });
        if before != self.result {
            for selection in &mut self.selections {
                selection.ours.fill(false);
                selection.theirs.fill(false);
            }
        }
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
    for display_row in display {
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
            let job = diff::split_row_job(&pair, side, language, palette, base, font);
            let response = ui
                .add(egui::Button::new(job).selected(selected).frame(false))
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
}

use std::collections::HashMap;

use eframe::egui::{self, FontId};

use crate::widgets::code_editor;
use crate::widgets::highlight::{HighlightPalette, append_highlighted, language_for_path};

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

/// Map a side file line index to the conflict block it belongs to.
fn map_side_lines(
    blocks: &[ConflictBlock],
    text: Option<&str>,
    side: ConflictSide,
) -> HashMap<usize, usize> {
    let mut map = HashMap::new();
    let Some(text) = text else {
        return map;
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
        if let Some(start) = found {
            for offset in 0..wanted.len() {
                map.insert(start + offset, block_index);
            }
            cursor = start + wanted.len();
        }
    }
    map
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
    pub choices: Vec<Option<ConflictSide>>,
    pub active: usize,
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
        self.choices.clear();
        self.active = 0;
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
        self.result = self.original.clone();
        self.binary = binary;
        self.blocks = parse_conflict_blocks(&self.original);
        self.choices = vec![None; self.blocks.len()];
        self.active = 0;
    }

    pub fn editable(&self) -> bool {
        !self.binary && !self.blocks.is_empty()
    }

    pub fn choose(&mut self, block: usize, side: ConflictSide) {
        if let Some(choice) = self.choices.get_mut(block) {
            *choice = Some(side);
            self.result = splice_conflict(&self.original, &self.blocks, &self.choices);
            self.active = block;
        }
    }

    pub fn choose_all(&mut self, side: ConflictSide) {
        self.choices.fill(Some(side));
        self.result = splice_conflict(&self.original, &self.blocks, &self.choices);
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

    pub fn show_body(&mut self, ui: &mut egui::Ui) -> Option<ConflictOutcome> {
        let language = language_for_path(&self.path);
        let palette = HighlightPalette::for_visuals(ui.visuals());
        let base_color = ui.visuals().text_color();
        let font = FontId::monospace(12.0);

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
                if ui.small_button("All ours").clicked() {
                    self.choose_all(ConflictSide::Ours);
                }
                if ui.small_button("All theirs").clicked() {
                    self.choose_all(ConflictSide::Theirs);
                }
            });
        }

        let ours_map = map_side_lines(&self.blocks, self.ours.as_deref(), ConflictSide::Ours);
        let theirs_map = map_side_lines(&self.blocks, self.theirs.as_deref(), ConflictSide::Theirs);
        let base_map = map_side_lines(&self.blocks, self.base.as_deref(), ConflictSide::Base);

        let mut chosen = None;
        type Pane = (
            &'static str,
            Option<String>,
            HashMap<usize, usize>,
            Option<ConflictSide>,
        );
        let panes: Vec<Pane> = vec![
            (
                "Base",
                self.base.clone(),
                base_map,
                Some(ConflictSide::Base),
            ),
            (
                "Ours",
                self.ours.clone(),
                ours_map,
                Some(ConflictSide::Ours),
            ),
            (
                "Theirs",
                self.theirs.clone(),
                theirs_map,
                Some(ConflictSide::Theirs),
            ),
        ];

        let content_height = ui.ctx().content_rect().height();
        let height = (content_height * 0.35).clamp(140.0, 360.0);
        egui::ScrollArea::both()
            .id_salt("conflict-panes")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = (ui.available_width() - 16.0).max(240.0) / 3.0;
                ui.horizontal_top(|ui| {
                    for (label, content, line_map, side) in panes {
                        ui.allocate_ui_with_layout(
                            egui::vec2(width, height),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.strong(label);
                                match content.as_deref() {
                                    None => {
                                        ui.weak("(deleted)");
                                    }
                                    Some(text) => {
                                        for (index, line) in text.split('\n').enumerate() {
                                            let line = line.trim_end_matches('\r');
                                            let mapped = line_map.get(&index).copied();
                                            let selected = mapped.is_some_and(|block| {
                                                self.choices.get(block).copied().flatten() == side
                                            });
                                            let mut job = egui::text::LayoutJob::default();
                                            append_highlighted(
                                                &mut job, line, language, &font, palette,
                                                base_color,
                                            );
                                            let response = ui.add(
                                                egui::Button::new(job)
                                                    .selected(selected)
                                                    .frame(false),
                                            );
                                            if response.clicked()
                                                && let (Some(block), Some(side)) = (mapped, side)
                                            {
                                                chosen = Some((block, side));
                                            }
                                        }
                                    }
                                }
                            },
                        );
                    }
                });
            });
        if let Some((block, side)) = chosen {
            self.choose(block, side);
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong("Result — edit to resolve");
            if !self.blocks.is_empty() {
                if ui.small_button("Use ours").clicked() {
                    self.choose_active(ConflictSide::Ours);
                }
                if ui.small_button("Use theirs").clicked() {
                    self.choose_active(ConflictSide::Theirs);
                }
            }
        });
        let before = self.result.clone();
        let editor_height = (content_height - height - 220.0).clamp(120.0, 320.0);
        ui.allocate_ui(egui::vec2(ui.available_width(), editor_height), |ui| {
            code_editor::show_editable(ui, &mut self.result, 10);
        });
        if before != self.result {
            self.choices.clear();
            self.choices.resize(self.blocks.len(), None);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARKED: &str = "one\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> branch\nthree\n";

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
    fn maps_side_lines_to_blocks() {
        let blocks = parse_conflict_blocks(MARKED);
        let map = map_side_lines(&blocks, Some("one\nours\nthree\n"), ConflictSide::Ours);
        assert_eq!(map.get(&1), Some(&0));
        assert_eq!(map.get(&0), None);
    }
}

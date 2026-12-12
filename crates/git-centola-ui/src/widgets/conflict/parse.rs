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

pub(super) fn has_marker(line: &str, marker: char) -> bool {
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

pub(super) fn is_ours(line: &str) -> bool {
    has_marker(line, '<')
}

pub(super) fn is_base(line: &str) -> bool {
    has_marker(line, '|')
}

pub(super) fn is_theirs(line: &str) -> bool {
    has_marker(line, '>')
}

pub(super) fn is_separator(line: &str) -> bool {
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

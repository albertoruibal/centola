use super::*;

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

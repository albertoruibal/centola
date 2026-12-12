use super::*;

pub(super) fn side_labels(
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

pub(super) fn source_row_height(ui: &egui::Ui, font: &FontId) -> f32 {
    ui.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(" ".to_owned(), font.clone(), Color32::WHITE)
            .size()
            .y
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn show_side(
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

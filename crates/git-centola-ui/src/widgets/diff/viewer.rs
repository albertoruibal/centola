use super::*;

pub(super) fn viewer_signature(path: &str, patch: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    patch.hash(&mut hasher);
    hasher.finish()
}

/// Persistent layout and navigation state shared by the inline and modal viewers.
#[derive(Debug, Clone)]
pub struct DiffViewer {
    pub layout: DiffView,
    pub change_index: usize,
    pending_scroll: Option<usize>,
    pending_scroll_instant: bool,
    last_signature: Option<u64>,
    split_scroll_y: f32,
}

impl Default for DiffViewer {
    fn default() -> Self {
        Self {
            layout: DiffView::Unified,
            change_index: 0,
            pending_scroll: None,
            pending_scroll_instant: false,
            last_signature: None,
            split_scroll_y: 0.0,
        }
    }
}

impl DiffViewer {
    pub fn with_layout(layout: DiffView) -> Self {
        Self {
            layout,
            ..Self::default()
        }
    }

    /// Forget the current file so the next show starts at its first diff.
    pub fn reset(&mut self) {
        self.change_index = 0;
        self.pending_scroll = None;
        self.pending_scroll_instant = false;
        self.last_signature = None;
        self.split_scroll_y = 0.0;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, patch: &str, path: &str) -> egui::Response {
        let sections = parse_patch(patch);
        let total = change_count(&sections);
        let signature = viewer_signature(path, patch);
        if self.last_signature != Some(signature) {
            self.last_signature = Some(signature);
            self.change_index = 0;
            self.pending_scroll = (total > 0).then_some(0);
            self.pending_scroll_instant = true;
            self.split_scroll_y = 0.0;
        }
        self.clamp(total);
        self.layout = match shared_layout(ui.ctx()) {
            Some(layout) => layout,
            None => {
                store_layout(ui.ctx(), self.layout);
                self.layout
            }
        };

        let mut response = ui
            .horizontal(|ui| {
                egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(path).monospace()).truncate());
                    },
                    |ui| {
                        if ui
                            .selectable_label(
                                self.layout == DiffView::Split,
                                DiffView::Split.label(),
                            )
                            .clicked()
                        {
                            self.layout = DiffView::Split;
                            store_layout(ui.ctx(), self.layout);
                        }
                        if ui
                            .selectable_label(
                                self.layout == DiffView::Unified,
                                DiffView::Unified.label(),
                            )
                            .clicked()
                        {
                            self.layout = DiffView::Unified;
                            store_layout(ui.ctx(), self.layout);
                        }
                        ui.add_space(8.0);
                        let next = ui
                            .add_enabled(
                                total > 0 && self.change_index + 1 < total,
                                egui::Button::new("↓").small(),
                            )
                            .on_hover_text("Next diff (N)");
                        if next.clicked() {
                            self.step(true, total);
                        }
                        ui.label(if total == 0 {
                            "no changes".to_owned()
                        } else {
                            format!("diff {} / {total}", self.change_index + 1)
                        });
                        let previous = ui
                            .add_enabled(
                                total > 0 && self.change_index > 0,
                                egui::Button::new("↑").small(),
                            )
                            .on_hover_text("Previous diff (P)");
                        if previous.clicked() {
                            self.step(false, total);
                        }
                        ui.add_space(8.0);
                    },
                );
            })
            .response;

        let wants_keys =
            ui.rect_contains_pointer(ui.max_rect()) && !ui.ctx().egui_wants_keyboard_input();
        if wants_keys
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::N))
        {
            self.step(true, total);
            response.mark_changed();
        } else if wants_keys
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::P))
        {
            self.step(false, total);
            response.mark_changed();
        }

        response |= match self.layout {
            DiffView::Unified => self.show_unified(ui, &sections, path),
            DiffView::Split => self.show_split(ui, &sections, path),
        };
        response
    }

    fn step(&mut self, forward: bool, total: usize) {
        if total == 0 {
            return;
        }
        let next = if forward {
            (self.change_index + 1).min(total - 1)
        } else {
            self.change_index.saturating_sub(1)
        };
        if next != self.change_index {
            self.change_index = next;
            self.pending_scroll = Some(self.change_index);
            self.pending_scroll_instant = false;
        }
    }

    fn clamp(&mut self, total: usize) {
        if total == 0 {
            self.change_index = 0;
        } else if self.change_index >= total {
            self.change_index = total - 1;
        }
        if self.pending_scroll.is_some_and(|index| index >= total) {
            self.pending_scroll = None;
        }
    }

    fn show_unified(
        &mut self,
        ui: &mut egui::Ui,
        sections: &[DiffSection],
        path: &str,
    ) -> egui::Response {
        let language = language_for_path(path);
        let palette = HighlightPalette::for_visuals(ui.visuals());
        let base = ui.visuals().text_color();
        let font = FontId::monospace(12.0);
        let mut change_index = 0usize;
        egui::ScrollArea::both()
            .id_salt("diff-unified")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for section in sections {
                    for line in &section.meta {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&line.text)
                                    .monospace()
                                    .color(base.gamma_multiply(0.55)),
                            )
                            .wrap_mode(egui::TextWrapMode::Extend),
                        );
                    }
                    for hunk in &section.hunks {
                        show_unified_hunk(
                            ui,
                            hunk,
                            language,
                            &palette,
                            base,
                            &font,
                            &mut change_index,
                            &mut self.pending_scroll,
                            self.pending_scroll_instant,
                        );
                    }
                }
            });
        if self.pending_scroll.is_some() {
            self.pending_scroll = None;
        }
        ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover())
    }

    fn show_split(
        &mut self,
        ui: &mut egui::Ui,
        sections: &[DiffSection],
        path: &str,
    ) -> egui::Response {
        let language = language_for_path(path);
        let palette = HighlightPalette::for_visuals(ui.visuals());
        let base = ui.visuals().text_color();
        let font = FontId::monospace(12.0);
        let mut change_index = 0usize;
        let mut shared_scroll = self.split_scroll_y;
        let mut response = ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover());
        let height = ui.available_height();
        response |= ui
            .horizontal(|ui| {
                let width = (ui.available_width() - 12.0) / 2.0;
                let old = ui.allocate_ui_with_layout(
                    egui::vec2(width, height),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        egui::ScrollArea::both()
                            .id_salt("diff-split-old")
                            .auto_shrink([false, false])
                            .vertical_scroll_offset(shared_scroll)
                            .show(ui, |ui| {
                                change_index = 0;
                                show_split_side(
                                    ui,
                                    sections,
                                    Side::Old,
                                    language,
                                    &palette,
                                    base,
                                    &font,
                                    &mut change_index,
                                    &mut self.pending_scroll,
                                    self.pending_scroll_instant,
                                );
                            })
                    },
                );
                let old_scroll = old.inner.state.clamped_offset().y;
                if (old_scroll - shared_scroll).abs() > 0.5 {
                    shared_scroll = old_scroll;
                }
                let new = ui.allocate_ui_with_layout(
                    egui::vec2(width, height),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        egui::ScrollArea::both()
                            .id_salt("diff-split-new")
                            .auto_shrink([false, false])
                            .vertical_scroll_offset(shared_scroll)
                            .show(ui, |ui| {
                                let mut ignored_index = 0;
                                let mut ignored_scroll = None;
                                show_split_side(
                                    ui,
                                    sections,
                                    Side::New,
                                    language,
                                    &palette,
                                    base,
                                    &font,
                                    &mut ignored_index,
                                    &mut ignored_scroll,
                                    false,
                                );
                            })
                    },
                );
                let new_scroll = new.inner.state.clamped_offset().y;
                #[cfg(test)]
                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        egui::Id::unique(SPLIT_SCROLL_TEST_KEY),
                        (old_scroll, new_scroll),
                    );
                });
                if (new_scroll - shared_scroll).abs() > 0.5 {
                    shared_scroll = new_scroll;
                    ui.ctx().request_repaint();
                }
            })
            .response;
        self.split_scroll_y = shared_scroll;
        if self.pending_scroll.is_some() {
            self.pending_scroll = None;
        }
        response
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Side {
    Old,
    New,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn show_unified_hunk(
    ui: &mut egui::Ui,
    hunk: &DiffHunk,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
    change_index: &mut usize,
    pending_scroll: &mut Option<usize>,
    instant: bool,
) {
    let mut index = 0;
    while index < hunk.lines.len() {
        let line = &hunk.lines[index];
        if is_change_kind(line.kind) {
            let start = index;
            index = change_block_end(&hunk.lines, index);
            let anchor = ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover());
            if *pending_scroll == Some(*change_index) {
                if instant {
                    anchor.scroll_to_me_animation(
                        Some(Align::Center),
                        egui::style::ScrollAnimation::none(),
                    );
                } else {
                    anchor.scroll_to_me(Some(Align::Center));
                }
            }
            show_change_block(ui, &hunk.lines[start..index], language, palette, base, font);
            *change_index += 1;
            continue;
        }
        let parts = line_parts(line, Gutter::Unified, language, palette, base, font);
        show_line_parts(ui, parts, egui::TextWrapMode::Extend);
        index += 1;
    }
}

pub(super) fn show_change_block(
    ui: &mut egui::Ui,
    block: &[DiffLine],
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) {
    let removed: Vec<&DiffLine> = block
        .iter()
        .filter(|line| line.kind == LineKind::Del)
        .collect();
    let added: Vec<&DiffLine> = block
        .iter()
        .filter(|line| line.kind == LineKind::Add)
        .collect();

    if removed.is_empty() || added.is_empty() {
        for line in block {
            let parts = line_parts(line, Gutter::Unified, language, palette, base, font);
            show_line_parts(ui, parts, egui::TextWrapMode::Extend);
        }
        return;
    }

    for offset in 0..removed.len().max(added.len()) {
        if let (Some(old), Some(new)) = (removed.get(offset), added.get(offset)) {
            let old_parts = word_parts(
                old,
                old.text.as_str(),
                new.text.as_str(),
                WordSide::Removed,
                Gutter::Unified,
                language,
                palette,
                base,
                font,
            );
            show_line_parts(ui, old_parts, egui::TextWrapMode::Extend);
            let new_parts = word_parts(
                new,
                old.text.as_str(),
                new.text.as_str(),
                WordSide::Added,
                Gutter::Unified,
                language,
                palette,
                base,
                font,
            );
            show_line_parts(ui, new_parts, egui::TextWrapMode::Extend);
        } else if let Some(old) = removed.get(offset) {
            let parts = line_parts(old, Gutter::Unified, language, palette, base, font);
            show_line_parts(ui, parts, egui::TextWrapMode::Extend);
        } else if let Some(new) = added.get(offset) {
            let parts = line_parts(new, Gutter::Unified, language, palette, base, font);
            show_line_parts(ui, parts, egui::TextWrapMode::Extend);
        }
    }
    for line in block.iter().filter(|line| line.kind == LineKind::NoNewline) {
        let parts = line_parts(line, Gutter::Unified, language, palette, base, font);
        show_line_parts(ui, parts, egui::TextWrapMode::Extend);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn show_split_side(
    ui: &mut egui::Ui,
    sections: &[DiffSection],
    side: Side,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
    change_index: &mut usize,
    pending_scroll: &mut Option<usize>,
    instant: bool,
) {
    for section in sections {
        for line in &section.meta {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&line.text)
                        .monospace()
                        .color(base.gamma_multiply(0.55)),
                )
                .wrap_mode(egui::TextWrapMode::Extend),
            );
        }
        for hunk in &section.hunks {
            let rows = pair_hunk(hunk);
            let mut index = 0;
            while index < rows.len() {
                if split_row_changed(&rows[index]) {
                    let anchor = ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover());
                    if side_is_old(side) && *pending_scroll == Some(*change_index) {
                        if instant {
                            anchor.scroll_to_me_animation(
                                Some(Align::Center),
                                egui::style::ScrollAnimation::none(),
                            );
                        } else {
                            anchor.scroll_to_me(Some(Align::Center));
                        }
                    }
                    while index < rows.len() && split_row_changed(&rows[index]) {
                        show_split_row(ui, &rows[index], side, language, palette, base, font);
                        index += 1;
                    }
                    *change_index += 1;
                } else {
                    show_split_row(ui, &rows[index], side, language, palette, base, font);
                    index += 1;
                }
            }
        }
    }
}

pub(super) fn split_row_changed(row: &(Option<DiffLine>, Option<DiffLine>)) -> bool {
    row.0.as_ref().is_some_and(|line| is_change_kind(line.kind))
        || row.1.as_ref().is_some_and(|line| is_change_kind(line.kind))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn show_split_row(
    ui: &mut egui::Ui,
    row: &(Option<DiffLine>, Option<DiffLine>),
    side: Side,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) {
    let parts = split_row_parts(row, side, language, palette, base, font);
    show_line_parts(ui, parts, egui::TextWrapMode::Extend);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn split_row_parts(
    row: &(Option<DiffLine>, Option<DiffLine>),
    side: Side,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) -> LineParts {
    let (line, paired) = match side {
        Side::Old => (&row.0, &row.1),
        Side::New => (&row.1, &row.0),
    };
    let columns = match side {
        Side::Old => Gutter::Old,
        Side::New => Gutter::New,
    };
    match (line, paired) {
        (Some(line), Some(paired)) if is_change_kind(line.kind) => {
            let (old_text, new_text) = match side {
                Side::Old => (line.text.as_str(), paired.text.as_str()),
                Side::New => (paired.text.as_str(), line.text.as_str()),
            };
            word_parts(
                line,
                old_text,
                new_text,
                match side {
                    Side::Old => WordSide::Removed,
                    Side::New => WordSide::Added,
                },
                columns,
                language,
                palette,
                base,
                font,
            )
        }
        (Some(line), _) => line_parts(line, columns, language, palette, base, font),
        (None, _) => split_filler_parts(columns, font),
    }
}

use super::*;

#[derive(Debug, Clone, Copy)]
struct MetaLoc {
    section: usize,
    line: usize,
}

#[derive(Debug, Clone, Copy)]
struct LineLoc {
    section: usize,
    hunk: usize,
    line: usize,
}

#[derive(Debug, Clone, Copy)]
enum UnifiedRow {
    Meta(MetaLoc),
    Single(LineLoc),
    Changed {
        old: LineLoc,
        new: LineLoc,
        side: WordSide,
    },
}

#[derive(Debug, Clone, Copy)]
struct SplitRow {
    old: Option<LineLoc>,
    new: Option<LineLoc>,
}

#[derive(Debug)]
struct PreparedDiff {
    sections: Vec<DiffSection>,
    unified_rows: Vec<UnifiedRow>,
    split_rows: Vec<SplitRow>,
    unified_change_rows: Vec<usize>,
    split_change_rows: Vec<usize>,
}

impl PreparedDiff {
    fn new(patch: &str) -> Self {
        let sections = parse_patch(patch);
        let mut unified_rows = Vec::new();
        let mut unified_change_rows = Vec::new();
        let mut split_rows = Vec::new();
        let mut split_change_rows = Vec::new();

        for (section_index, section) in sections.iter().enumerate() {
            for (line_index, _) in section.meta.iter().enumerate() {
                unified_rows.push(UnifiedRow::Meta(MetaLoc {
                    section: section_index,
                    line: line_index,
                }));
            }
            for (hunk_index, hunk) in section.hunks.iter().enumerate() {
                let mut index = 0;
                while index < hunk.lines.len() {
                    let line = &hunk.lines[index];
                    if is_change_kind(line.kind) {
                        let end = change_block_end(&hunk.lines, index);
                        unified_change_rows.push(unified_rows.len());
                        let mut removed = Vec::new();
                        let mut added = Vec::new();
                        for (line_index, line) in
                            hunk.lines.iter().enumerate().take(end).skip(index)
                        {
                            if line.kind == LineKind::Del {
                                removed.push(line_index);
                            } else if line.kind == LineKind::Add {
                                added.push(line_index);
                            }
                        }
                        if removed.is_empty() || added.is_empty() {
                            for line_index in index..end {
                                unified_rows.push(UnifiedRow::Single(LineLoc {
                                    section: section_index,
                                    hunk: hunk_index,
                                    line: line_index,
                                }));
                            }
                        } else {
                            for offset in 0..removed.len().max(added.len()) {
                                if let (Some(&old), Some(&new)) =
                                    (removed.get(offset), added.get(offset))
                                {
                                    unified_rows.push(UnifiedRow::Changed {
                                        old: LineLoc {
                                            section: section_index,
                                            hunk: hunk_index,
                                            line: old,
                                        },
                                        new: LineLoc {
                                            section: section_index,
                                            hunk: hunk_index,
                                            line: new,
                                        },
                                        side: WordSide::Removed,
                                    });
                                    unified_rows.push(UnifiedRow::Changed {
                                        old: LineLoc {
                                            section: section_index,
                                            hunk: hunk_index,
                                            line: old,
                                        },
                                        new: LineLoc {
                                            section: section_index,
                                            hunk: hunk_index,
                                            line: new,
                                        },
                                        side: WordSide::Added,
                                    });
                                } else if let Some(&old) = removed.get(offset) {
                                    unified_rows.push(UnifiedRow::Single(LineLoc {
                                        section: section_index,
                                        hunk: hunk_index,
                                        line: old,
                                    }));
                                } else if let Some(&new) = added.get(offset) {
                                    unified_rows.push(UnifiedRow::Single(LineLoc {
                                        section: section_index,
                                        hunk: hunk_index,
                                        line: new,
                                    }));
                                }
                            }
                            for (line_index, line) in
                                hunk.lines.iter().enumerate().take(end).skip(index)
                            {
                                if line.kind == LineKind::NoNewline {
                                    unified_rows.push(UnifiedRow::Single(LineLoc {
                                        section: section_index,
                                        hunk: hunk_index,
                                        line: line_index,
                                    }));
                                }
                            }
                        }
                        index = end;
                    } else {
                        unified_rows.push(UnifiedRow::Single(LineLoc {
                            section: section_index,
                            hunk: hunk_index,
                            line: index,
                        }));
                        index += 1;
                    }
                }

                let mut split_index = 0;
                while split_index < hunk.lines.len() {
                    match hunk.lines[split_index].kind {
                        LineKind::Context => {
                            let loc = LineLoc {
                                section: section_index,
                                hunk: hunk_index,
                                line: split_index,
                            };
                            split_rows.push(SplitRow {
                                old: Some(loc),
                                new: Some(loc),
                            });
                            split_index += 1;
                        }
                        LineKind::NoNewline => split_index += 1,
                        _ => {
                            let mut deleted = Vec::new();
                            let mut added = Vec::new();
                            while split_index < hunk.lines.len() {
                                match hunk.lines[split_index].kind {
                                    LineKind::NoNewline => {}
                                    LineKind::Del => deleted.push(split_index),
                                    LineKind::Add => added.push(split_index),
                                    _ => break,
                                }
                                split_index += 1;
                            }
                            split_change_rows.push(split_rows.len());
                            for offset in 0..deleted.len().max(added.len()) {
                                split_rows.push(SplitRow {
                                    old: deleted.get(offset).copied().map(|line| LineLoc {
                                        section: section_index,
                                        hunk: hunk_index,
                                        line,
                                    }),
                                    new: added.get(offset).copied().map(|line| LineLoc {
                                        section: section_index,
                                        hunk: hunk_index,
                                        line,
                                    }),
                                });
                            }
                        }
                    }
                }
            }
        }

        Self {
            sections,
            unified_rows,
            split_rows,
            unified_change_rows,
            split_change_rows,
        }
    }

    fn meta(&self, loc: MetaLoc) -> &DiffLine {
        &self.sections[loc.section].meta[loc.line]
    }

    fn line(&self, loc: LineLoc) -> &DiffLine {
        &self.sections[loc.section].hunks[loc.hunk].lines[loc.line]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PatchKey {
    path: String,
    hash: u64,
    len: usize,
}

impl PatchKey {
    fn new(path: &str, patch: &str) -> Self {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        patch.hash(&mut hasher);
        Self {
            path: path.to_owned(),
            hash: hasher.finish(),
            len: patch.len(),
        }
    }
}

/// Persistent layout and navigation state shared by the inline and modal viewers.
#[derive(Debug)]
pub struct DiffViewer {
    pub layout: DiffView,
    pub change_index: usize,
    pending_scroll: Option<usize>,
    last_key: Option<PatchKey>,
    prepared: Option<PreparedDiff>,
    split_scroll_y: f32,
}

impl Default for DiffViewer {
    fn default() -> Self {
        Self {
            layout: DiffView::Unified,
            change_index: 0,
            pending_scroll: None,
            last_key: None,
            prepared: None,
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
        self.last_key = None;
        self.prepared = None;
        self.split_scroll_y = 0.0;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, patch: &str, path: &str) -> egui::Response {
        let key = PatchKey::new(path, patch);
        if self.last_key.as_ref() != Some(&key) {
            self.last_key = Some(key);
            self.prepared = Some(PreparedDiff::new(patch));
            self.change_index = 0;
            self.split_scroll_y = 0.0;
            let total = self
                .prepared
                .as_ref()
                .map(|prepared| prepared.unified_change_rows.len())
                .unwrap_or(0);
            self.pending_scroll = (total > 0).then_some(0);
        }
        let total = self
            .prepared
            .as_ref()
            .map(|prepared| prepared.unified_change_rows.len())
            .unwrap_or(0);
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

        let prepared = self.prepared.take().expect("prepared diff is present");
        response |= match self.layout {
            DiffView::Unified => self.show_unified(ui, &prepared, path),
            DiffView::Split => self.show_split(ui, &prepared, path),
        };
        self.prepared = Some(prepared);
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
        prepared: &PreparedDiff,
        path: &str,
    ) -> egui::Response {
        let language = language_for_path(path);
        let palette = HighlightPalette::for_visuals(ui.visuals());
        let base = ui.visuals().text_color();
        let font = FontId::monospace(12.0);
        // Rows are laid out at the height of the monospace font the lines are
        // rendered with, not the theme's `TextStyle::Monospace`, so derive the
        // stride from the same font to keep offsets and rows in step.
        let row_height = row_height_for(ui, &font);
        let target_offset = self
            .pending_scroll
            .and_then(|index| prepared.unified_change_rows.get(index).copied())
            .map(|row| {
                scroll_offset_for_row(
                    row,
                    row_height,
                    ui.available_height(),
                    ui.spacing().item_spacing.y,
                )
            });
        let mut area = egui::ScrollArea::both()
            .id_salt("diff-unified")
            .auto_shrink([false, false]);
        if let Some(offset) = target_offset {
            // The scroll area still holds the previous file's `max_offset`, so a
            // jump past it is read as overscroll and the rubber-band spring
            // coasts the view back to the old file's start. Drop the stale state
            // so the jump lands on fresh bounds.
            reset_scroll_state(ui, "diff-unified");
            area = area.vertical_scroll_offset(offset);
        }
        #[cfg_attr(not(test), allow(unused_variables))]
        let output = show_virtual_rows(
            area,
            ui,
            row_height,
            prepared.unified_rows.len(),
            |ui, index| {
                show_unified_row(
                    ui,
                    prepared,
                    prepared.unified_rows[index],
                    language,
                    &palette,
                    base,
                    &font,
                );
            },
        );
        #[cfg(test)]
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                egui::Id::unique(UNIFIED_SCROLL_TEST_KEY),
                output.state.clamped_offset().y,
            );
        });
        self.pending_scroll = None;
        ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover())
    }

    fn show_split(
        &mut self,
        ui: &mut egui::Ui,
        prepared: &PreparedDiff,
        path: &str,
    ) -> egui::Response {
        let language = language_for_path(path);
        let palette = HighlightPalette::for_visuals(ui.visuals());
        let base = ui.visuals().text_color();
        let font = FontId::monospace(12.0);
        let row_height = row_height_for(ui, &font);
        let height = ui.available_height();
        let target = self
            .pending_scroll
            .and_then(|index| prepared.split_change_rows.get(index).copied())
            .map(|row| scroll_offset_for_row(row, row_height, height, ui.spacing().item_spacing.y));
        let mut shared_scroll = target.unwrap_or(self.split_scroll_y);
        let mut response = ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover());
        response |= ui
            .horizontal(|ui| {
                let width = (ui.available_width() - 12.0) / 2.0;
                let old = ui.allocate_ui_with_layout(
                    egui::vec2(width, height),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        if target.is_some() {
                            reset_scroll_state(ui, "diff-split-old");
                        }
                        show_virtual_rows(
                            egui::ScrollArea::both()
                                .id_salt("diff-split-old")
                                .auto_shrink([false, false])
                                .vertical_scroll_offset(shared_scroll),
                            ui,
                            row_height,
                            prepared.split_rows.len(),
                            |ui, index| {
                                show_split_row(
                                    ui,
                                    prepared,
                                    prepared.split_rows[index],
                                    Side::Old,
                                    language,
                                    &palette,
                                    base,
                                    &font,
                                );
                            },
                        )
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
                        if target.is_some() {
                            reset_scroll_state(ui, "diff-split-new");
                        }
                        show_virtual_rows(
                            egui::ScrollArea::both()
                                .id_salt("diff-split-new")
                                .auto_shrink([false, false])
                                .vertical_scroll_offset(shared_scroll),
                            ui,
                            row_height,
                            prepared.split_rows.len(),
                            |ui, index| {
                                show_split_row(
                                    ui,
                                    prepared,
                                    prepared.split_rows[index],
                                    Side::New,
                                    language,
                                    &palette,
                                    base,
                                    &font,
                                );
                            },
                        )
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
        self.pending_scroll = None;
        response
    }
}

/// Height of one rendered diff row.
fn row_height_for(ui: &egui::Ui, font: &FontId) -> f32 {
    ui.fonts_mut(|fonts| fonts.row_height(font)).max(14.0)
}

/// Forget a scroll area's stored state before jumping to a diff change.
///
/// The stored state carries the previous file's `max_offset`. Without dropping
/// it, egui compares the jump target against those stale bounds, treats the
/// jump as overscroll and lets the rubber-band spring pull the view away from
/// the change.
fn reset_scroll_state(ui: &egui::Ui, salt: &str) {
    // `ScrollArea` keys its state by `ui.make_persistent_id(IdSalt::new(id_salt))`.
    let id = ui.make_persistent_id(egui::IdSalt::new(salt));
    ui.ctx()
        .data_mut(|data| data.remove::<egui::scroll_area::State>(id));
}

fn show_virtual_rows(
    area: egui::ScrollArea,
    ui: &mut egui::Ui,
    row_height: f32,
    total_rows: usize,
    mut add_row: impl FnMut(&mut egui::Ui, usize),
) -> egui::scroll_area::ScrollAreaOutput<()> {
    let spacing_y = ui.spacing().item_spacing.y;
    let stride = row_height + spacing_y;
    area.show_viewport(ui, |ui, viewport| {
        let total_height = (stride * total_rows as f32 - spacing_y).max(0.0);
        ui.set_height(total_height);
        if total_rows == 0 {
            return;
        }
        let min_row = ((viewport.min.y / stride).floor().max(0.0) as usize).min(total_rows);
        let max_row = ((viewport.max.y / stride).ceil() as usize + 1).min(total_rows);
        if min_row >= max_row {
            return;
        }
        ui.add_space(min_row as f32 * stride);
        for index in min_row..max_row {
            // Pin each row to an exact height. The scroll offset a change is
            // jumped to is computed from `row_height`, so letting a row take
            // the height its text lays out to (which differs from `row_height`
            // by the font's pixel rounding, and from the theme's monospace style
            // size) would accumulate a drift that grows with the line number
            // and land the viewport past the change.
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), row_height),
                egui::Sense::hover(),
            );
            let mut row_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            add_row(&mut row_ui, index);
            // Keep the row's horizontal extent (long lines scroll sideways) and
            // its pinned height, so a tall-ish row cannot reintroduce drift.
            let content = row_ui.min_rect();
            if content.is_finite() {
                ui.expand_to_include_rect(egui::Rect::from_x_y_ranges(
                    content.x_range(),
                    rect.y_range(),
                ));
            }
        }
    })
}

fn scroll_offset_for_row(row: usize, row_height: f32, viewport_height: f32, spacing_y: f32) -> f32 {
    let stride = row_height + spacing_y;
    (row as f32 * stride + row_height * 0.5 - viewport_height * 0.5).max(0.0)
}

fn show_meta_row(ui: &mut egui::Ui, line: &DiffLine, base: Color32, font: &FontId) {
    let display = display_line(&line.text);
    ui.add(
        egui::Label::new(
            egui::RichText::new(display.as_ref())
                .font(font.clone())
                .color(base.gamma_multiply(0.55)),
        )
        .wrap_mode(egui::TextWrapMode::Extend),
    );
}

fn show_unified_row(
    ui: &mut egui::Ui,
    prepared: &PreparedDiff,
    row: UnifiedRow,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) {
    match row {
        UnifiedRow::Meta(loc) => show_meta_row(ui, prepared.meta(loc), base, font),
        UnifiedRow::Single(loc) => {
            let parts = line_parts(
                prepared.line(loc),
                Gutter::Unified,
                language,
                palette,
                base,
                font,
            );
            show_line_parts(ui, parts, egui::TextWrapMode::Extend);
        }
        UnifiedRow::Changed { old, new, side } => {
            let old_line = prepared.line(old);
            let new_line = prepared.line(new);
            let line = match side {
                WordSide::Removed => old_line,
                WordSide::Added => new_line,
            };
            let parts = word_parts(
                line,
                &old_line.text,
                &new_line.text,
                side,
                Gutter::Unified,
                language,
                palette,
                base,
                font,
            );
            show_line_parts(ui, parts, egui::TextWrapMode::Extend);
        }
    }
}

fn split_row_parts_for(
    prepared: &PreparedDiff,
    row: SplitRow,
    side: Side,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) -> LineParts {
    let (loc, paired_loc) = match side {
        Side::Old => (row.old, row.new),
        Side::New => (row.new, row.old),
    };
    let columns = match side {
        Side::Old => Gutter::Old,
        Side::New => Gutter::New,
    };
    match (
        loc.map(|loc| prepared.line(loc)),
        paired_loc.map(|loc| prepared.line(loc)),
    ) {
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

#[allow(clippy::too_many_arguments)]
fn show_split_row(
    ui: &mut egui::Ui,
    prepared: &PreparedDiff,
    row: SplitRow,
    side: Side,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) {
    let parts = split_row_parts_for(prepared, row, side, language, palette, base, font);
    show_line_parts(ui, parts, egui::TextWrapMode::Extend);
}

#[derive(Clone, Copy)]
pub(crate) enum Side {
    Old,
    New,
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

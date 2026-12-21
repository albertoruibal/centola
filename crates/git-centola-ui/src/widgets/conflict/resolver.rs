use super::*;

#[derive(Debug, Clone, Default)]
pub struct ConflictResolver {
    pub open: bool,
    pub path: String,
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
    pub original: String,
    pub result: String,
    pub(super) computed_result: String,
    pub binary: bool,
    pub blocks: Vec<ConflictBlock>,
    pub selections: Vec<BlockSelection>,
    pub(super) block_rows: Vec<Vec<BlockRow>>,
    pub(super) display: Vec<DisplayRow>,
    pub active: usize,
    pub(super) scroll_fraction: f32,
    pub(super) top_scroll_max: f32,
    pub(super) editor_scroll_max: f32,
    pub(super) pending_scroll_block: Option<usize>,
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
        if !self.blocks.is_empty() {
            self.pending_scroll_block = Some(0);
        }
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
                chosen: None,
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
        if let Some(selection) = self.selections.get_mut(block) {
            selection.chosen = None;
        }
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
                selection.chosen = Some(ConflictSide::Ours);
            }
            ConflictSide::Theirs => {
                selection.theirs.fill(true);
                selection.ours.fill(false);
                selection.chosen = Some(ConflictSide::Theirs);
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
                    selection.chosen = Some(ConflictSide::Ours);
                }
                ConflictSide::Theirs => {
                    selection.theirs.fill(true);
                    selection.ours.fill(false);
                    selection.chosen = Some(ConflictSide::Theirs);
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

    pub fn show_body(&mut self, ui: &mut egui::Ui, operation: Option<OperationKind>) {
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
                if let Some(row) = self
                    .display
                    .iter()
                    .position(|row| row.block == Some(block) && !is_context_row(&row.row))
                    .or_else(|| self.display.iter().position(|row| row.block == Some(block)))
                {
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
    }
}

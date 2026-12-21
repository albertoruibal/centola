use super::*;

pub struct CommitGraph;

impl CommitGraph {
    #[allow(clippy::too_many_arguments)]
    pub fn show_rows(
        ui: &mut egui::Ui,
        layout: &GraphLayout,
        commits: &[Commit],
        selected: Option<&str>,
        selected_stash: Option<&str>,
        rows: std::ops::Range<usize>,
        interaction: &mut GraphInteraction,
    ) -> GraphResponse {
        let lane_width = interaction.lane_width();
        let ai_available = interaction.ai_available;
        let graph_width =
            (layout.lane_count.max(1) as f32 * lane_width + GRAPH_PADDING).max(GRAPH_PADDING);
        let ref_width = ref_column_width(ui.ctx(), layout);
        let by_id: HashMap<&str, &Commit> = commits
            .iter()
            .map(|commit| (commit.id.as_str(), commit))
            .collect();
        let mut result = GraphResponse::default();
        let palette = theme::active_palette(ui);

        let zoom_delta = ui.ctx().input(|input| input.zoom_delta());
        if (zoom_delta - 1.0).abs() > 0.001 && ui.rect_contains_pointer(ui.max_rect()) {
            interaction.zoom_by(zoom_delta);
        }

        ui.spacing_mut().item_spacing.y = 0.0;
        let row_start = rows.start;
        let row_end = rows.end;
        let mut base_rect: Option<Rect> = None;
        for index in rows {
            let Some(row) = layout.rows.get(index) else {
                continue;
            };
            let commit = by_id.get(row.commit_id.as_str()).copied();

            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
            if base_rect.is_none() {
                base_rect = Some(rect);
            }
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            match row.kind {
                GraphNodeKind::Commit => {
                    if let Some(commit) = commit {
                        let short: String = commit.id.chars().take(8).collect();
                        let label = format!("Commit {short} {}", commit.summary);
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone())
                        });
                    }
                }
                GraphNodeKind::Stash => {
                    let label = format!("Stash {}", row.label);
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone())
                    });
                }
                GraphNodeKind::Operation => {
                    let label = format!("Operation {}", row.label);
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone())
                    });
                }
                GraphNodeKind::Conflict | GraphNodeKind::PendingChanges => {}
            }
            if response.dragged() {
                interaction.pan_by(response.drag_delta().x);
            }

            let is_selected = match row.kind {
                GraphNodeKind::Commit => {
                    commit.is_some_and(|commit| selected == Some(commit.id.as_str()))
                }
                GraphNodeKind::Stash => selected_stash
                    .is_some_and(|selector| row.commit_id.strip_prefix("stash:") == Some(selector)),
                GraphNodeKind::Operation => false,
                GraphNodeKind::Conflict | GraphNodeKind::PendingChanges => {
                    selected == Some(row.commit_id.as_str())
                }
            };
            if is_selected {
                let selected_rect = rect.shrink2(vec2(4.0, 1.0));
                ui.painter()
                    .rect_filled(selected_rect, 5.0, palette.accent_faint());
            } else if response.hovered() {
                ui.painter()
                    .rect_filled(rect.shrink2(vec2(4.0, 1.0)), 5.0, palette.hover);
            }

            match row.kind {
                GraphNodeKind::Commit => {
                    if let Some(commit) = commit {
                        let chips = paint_commit_row(ui, rect, row, commit, ref_width, graph_width);
                        for chip in &chips {
                            let sense = if chip.reference.is_some() {
                                Sense::click()
                            } else {
                                Sense::hover()
                            };
                            let chip_response = ui.interact(
                                chip.rect,
                                ui.scope_id().with(("ref-chip", index, &chip.reference)),
                                sense,
                            );
                            if let Some(reference) = &chip.reference {
                                let label = icons::ref_chip_label(reference).to_owned();
                                chip_response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        true,
                                        label.clone(),
                                    )
                                });
                            } else if !chip.hidden.is_empty() {
                                let label = format!("+{}", chip.hidden.len());
                                chip_response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        true,
                                        label.clone(),
                                    )
                                });
                            }
                            if let Some(reference) = &chip.reference {
                                let icon = icons::ref_icon(reference);
                                let label = icons::ref_label(reference);
                                if chip_response.double_clicked() {
                                    match icon {
                                        Some(icons::RefIcon::Local) => {
                                            result.action =
                                                Some(GraphAction::Checkout(label.to_owned()));
                                        }
                                        Some(icons::RefIcon::Remote) => {
                                            if let Some((remote, branch)) = label.split_once('/')
                                                && branch != "HEAD"
                                            {
                                                result.action =
                                                    Some(GraphAction::CheckoutRemoteBranch {
                                                        remote: remote.to_owned(),
                                                        branch: branch.to_owned(),
                                                    });
                                            }
                                        }
                                        _ => {}
                                    }
                                } else if chip_response.clicked() {
                                    if icon == Some(icons::RefIcon::Remote) {
                                        if let Some((remote, branch)) = label.split_once('/')
                                            && branch != "HEAD"
                                        {
                                            result.action = Some(GraphAction::SyncRemoteBranch {
                                                remote: remote.to_owned(),
                                                branch: branch.to_owned(),
                                            });
                                        } else {
                                            result.ref_clicked = Some(reference.clone());
                                        }
                                    } else {
                                        result.ref_clicked = Some(reference.clone());
                                    }
                                }
                                let mut chip_action = None;
                                match icons::ref_icon(reference) {
                                    Some(icons::RefIcon::Tag) => {
                                        theme::context_menu(&chip_response, |ui| {
                                            menu_tag(
                                                ui,
                                                icons::ref_label(reference),
                                                &commit.id,
                                                &mut chip_action,
                                            );
                                        });
                                    }
                                    Some(icons::RefIcon::Local) => {
                                        theme::context_menu(&chip_response, |ui| {
                                            menu_branch(
                                                ui,
                                                reference,
                                                &commit.id,
                                                false,
                                                &mut chip_action,
                                            );
                                        });
                                    }
                                    Some(icons::RefIcon::Remote) => {
                                        theme::context_menu(&chip_response, |ui| {
                                            menu_branch(
                                                ui,
                                                reference,
                                                &commit.id,
                                                true,
                                                &mut chip_action,
                                            );
                                        });
                                    }
                                    Some(icons::RefIcon::Stash) | None => {
                                        theme::context_menu(&chip_response, |ui| {
                                            menu_commit(ui, commit, &mut chip_action, ai_available);
                                        });
                                    }
                                }
                                if chip_action.is_some() {
                                    result.action = chip_action;
                                }
                            } else if !chip.hidden.is_empty() {
                                let menu_id = ui.scope_id().with(("ref-overflow-menu", index));
                                let target_id = menu_id.with("target");
                                let hover_id = ui.scope_id().with(("ref-overflow-hover", index));
                                let anchor_id = hover_id.with("anchor");
                                let pointer = ui.ctx().pointer_hover_pos();
                                let popup_rect =
                                    ui.ctx().memory(|memory| memory.area_rect(hover_id));
                                let pointer_over_popup = pointer.is_some_and(|pointer| {
                                    popup_rect.is_some_and(|rect| rect.contains(pointer))
                                });
                                let hover_open = chip_response.hovered() || pointer_over_popup;
                                if chip_response.hovered()
                                    && let Some(pointer) = pointer
                                {
                                    ui.ctx()
                                        .data_mut(|data| data.insert_temp(anchor_id, pointer));
                                }
                                let anchor = ui
                                    .ctx()
                                    .data(|data| data.get_temp::<Pos2>(anchor_id))
                                    .or(pointer);
                                let mut interaction = HiddenRefsInteraction::default();
                                if hover_open && let Some(anchor) = anchor {
                                    let response = egui::Popup::from_response(&chip_response)
                                        .id(hover_id)
                                        .kind(egui::PopupKind::Tooltip)
                                        .open(true)
                                        .at_position(anchor)
                                        .gap(12.0)
                                        .width(ui.spacing().tooltip_width)
                                        .show(|ui| {
                                            interaction = hidden_refs_hover(
                                                ui,
                                                &chip.hidden,
                                                lane_color(row.lane),
                                            );
                                        });
                                    if response.is_none() {
                                        ui.ctx().data_mut(|data| data.remove::<Pos2>(anchor_id));
                                    }
                                }
                                if interaction.clicked.is_some() {
                                    result.ref_clicked = interaction.clicked;
                                }
                                let opening = interaction.menu.is_some();
                                if let Some(reference) = interaction.menu {
                                    ui.ctx().data_mut(|data| {
                                        data.insert_temp(target_id, reference);
                                    });
                                }
                                if let Some(reference) =
                                    ui.ctx().data(|data| data.get_temp::<String>(target_id))
                                {
                                    let mut overflow_action = None;
                                    let shown = egui::Popup::from_response(&chip_response)
                                        .id(menu_id)
                                        .kind(egui::PopupKind::Menu)
                                        .open_memory(
                                            opening.then_some(egui::SetOpenCommand::Bool(true)),
                                        )
                                        .at_pointer_fixed()
                                        .style(theme::menu_style)
                                        .show(|ui| {
                                            ui.set_min_width(theme::MENU_WIDTH);
                                            hidden_ref_menu(
                                                ui,
                                                &reference,
                                                commit,
                                                &mut overflow_action,
                                                ai_available,
                                            );
                                        })
                                        .is_some();
                                    if !shown {
                                        ui.ctx().data_mut(|data| {
                                            data.remove::<String>(target_id);
                                        });
                                    }
                                    if overflow_action.is_some() {
                                        result.action = overflow_action;
                                    }
                                }
                            }
                        }
                        if response.clicked()
                            && let Some(pointer) =
                                ui.ctx().input(|input| input.pointer.interact_pos())
                            && let Some(name) = chips
                                .iter()
                                .find(|chip| chip.rect.contains(pointer))
                                .and_then(|chip| chip.reference.as_ref())
                        {
                            result.ref_clicked = Some(name.clone());
                        } else if response.clicked() {
                            result.selected_commit = Some(commit.id.clone());
                        }
                        let mut menu_action = None;
                        theme::context_menu(&response, |ui| {
                            menu_commit(ui, commit, &mut menu_action, ai_available);
                        });
                        if menu_action.is_some() {
                            result.action = menu_action;
                        }
                        let pointer_over_chip = ui
                            .ctx()
                            .input(|input| input.pointer.hover_pos())
                            .is_some_and(|pointer| {
                                chips.iter().any(|chip| chip.rect.contains(pointer))
                            });
                        if !pointer_over_chip {
                            response.on_hover_text_at_pointer(format!(
                                "{} <{}>\n{}",
                                commit.author_name, commit.author_email, commit.summary
                            ));
                        }
                    }
                }
                GraphNodeKind::Conflict => {
                    paint_conflict_row(ui, rect, row, ref_width, graph_width);
                    let label = row.label.clone();
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone())
                    });
                    if response.clicked() {
                        result.action = Some(GraphAction::OpenConflicts);
                    }
                    response.on_hover_text_at_pointer("Resolve merge conflicts");
                }
                GraphNodeKind::PendingChanges => {
                    paint_pending_changes_row(ui, rect, row, ref_width, graph_width, is_selected);
                    let label = row.label.clone();
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone())
                    });
                    if response.clicked() {
                        result.action = Some(GraphAction::OpenPendingChanges);
                    }
                    response.on_hover_text_at_pointer("Review pending changes");
                }
                GraphNodeKind::Operation => {
                    paint_pseudo_row(ui, rect, row, ref_width, graph_width, palette.warning);
                    let mut menu_action = None;
                    theme::context_menu(&response, |ui| {
                        theme::menu_title(ui, format!("Operation {}", row.label));
                        if ui.button("Continue operation").clicked() {
                            menu_action = Some(GraphAction::ContinueOperation);
                            ui.close();
                        }
                        if ui.button("Skip operation").clicked() {
                            menu_action = Some(GraphAction::SkipOperation);
                            ui.close();
                        }
                        if ui.button("Abort operation").clicked() {
                            menu_action = Some(GraphAction::AbortOperation);
                            ui.close();
                        }
                    });
                    if menu_action.is_some() {
                        result.action = menu_action;
                    }
                }
                GraphNodeKind::Stash => {
                    paint_stash_row(ui, rect, row, ref_width, graph_width);
                    if response.clicked() {
                        result.stash_clicked = row
                            .commit_id
                            .strip_prefix("stash:")
                            .map(str::to_owned)
                            .or_else(|| Some(row.label.clone()));
                    }
                    if let Some(selector) = row.commit_id.strip_prefix("stash:") {
                        let mut menu_action = None;
                        theme::context_menu(&response, |ui| {
                            menu_stash(ui, selector, &mut menu_action);
                        });
                        if menu_action.is_some() {
                            result.action = menu_action;
                        }
                    }
                }
            }
        }

        if let Some(base) = base_rect {
            let graph_left = base.left() + ref_width;
            let clip = Rect::from_min_max(
                pos2(graph_left, ui.clip_rect().top()),
                pos2(graph_left + graph_width, ui.clip_rect().bottom()),
            )
            .intersect(ui.clip_rect());
            let painter = ui.painter().with_clip_rect(clip);
            let draw_start = row_start.saturating_sub(1);
            let draw_end = (row_end + 1).min(layout.rows.len());
            for index in draw_start..draw_end {
                let Some(row) = layout.rows.get(index) else {
                    continue;
                };
                if row.kind == GraphNodeKind::Operation {
                    continue;
                }
                let top = base.top() + (index as f32 - row_start as f32) * ROW_HEIGHT;
                let rect =
                    Rect::from_min_size(pos2(graph_left, top), vec2(graph_width, base.height()));
                let prev_row = index.checked_sub(1).and_then(|prev| layout.rows.get(prev));
                let has_next = index + 1 < layout.rows.len();
                draw_graph_row(
                    &painter,
                    rect,
                    row,
                    prev_row,
                    has_next,
                    lane_width,
                    interaction.pan_x,
                );
            }
        }

        result
    }
}

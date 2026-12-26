use super::*;

pub(super) struct SavedSessionColumns {
    kind: f32,
    session: f32,
    title: f32,
    state: f32,
    detail: f32,
    comments: f32,
    steps: f32,
    time: f32,
    updated: f32,
    actions: f32,
}

impl SavedSessionColumns {
    fn for_width(width: f32) -> Self {
        let spacing = TABLE_SPACING * 9.0;
        let fixed = [74.0, 110.0, 64.0, 92.0, 80.0, 64.0, 80.0, 132.0, 132.0];
        let fixed_width: f32 = fixed.iter().sum();
        let title_min = 80.0;
        let available = width.max(0.0);
        let scale = ((available - spacing - title_min) / fixed_width).clamp(0.0, 1.0);
        let title = (available - spacing - fixed_width * scale).max(0.0);
        Self {
            kind: fixed[0] * scale,
            session: fixed[1] * scale,
            title,
            state: fixed[2] * scale,
            detail: fixed[3] * scale,
            comments: fixed[4] * scale,
            steps: fixed[5] * scale,
            time: fixed[6] * scale,
            updated: fixed[7] * scale,
            actions: fixed[8] * scale,
        }
    }
}

pub(crate) fn table_row(
    ui: &mut egui::Ui,
    height: f32,
    striped: bool,
    selected: bool,
    sense: egui::Sense,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), sense);
    let fill = if selected {
        Some(ui.visuals().selection.bg_fill)
    } else if sense.senses_click() && response.hovered() {
        Some(ui.visuals().widgets.hovered.weak_bg_fill)
    } else if striped {
        Some(ui.visuals().grid_stripe_fill())
    } else {
        None
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, 2.0, fill);
    }
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row.spacing_mut().item_spacing.x = TABLE_SPACING;
    add_contents(&mut row);
    response
}

pub(crate) fn table_cell(
    row: &mut egui::Ui,
    width: f32,
    height: f32,
    text: egui::RichText,
) -> egui::Response {
    table_cell_aligned(row, width, height, text, egui::Align::LEFT)
}

pub(crate) fn table_cell_right(
    row: &mut egui::Ui,
    width: f32,
    height: f32,
    text: egui::RichText,
) -> egui::Response {
    table_cell_aligned(row, width, height, text, egui::Align::RIGHT)
}

pub(crate) fn table_cell_with_tooltip(
    row: &mut egui::Ui,
    width: f32,
    height: f32,
    text: egui::RichText,
    tooltip: impl Into<egui::WidgetText>,
) -> egui::Response {
    table_cell_aligned_with_tooltip(row, width, height, text, egui::Align::LEFT, tooltip)
}

pub(crate) fn table_cell_right_with_tooltip(
    row: &mut egui::Ui,
    width: f32,
    height: f32,
    text: egui::RichText,
    tooltip: impl Into<egui::WidgetText>,
) -> egui::Response {
    table_cell_aligned_with_tooltip(row, width, height, text, egui::Align::RIGHT, tooltip)
}

fn table_cell_aligned_with_tooltip(
    row: &mut egui::Ui,
    width: f32,
    height: f32,
    text: egui::RichText,
    align: egui::Align,
    tooltip: impl Into<egui::WidgetText>,
) -> egui::Response {
    let layout = match align {
        egui::Align::RIGHT => egui::Layout::right_to_left(egui::Align::Center),
        _ => egui::Layout::left_to_right(egui::Align::Center),
    };
    row.allocate_ui_with_layout(egui::vec2(width, height), layout, |ui| {
        ui.set_min_size(egui::vec2(width, height));
        ui.add(
            egui::Label::new(text)
                .truncate()
                .halign(align)
                .selectable(false)
                .show_tooltip_when_elided(false),
        )
        .on_hover_text_at_pointer(tooltip)
    })
    .inner
}

pub(super) fn table_cell_aligned(
    row: &mut egui::Ui,
    width: f32,
    height: f32,
    text: egui::RichText,
    align: egui::Align,
) -> egui::Response {
    let layout = match align {
        egui::Align::RIGHT => egui::Layout::right_to_left(egui::Align::Center),
        _ => egui::Layout::left_to_right(egui::Align::Center),
    };
    row.allocate_ui_with_layout(egui::vec2(width, height), layout, |ui| {
        ui.set_min_size(egui::vec2(width, height));
        ui.add(
            egui::Label::new(text)
                .truncate()
                .halign(align)
                .selectable(false),
        )
    })
    .inner
}

pub(super) fn paint_avatar(painter: &egui::Painter, center: egui::Pos2, name: &str) {
    let color = crate::icons::avatar_color(name);
    painter.circle_filled(center, 8.5, color.gamma_multiply(0.85));
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        crate::icons::initials(name),
        egui::FontId::proportional(8.5),
        egui::Color32::from_rgb(16, 18, 22),
    );
}

pub(super) fn author_icon(ui: &mut egui::Ui, name: &str) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    let (rect, response) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
    paint_avatar(ui.painter(), rect.center(), name);
    response.on_hover_text(name);
    ui.add_space(4.0);
}

pub(super) fn author_cell(
    row: &mut egui::Ui,
    width: f32,
    height: f32,
    name: &str,
) -> egui::Response {
    let (rect, response) = row.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let center = egui::pos2(rect.left() + 9.0, rect.center().y);
    paint_avatar(row.painter(), center, name);
    response
}

pub(crate) fn table_actions(
    row: &mut egui::Ui,
    width: f32,
    height: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    row.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(width, height));
            add_contents(ui);
        },
    );
}

pub(super) fn saved_sessions_header(ui: &mut egui::Ui, columns: &SavedSessionColumns, height: f32) {
    let _ = table_row(ui, height, false, false, egui::Sense::hover(), |row| {
        for (label, width) in [
            ("Type", columns.kind),
            ("Session", columns.session),
            ("Title", columns.title),
            ("State", columns.state),
            ("Review / Agent", columns.detail),
            ("Comments", columns.comments),
            ("Steps", columns.steps),
            ("Time", columns.time),
            ("Updated", columns.updated),
        ] {
            table_cell(row, width, height, egui::RichText::new(label).strong());
        }
        table_actions(row, columns.actions, height, |_| {});
    });
}

#[derive(Debug, Clone)]
enum SavedRowRequest {
    Open(SessionSummary),
    Delete(SessionSummary),
}

pub(super) const SAVED_SESSIONS_DEFAULT_SIZE: egui::Vec2 = egui::vec2(1000.0, 560.0);
pub(super) const SAVED_SESSIONS_MIN_SIZE: egui::Vec2 = egui::vec2(640.0, 320.0);

pub(super) fn show_saved_sessions_dialog(
    ctx: &egui::Context,
    state: &mut AgentWindowState,
    response: &mut AgentWindowResponse,
) {
    let mut close = false;
    let mut open_requested = None;
    let mut delete_requested = None;
    let mut repo_popup = None;
    let (window, meta) = crate::dialogs::begin_modal_window(
        ctx,
        "saved-sessions-dialog",
        state.save_dialog_id(),
        SAVED_SESSIONS_DEFAULT_SIZE,
        SAVED_SESSIONS_MIN_SIZE,
        true,
        &mut state.maximize,
        &mut state.save_just_opened,
        &mut state.save_opened_frame,
    );
    let window = window.show(ctx, |ui| {
        if meta.maximized {
            let size = ui.available_size();
            ui.set_min_size(size);
        }
        let margin = ui.style().spacing.window_margin.top as f32;
        let subtitle = format!("{} saved session(s)", state.saved_sessions.len());
        let header = crate::dialogs::header_in_rect(
            ui,
            state.kind.saved_sessions_title(),
            &subtitle,
            margin,
        );
        close = header.close;
        state.maximize.set_title_rect(header.title_rect);
        ui.horizontal(|ui| {
            ui.label("Repository");
            let repos = state.open_repo_entries();
            let selected_text = state
                .saved_repo
                .and_then(|id| {
                    repos
                        .iter()
                        .find(|(repo, _)| *repo == id)
                        .map(|(_, name)| name.clone())
                })
                .or_else(|| state.saved_repo.map(|id| format!("repo {}", id.0)))
                .unwrap_or_else(|| "Select a repository".to_owned());
            let selected_label = selected_text.clone();
            let combo_salt = (
                "agent-saved-sessions-repo",
                state.kind.id_prefix(),
                state.saved_generation,
            );
            let combo = egui::ComboBox::from_id_salt(combo_salt)
                .selected_text(selected_text)
                .width(220.0)
                .show_ui(ui, |ui| {
                    for (repo, name) in &repos {
                        let selected = state.saved_repo == Some(*repo);
                        if ui.selectable_label(selected, name).clicked() && !selected {
                            state.saved_repo = Some(*repo);
                            state.saved_sessions.clear();
                            state.pending_delete = None;
                            response.refresh_sessions = true;
                            response.sessions_repo = Some(*repo);
                        }
                    }
                });
            let button_id = ui.make_persistent_id(combo_salt);
            repo_popup = Some(button_id.with("popup"));
            combo.response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::ComboBox, true, selected_label.clone())
            });
            if ui.button("Refresh").clicked() {
                response.refresh_sessions = true;
                response.sessions_repo = state.saved_repo;
            }
            if !state.saved_status.is_empty() {
                crate::widgets::controls::status_message(ui, &state.saved_status);
            }
        });
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            crate::dialogs::footer_bar(ui, "", |ui| {
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
            ui.add_space(8.0);
            let size = ui.available_size();
            ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_min_size(size);
                if state.saved_sessions.is_empty() {
                    ui.weak("No saved sessions.");
                } else {
                    let table_height = ui.available_height();
                    egui::ScrollArea::both()
                        .id_salt("agent-saved-sessions-scroll")
                        .max_height(table_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let columns = SavedSessionColumns::for_width(ui.available_width());
                            let row_height = ui.spacing().interact_size.y.max(28.0);
                            saved_sessions_header(ui, &columns, row_height);
                            for (index, session) in state.saved_sessions.iter().enumerate() {
                                let _ = table_row(
                                    ui,
                                    row_height,
                                    index % 2 == 1,
                                    false,
                                    egui::Sense::hover(),
                                    |row| {
                                        type_cell(row, columns.kind, row_height, session.kind);
                                        table_cell_with_tooltip(
                                            row,
                                            columns.session,
                                            row_height,
                                            egui::RichText::new(session.id.as_str()).monospace(),
                                            session.id.as_str(),
                                        );
                                        table_cell_with_tooltip(
                                            row,
                                            columns.title,
                                            row_height,
                                            egui::RichText::new(&session.title),
                                            session.title.as_str(),
                                        );
                                        table_cell(
                                            row,
                                            columns.state,
                                            row_height,
                                            egui::RichText::new(format!("{:?}", session.state)),
                                        );
                                        table_cell(
                                            row,
                                            columns.detail,
                                            row_height,
                                            egui::RichText::new(detail_label(session)),
                                        );
                                        table_cell(
                                            row,
                                            columns.comments,
                                            row_height,
                                            egui::RichText::new(comment_label(session)),
                                        );
                                        table_cell(
                                            row,
                                            columns.steps,
                                            row_height,
                                            egui::RichText::new(step_label(session)),
                                        );
                                        table_cell(
                                            row,
                                            columns.time,
                                            row_height,
                                            egui::RichText::new(time_label(session)),
                                        );
                                        table_cell(
                                            row,
                                            columns.updated,
                                            row_height,
                                            egui::RichText::new(format_timestamp(
                                                session.updated_at,
                                            )),
                                        );
                                        table_actions(row, columns.actions, row_height, |ui| {
                                            if ui.button("Open").clicked() {
                                                open_requested =
                                                    Some(SavedRowRequest::Open(session.clone()));
                                            }
                                            if ui.button("Delete").clicked() {
                                                delete_requested =
                                                    Some(SavedRowRequest::Delete(session.clone()));
                                            }
                                        });
                                    },
                                );
                            }
                        });
                }
            });
        });
    });
    if crate::dialogs::finish_modal_window(
        ctx,
        &meta,
        &mut state.maximize,
        window.as_ref().map(|window| window.response.rect),
        close,
    ) {
        state.saved_open = false;
        if let Some(popup) = repo_popup {
            egui::Popup::close_id(ctx, popup);
        }
    }
    if let Some(SavedRowRequest::Open(session)) = open_requested {
        match session.kind {
            SessionKind::Reviewer => {
                response.open_saved_session = Some(session);
            }
            SessionKind::Coder => {
                if let Some(repo) = state.saved_repo
                    && let Some(job) = session.coder.clone()
                {
                    state.add_coder_session(repo, Some(job));
                    response.changed = true;
                    response.open_saved_session = Some(session);
                }
            }
            SessionKind::Auditor => {
                response.open_saved_session = Some(session);
            }
        }
        state.saved_open = false;
        if let Some(popup) = repo_popup {
            egui::Popup::close_id(ctx, popup);
        }
    }
    if let Some(SavedRowRequest::Delete(session)) = delete_requested {
        state.pending_delete = Some(session.id.clone());
        response.delete_saved_session = Some(session);
    }
}

fn type_cell(row: &mut egui::Ui, width: f32, height: f32, kind: SessionKind) {
    let (label, color, bullet) = match kind {
        SessionKind::Reviewer => ("Reviewer", theme::active_palette(row).accent, "●"),
        SessionKind::Coder => ("Coder", theme::SUCCESS, "◆"),
        SessionKind::Auditor => ("Auditor", egui::Color32::from_rgb(245, 166, 35), "▲"),
    };
    table_cell(
        row,
        width,
        height,
        egui::RichText::new(format!("{bullet} {label}")).color(color),
    );
}

fn detail_label(session: &SessionSummary) -> String {
    match session.kind {
        SessionKind::Reviewer => session.review.as_ref().map_or_else(
            || "—".to_owned(),
            |review| {
                if review.iid > 0 {
                    format!("#{}", review.iid)
                } else if let Some(commit) = &review.commit {
                    commit.clone()
                } else if let Some(compare) = &review.compare {
                    compare.clone()
                } else {
                    "—".to_owned()
                }
            },
        ),
        SessionKind::Coder => session
            .coder
            .as_ref()
            .map_or_else(|| "—".to_owned(), |job| format!("{:?}", job.mode)),
        SessionKind::Auditor => session
            .auditor
            .as_ref()
            .map_or_else(|| "—".to_owned(), |job| job.scope.summary()),
    }
}

/// Reviewer runs report comments; coder runs never do, so their Comments cell
/// stays empty instead of borrowing the review count or showing a step count
/// under a comment heading.
fn comment_label(session: &SessionSummary) -> String {
    match session.kind {
        SessionKind::Reviewer => session
            .review
            .as_ref()
            .map_or_else(|| "—".to_owned(), |review| review.comment_count.to_string()),
        SessionKind::Coder => "—".to_owned(),
        SessionKind::Auditor => session
            .auditor
            .as_ref()
            .map_or_else(|| "—".to_owned(), |job| job.findings.len().to_string()),
    }
}

/// Coder runs report model steps; a review has batches/steps too, but the
/// saved list reserves this cell for the coding-agent harness so the two
/// session kinds never share a misleading count.
fn step_label(session: &SessionSummary) -> String {
    match session.kind {
        SessionKind::Reviewer => "—".to_owned(),
        SessionKind::Coder => session
            .coder
            .as_ref()
            .map_or_else(|| "—".to_owned(), |job| job.prompt_count.to_string()),
        SessionKind::Auditor => session
            .auditor
            .as_ref()
            .map_or_else(|| "—".to_owned(), |job| job.prompts.len().to_string()),
    }
}

fn time_label(session: &SessionSummary) -> String {
    match session.kind {
        SessionKind::Reviewer => session
            .review
            .as_ref()
            .and_then(|review| {
                let time = format_duration_ms(review.llm_duration_ms);
                (!time.is_empty()).then_some(time)
            })
            .unwrap_or_else(|| "—".to_owned()),
        SessionKind::Coder => session
            .coder
            .as_ref()
            .and_then(|job| {
                let time = format_duration_ms(job.llm_duration_ms);
                (!time.is_empty()).then_some(time)
            })
            .unwrap_or_else(|| "—".to_owned()),
        SessionKind::Auditor => session
            .auditor
            .as_ref()
            .and_then(|job| {
                let time = format_duration_ms(job.llm_duration_ms);
                (!time.is_empty()).then_some(time)
            })
            .unwrap_or_else(|| "—".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coder_session(prompt_count: u32) -> SessionSummary {
        serde_json::from_value(serde_json::json!({
            "id": "agent-1",
            "kind": "agent",
            "title": "Fix the flaky test",
            "state": "done",
            "updatedAt": 1,
            "agent": {
                "id": "agent-1",
                "mode": "build",
                "state": { "done": { "summary": "fixed", "commits": [] } },
                "resumable": false,
                "promptCount": prompt_count,
                "diffBytes": 0,
                "diffPreview": ""
            }
        }))
        .expect("agent summary")
    }

    fn reviewer_session(comment_count: u32) -> SessionSummary {
        serde_json::from_value(serde_json::json!({
            "id": "rev-1",
            "kind": "review",
            "title": "A review",
            "state": "done",
            "updatedAt": 1,
            "review": {
                "id": "rev-1",
                "iid": 7,
                "title": "A review",
                "state": "done",
                "updatedAt": 1,
                "providerId": null,
                "commentCount": comment_count,
                "batchIndex": 1,
                "batchTotal": 1,
                "llmDurationMs": 0,
                "forge": "gitlab",
                "commit": null,
                "compare": null
            }
        }))
        .expect("review summary")
    }

    #[test]
    fn coder_rows_show_steps_but_no_comments() {
        let session = coder_session(4);
        assert_eq!(comment_label(&session), "—");
        assert_eq!(step_label(&session), "4");
    }

    #[test]
    fn reviewer_rows_show_comments_but_no_steps() {
        let session = reviewer_session(3);
        assert_eq!(comment_label(&session), "3");
        assert_eq!(step_label(&session), "—");
    }
}

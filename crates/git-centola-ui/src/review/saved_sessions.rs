use super::*;

pub(super) struct SavedSessionColumns {
    session: f32,
    mr: f32,
    title: f32,
    state: f32,
    comments: f32,
    time: f32,
    updated: f32,
    actions: f32,
}

impl SavedSessionColumns {
    fn for_width(width: f32) -> Self {
        let spacing = TABLE_SPACING * 7.0;
        let fixed = [120.0, 44.0, 64.0, 72.0, 80.0, 132.0, 132.0];
        let fixed_width: f32 = fixed.iter().sum();
        let title_min = 80.0;
        let available = width.max(0.0);
        let scale = ((available - spacing - title_min) / fixed_width).clamp(0.0, 1.0);
        let title = (available - spacing - fixed_width * scale).max(0.0);
        Self {
            session: fixed[0] * scale,
            mr: fixed[1] * scale,
            title,
            state: fixed[2] * scale,
            comments: fixed[3] * scale,
            time: fixed[4] * scale,
            updated: fixed[5] * scale,
            actions: fixed[6] * scale,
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
            ("Session", columns.session),
            ("MR", columns.mr),
            ("Title", columns.title),
            ("State", columns.state),
            ("Comments", columns.comments),
            ("Time", columns.time),
            ("Updated", columns.updated),
        ] {
            table_cell(row, width, height, egui::RichText::new(label).strong());
        }
        table_actions(row, columns.actions, height, |_| {});
    });
}

pub(super) fn show_saved_sessions_dialog(
    ctx: &egui::Context,
    state: &mut AgentWindowState,
    response: &mut AgentWindowResponse,
) {
    let mut close = false;
    let mut open_requested = None;
    let mut open_agent_requested = None;
    let mut delete_requested = None;
    let mut repo_popup = None;
    let content = ctx.content_rect();
    let width = (content.width() - 96.0).clamp(760.0, 1100.0);
    let table_height = (content.height() - 260.0).clamp(140.0, 460.0);
    let modal = crate::dialogs::show_modal(ctx, egui::Id::unique("agent-saved-sessions"), |ui| {
        ui.set_width(width);
        let subtitle = match state.saved_tab {
            SavedSessionTab::Review => format!("{} saved session(s)", state.saved_sessions.len()),
            SavedSessionTab::Agent => {
                format!("{} agent session(s)", state.saved_agent_sessions.len())
            }
        };
        close = crate::dialogs::header(ui, "Saved sessions", &subtitle);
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
            let combo_salt = ("agent-saved-sessions-repo", state.saved_generation);
            let combo = egui::ComboBox::from_id_salt(combo_salt)
                .selected_text(selected_text)
                .width(220.0)
                .show_ui(ui, |ui| {
                    for (repo, name) in &repos {
                        let selected = state.saved_repo == Some(*repo);
                        if ui.selectable_label(selected, name).clicked() && !selected {
                            state.saved_repo = Some(*repo);
                            state.saved_sessions.clear();
                            state.saved_agent_sessions.clear();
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
                ui.weak(egui::RichText::new(&state.saved_status).size(theme::STATUS_FONT_SIZE));
            }
        });
        ui.horizontal(|ui| {
            ui.selectable_value(
                &mut state.saved_tab,
                SavedSessionTab::Review,
                "Review sessions",
            );
            ui.selectable_value(
                &mut state.saved_tab,
                SavedSessionTab::Agent,
                "Agent sessions",
            );
        });
        ui.add_space(4.0);
        let body_top = ui.cursor().top();
        match state.saved_tab {
            SavedSessionTab::Review => {
                if state.saved_sessions.is_empty() {
                    ui.weak("No saved sessions.");
                } else {
                    egui::ScrollArea::both()
                        .id_salt("agent-saved-sessions-scroll")
                        .max_height(table_height)
                        .auto_shrink([false, true])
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
                                        table_cell(
                                            row,
                                            columns.session,
                                            row_height,
                                            egui::RichText::new(session.id.as_str()).monospace(),
                                        )
                                        .on_hover_text(&session.id);
                                        let mr = if session.iid == 0 {
                                            String::new()
                                        } else {
                                            format!("#{}", session.iid)
                                        };
                                        table_cell(
                                            row,
                                            columns.mr,
                                            row_height,
                                            egui::RichText::new(mr),
                                        );
                                        table_cell(
                                            row,
                                            columns.title,
                                            row_height,
                                            egui::RichText::new(session.title.as_str()),
                                        )
                                        .on_hover_text(&session.title);
                                        table_cell(
                                            row,
                                            columns.state,
                                            row_height,
                                            egui::RichText::new(format!("{:?}", session.state)),
                                        );
                                        table_cell(
                                            row,
                                            columns.comments,
                                            row_height,
                                            egui::RichText::new(session.comment_count.to_string()),
                                        );
                                        let time = match format_duration_ms(session.llm_duration_ms)
                                        {
                                            time if time.is_empty() => "—".to_owned(),
                                            time => time,
                                        };
                                        table_cell(
                                            row,
                                            columns.time,
                                            row_height,
                                            egui::RichText::new(time),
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
                                                open_requested = Some(session.id.clone());
                                            }
                                            if ui.button("Delete").clicked() {
                                                delete_requested = Some(session.id.clone());
                                            }
                                        });
                                    },
                                );
                            }
                        });
                }
            }
            SavedSessionTab::Agent => {
                if state.saved_agent_sessions.is_empty() {
                    ui.weak("No saved agent sessions.");
                } else {
                    egui::ScrollArea::both()
                        .id_salt("agent-saved-agent-sessions-scroll")
                        .max_height(table_height)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            egui::Grid::new("agent-saved-agent-sessions-grid")
                                .striped(true)
                                .num_columns(6)
                                .show(ui, |ui| {
                                    ui.strong("Session");
                                    ui.strong("Mode");
                                    ui.strong("State");
                                    ui.strong("Steps");
                                    ui.strong("Summary");
                                    ui.strong("");
                                    ui.end_row();
                                    for job in &state.saved_agent_sessions {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&job.id).monospace(),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&job.id);
                                        ui.label(format!("{:?}", job.mode));
                                        ui.label(job.state.as_wire());
                                        ui.label(job.prompt_count.to_string());
                                        ui.add(
                                            egui::Label::new(job.summary.as_deref().unwrap_or("—"))
                                                .truncate(),
                                        );
                                        if ui.button("Open").clicked() {
                                            open_agent_requested = Some(job.id.clone());
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                }
            }
        }
        let body_height = ui.cursor().top() - body_top;
        if body_height < table_height {
            ui.add_space(table_height - body_height);
        }
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Close").clicked() {
                close = true;
            }
        });
    });
    if close || modal.should_close() {
        state.saved_open = false;
        if let Some(popup) = repo_popup {
            egui::Popup::close_id(ctx, popup);
        }
    }
    if let Some(id) = open_requested {
        response.sessions_repo = state.saved_repo;
        response.load_session = Some(id);
        state.saved_open = false;
        if let Some(popup) = repo_popup {
            egui::Popup::close_id(ctx, popup);
        }
    }
    if let Some(id) = open_agent_requested
        && let Some(repo) = state.saved_repo
        && let Some(job) = state
            .saved_agent_sessions
            .iter()
            .find(|job| job.id == id)
            .cloned()
    {
        state.add_agent_session(repo, Some(job));
        state.saved_open = false;
        response.changed = true;
        if let Some(popup) = repo_popup {
            egui::Popup::close_id(ctx, popup);
        }
    }
    if let Some(id) = delete_requested {
        response.sessions_repo = state.saved_repo;
        response.delete_session = Some(id.clone());
        state.pending_delete = Some(id);
    }
}

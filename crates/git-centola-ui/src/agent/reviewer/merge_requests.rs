use super::super::*;
use super::*;

pub(crate) struct MergeRequestColumns {
    mr: f32,
    title: f32,
    author: f32,
    state: f32,
    approvals: f32,
    review: Option<f32>,
}

impl MergeRequestColumns {
    fn for_width(width: f32, show_review: bool) -> Self {
        let columns = if show_review { 5.0 } else { 4.0 };
        let spacing = TABLE_SPACING * columns;
        let usable = (width - spacing).max(0.0);
        let mr = 40.0_f32.min(usable * 0.12);
        let author = 48.0_f32.min(usable * 0.16);
        let state = 48.0_f32.min(usable * 0.16);
        let approvals = 56.0_f32.min(usable * 0.18);
        let review = show_review.then(|| 64.0_f32.min(usable * 0.20));
        let title = (usable - mr - author - state - approvals - review.unwrap_or(0.0)).max(0.0);
        Self {
            mr,
            title,
            author,
            state,
            approvals,
            review,
        }
    }
}

pub(crate) fn latest_merge_request_review(
    sessions: &[ReviewSession],
    iid: u64,
) -> Option<&ReviewSession> {
    sessions
        .iter()
        .filter(|session| {
            session.iid == iid && session.commit.is_none() && session.compare.is_none()
        })
        .max_by_key(|session| session.updated_at)
}

pub(crate) fn review_state_label(state: ReviewJobState) -> &'static str {
    match state {
        ReviewJobState::Running => "Running",
        ReviewJobState::Paused => "Paused",
        ReviewJobState::Done => "Done",
        ReviewJobState::Error => "Error",
        ReviewJobState::Cancelled => "Cancelled",
    }
}

pub(crate) fn review_state_color(palette: &theme::Palette, state: ReviewJobState) -> egui::Color32 {
    match state {
        ReviewJobState::Running => palette.accent,
        ReviewJobState::Paused | ReviewJobState::Cancelled => palette.text_muted,
        ReviewJobState::Done => palette.success,
        ReviewJobState::Error => palette.danger,
    }
}

pub(crate) fn approval_cell(
    request: &ReviewRequest,
    palette: &theme::Palette,
) -> (String, egui::Color32, Option<String>) {
    let count = match (request.approvals, request.approvals_required) {
        (_, required) if required > 0 => {
            format!("{}/{}", request.approvals, required)
        }
        (approvals, _) if approvals > 0 => approvals.to_string(),
        _ => String::new(),
    };
    if request.approved {
        let text = if count.is_empty() {
            "✓".to_owned()
        } else {
            format!("✓ {count}")
        };
        let hover = if request.approvals_required > 0 {
            format!(
                "Approved: {} of {} required approval(s)",
                request.approvals, request.approvals_required
            )
        } else {
            format!("Approved: {} approval(s)", request.approvals)
        };
        (text, palette.success, Some(hover))
    } else if !count.is_empty() {
        let hover = if request.approvals_required > 0 {
            format!(
                "{} of {} required approval(s)",
                request.approvals, request.approvals_required
            )
        } else {
            format!("{} approval(s)", request.approvals)
        };
        (count, palette.text_muted, Some(hover))
    } else {
        ("—".to_owned(), palette.text_faint, None)
    }
}

pub(crate) fn merge_requests_header(ui: &mut egui::Ui, columns: &MergeRequestColumns, height: f32) {
    let mut cells = vec![
        ("MR", columns.mr),
        ("Author", columns.author),
        ("Title", columns.title),
        ("State", columns.state),
    ];
    if let Some(review) = columns.review {
        cells.push(("AI review", review));
    }
    cells.push(("", columns.approvals));
    let response = table_row(ui, height, false, false, egui::Sense::hover(), |row| {
        for (label, width) in cells {
            table_cell(row, width, height, egui::RichText::new(label).strong());
        }
    });
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom(),
        egui::Stroke::new(1.0, theme::active_palette(ui).border),
    );
}

#[derive(Default)]
pub struct MergeRequestsState {
    pub requests: Vec<ReviewRequest>,
    pub sessions: Vec<ReviewSession>,
    pub selected_iid: Option<u64>,
    pub status: String,
    pub loaded: bool,
    pub loading: bool,
    pub sessions_loaded: bool,
    pub sessions_loading: bool,
    pub search: String,
}

impl MergeRequestsState {
    pub fn handle_result(&mut self, result: &CommandResult) -> bool {
        use git_centola_types::CommandResult as R;
        match result {
            R::ReviewRequests { requests } => {
                self.requests = requests.clone();
                self.loaded = true;
                self.loading = false;
                if self.selected_iid.is_none()
                    && let Some(first) = self.requests.first()
                {
                    self.selected_iid = Some(first.iid);
                }
                self.status.clear();
                true
            }
            R::ReviewSessions { sessions } => {
                self.sessions = sessions.clone();
                self.sessions_loaded = true;
                self.sessions_loading = false;
                true
            }
            R::ReviewApproved => {
                self.status = "request approved".to_owned();
                true
            }
            R::ReviewBranchCheckedOut { branch, message } => {
                self.status = format!("checked out {branch}: {message}");
                true
            }
            _ => false,
        }
    }

    pub fn latest_review(&self, iid: u64) -> Option<&ReviewSession> {
        latest_merge_request_review(&self.sessions, iid)
    }

    pub fn show(&mut self, ui: &mut egui::Ui, ai_available: bool) -> Vec<MergeRequestAction> {
        let mut actions = Vec::new();
        let palette = theme::active_palette(ui);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::widgets::controls::toolbar_button(
                    ui,
                    crate::icons::Icon::Refresh,
                    "Refresh",
                    "Refresh",
                    true,
                )
                .clicked()
                {
                    actions.push(MergeRequestAction::Refresh);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    egui::Frame::new()
                        .fill(palette.elevated)
                        .corner_radius(egui::CornerRadius::same(7))
                        .inner_margin(egui::Margin {
                            left: 8,
                            right: 8,
                            top: 3,
                            bottom: 3,
                        })
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (icon_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(15.0, 15.0),
                                    egui::Sense::hover(),
                                );
                                crate::icons::paint(
                                    ui.painter(),
                                    icon_rect,
                                    crate::icons::Icon::Search,
                                    palette.text_faint,
                                );
                                let width = (ui.available_width() - 32.0).max(40.0);
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.search)
                                        .id_salt("merge-request-search")
                                        .frame(egui::Frame::NONE)
                                        .align(egui::Align2::LEFT_CENTER)
                                        .font(theme::control_font())
                                        .hint_text("Search merge requests")
                                        .desired_width(width),
                                );
                                if !self.search.is_empty()
                                    && crate::icons::small_button(
                                        ui,
                                        crate::icons::Icon::Close,
                                        "Clear merge request search",
                                        true,
                                    )
                                    .clicked()
                                {
                                    self.search.clear();
                                }
                            });
                        });
                });
            });
        });
        ui.add_space(4.0);

        let query = self.search.trim().to_owned();
        let visible: Vec<&ReviewRequest> = self
            .requests
            .iter()
            .filter(|request| crate::search::merge_request_matches(request, &query))
            .collect();
        let reviews: Vec<Option<(String, egui::Color32, String)>> = if ai_available {
            visible
                .iter()
                .map(|request| {
                    self.latest_review(request.iid).map(|session| {
                        (
                            review_state_label(session.state).to_owned(),
                            review_state_color(palette, session.state),
                            format!(
                                "Last AI review: {} · {} · {} comment(s) · {}",
                                review_state_label(session.state),
                                session.id,
                                session.comment_count,
                                format_timestamp(session.updated_at)
                            ),
                        )
                    })
                })
                .collect()
        } else {
            Vec::new()
        };

        if self.requests.is_empty() {
            ui.weak("No merge requests loaded.");
        } else if visible.is_empty() {
            ui.weak("No merge requests match the search.");
        } else {
            let status_height = if self.status.is_empty() { 0.0 } else { 26.0 };
            egui::ScrollArea::vertical()
                .id_salt("merge-requests-list")
                .auto_shrink([false, false])
                .max_height((ui.available_height() - status_height).max(80.0))
                .show(ui, |ui| {
                    let columns =
                        MergeRequestColumns::for_width(ui.available_width(), ai_available);
                    let row_height = ui.spacing().interact_size.y.max(28.0);
                    merge_requests_header(ui, &columns, row_height);
                    for (index, request) in visible.iter().enumerate() {
                        let selected = self.selected_iid == Some(request.iid);
                        let response = table_row(
                            ui,
                            row_height,
                            index % 2 == 1,
                            selected,
                            egui::Sense::click(),
                            |row| {
                                table_cell(
                                    row,
                                    columns.mr,
                                    row_height,
                                    egui::RichText::new(format!("#{}", request.iid)).monospace(),
                                );
                                author_cell(
                                    row,
                                    columns.author,
                                    row_height,
                                    request.author.as_str(),
                                )
                                .on_hover_text_at_pointer(&request.author);
                                table_cell_with_tooltip(
                                    row,
                                    columns.title,
                                    row_height,
                                    egui::RichText::new(request.title.as_str()),
                                    request.title.as_str(),
                                );
                                table_cell(
                                    row,
                                    columns.state,
                                    row_height,
                                    egui::RichText::new(request.state.as_str()),
                                );
                                if let Some(review_width) = columns.review {
                                    let (review_text, review_color, review_hover) =
                                        match &reviews[index] {
                                            Some((text, color, hover)) => {
                                                (text.as_str(), *color, Some(hover.as_str()))
                                            }
                                            None => ("—", palette.text_faint, None),
                                        };
                                    let review_text =
                                        egui::RichText::new(review_text).color(review_color);
                                    if let Some(review_hover) = review_hover {
                                        table_cell_with_tooltip(
                                            row,
                                            review_width,
                                            row_height,
                                            review_text,
                                            review_hover,
                                        );
                                    } else {
                                        table_cell(row, review_width, row_height, review_text);
                                    }
                                }
                                let (approval_text, approval_color, approval_hover) =
                                    approval_cell(request, palette);
                                let approval_text =
                                    egui::RichText::new(approval_text).color(approval_color);
                                if let Some(approval_hover) = approval_hover {
                                    table_cell_with_tooltip(
                                        row,
                                        columns.approvals,
                                        row_height,
                                        approval_text,
                                        approval_hover,
                                    );
                                } else {
                                    table_cell(row, columns.approvals, row_height, approval_text);
                                }
                            },
                        );
                        if response.clicked() {
                            self.selected_iid = Some(request.iid);
                        }
                        let mut menu_action = None;
                        theme::context_menu(&response, |ui| {
                            theme::menu_title(ui, format!("Merge request #{}", request.iid));
                            if ai_available
                                && ui
                                    .add(
                                        egui::Button::new((
                                            crate::icons::reviewer_icon(16.0),
                                            "Review with AI",
                                        ))
                                        .gap(6.0),
                                    )
                                    .clicked()
                            {
                                menu_action = Some(MergeRequestAction::Review(request.iid));
                                ui.close();
                            }
                            if ui.button("Checkout branch").clicked() {
                                menu_action = Some(MergeRequestAction::Checkout {
                                    iid: request.iid,
                                    kind: None,
                                    branch: request.source_branch.clone(),
                                });
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    crate::host::is_openable_url(&request.web_url),
                                    egui::Button::new("Open in browser"),
                                )
                                .clicked()
                            {
                                menu_action =
                                    Some(MergeRequestAction::OpenUrl(request.web_url.clone()));
                                ui.close();
                            }
                            if ui.button("Approve").clicked() {
                                menu_action = Some(MergeRequestAction::Approve {
                                    iid: request.iid,
                                    forge: None,
                                });
                                ui.close();
                            }
                        });
                        if let Some(action) = menu_action {
                            actions.push(action);
                        }
                    }
                });
        }

        if !self.status.is_empty() {
            ui.weak(egui::RichText::new(&self.status).size(theme::STATUS_FONT_SIZE));
        }
        actions
    }
}

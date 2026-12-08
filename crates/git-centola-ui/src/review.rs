use eframe::egui;
use git_centola_types::{
    CommandResult, DiffRefs, ForgeKind, RepoId, RepoInfo, ReviewChanges, ReviewComment,
    ReviewCommentStatus, ReviewFile, ReviewJob, ReviewJobState, ReviewRequest, ReviewSession,
    ReviewSessionView, ReviewSeverity,
};

use crate::theme;
use crate::widgets::diff::{
    ChangeCounts, DiffViewer, change_count_job, change_count_widths, diff_line_counts,
    show_code_excerpt,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReviewPanelTab {
    #[default]
    Diff,
    Comments,
}

#[derive(Debug, Clone)]
pub enum ReviewAction {
    Pause(String),
    Resume(String),
    SaveComments {
        session_id: String,
        comments: Vec<ReviewComment>,
    },
    PostComments {
        iid: u64,
        comments: Vec<ReviewComment>,
        diff_refs: DiffRefs,
        forge: Option<ForgeKind>,
    },
    Approve {
        iid: u64,
        forge: Option<ForgeKind>,
    },
    Checkout {
        iid: u64,
        kind: Option<ForgeKind>,
        branch: String,
    },
    OpenLog(Box<ReviewJob>),
    OpenUrl(String),
}

#[derive(Debug, Clone)]
pub enum MergeRequestAction {
    Refresh,
    Review(u64),
    OpenUrl(String),
    Approve {
        iid: u64,
        forge: Option<ForgeKind>,
    },
    Checkout {
        iid: u64,
        kind: Option<ForgeKind>,
        branch: String,
    },
}

struct MergeRequestColumns {
    mr: f32,
    title: f32,
    author: f32,
    state: f32,
}

impl MergeRequestColumns {
    fn for_width(width: f32) -> Self {
        let spacing = TABLE_SPACING * 3.0;
        let usable = (width - spacing).max(0.0);
        let mr = 44.0_f32.min(usable * 0.15);
        let author = 64.0_f32.min(usable * 0.20);
        let state = 64.0_f32.min(usable * 0.20);
        let title = (usable - mr - author - state).max(0.0);
        Self {
            mr,
            title,
            author,
            state,
        }
    }
}

fn merge_requests_header(ui: &mut egui::Ui, columns: &MergeRequestColumns, height: f32) {
    let response = table_row(ui, height, false, false, egui::Sense::hover(), |row| {
        for (label, width) in [
            ("MR", columns.mr),
            ("Author", columns.author),
            ("Title", columns.title),
            ("State", columns.state),
        ] {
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
    pub selected_iid: Option<u64>,
    pub status: String,
    pub loaded: bool,
    pub loading: bool,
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

    pub fn show(&mut self, ui: &mut egui::Ui, ai_available: bool) -> Vec<MergeRequestAction> {
        let mut actions = Vec::new();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Merge requests");
            if ui.button("Refresh").clicked() {
                actions.push(MergeRequestAction::Refresh);
            }
        });

        if self.requests.is_empty() {
            ui.weak("No merge requests loaded.");
        } else {
            let status_height = if self.status.is_empty() { 0.0 } else { 26.0 };
            egui::ScrollArea::vertical()
                .id_salt("merge-requests-list")
                .auto_shrink([false, false])
                .max_height((ui.available_height() - status_height).max(80.0))
                .show(ui, |ui| {
                    let columns = MergeRequestColumns::for_width(ui.available_width());
                    let row_height = ui.spacing().interact_size.y.max(28.0);
                    merge_requests_header(ui, &columns, row_height);
                    for (index, request) in self.requests.iter().enumerate() {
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
                                .on_hover_text(&request.author);
                                table_cell(
                                    row,
                                    columns.title,
                                    row_height,
                                    egui::RichText::new(request.title.as_str()),
                                )
                                .on_hover_text(&request.title);
                                table_cell(
                                    row,
                                    columns.state,
                                    row_height,
                                    egui::RichText::new(request.state.as_str()),
                                );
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
                                            crate::icons::agent_icon(16.0),
                                            "Review with AI",
                                        ))
                                        .gap(6.0),
                                    )
                                    .clicked()
                            {
                                menu_action = Some(MergeRequestAction::Review(request.iid));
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
                            if ui.button("Checkout branch").clicked() {
                                menu_action = Some(MergeRequestAction::Checkout {
                                    iid: request.iid,
                                    kind: None,
                                    branch: request.source_branch.clone(),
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

pub struct AgentSession {
    pub repo: RepoId,
    pub changes: ReviewChanges,
    pub job: Option<ReviewJob>,
    pub selected_file: usize,
    pub panel: ReviewPanelTab,
    pub show_hidden_comments: bool,
    pub pending_save: bool,
    pub status: String,
}

impl AgentSession {
    pub fn with_job(repo: RepoId, changes: ReviewChanges, job: ReviewJob) -> Self {
        let status = format!("review {} started", job.id);
        Self {
            repo,
            changes,
            job: Some(job),
            selected_file: 0,
            panel: ReviewPanelTab::Diff,
            show_hidden_comments: false,
            pending_save: false,
            status,
        }
    }

    pub fn from_view(repo: RepoId, view: ReviewSessionView) -> Self {
        Self {
            repo,
            changes: view.changes,
            job: Some(view.job),
            selected_file: 0,
            panel: ReviewPanelTab::Diff,
            show_hidden_comments: false,
            pending_save: false,
            status: format!("loaded session {}", view.session.id),
        }
    }

    pub fn job_id(&self) -> Option<&str> {
        self.job.as_ref().map(|job| job.id.as_str())
    }

    pub fn running_job_id(&self) -> Option<&str> {
        self.job
            .as_ref()
            .filter(|job| job.state == ReviewJobState::Running)
            .map(|job| job.id.as_str())
    }

    pub fn is_merge_request(&self) -> bool {
        self.changes.commit.is_none() && self.changes.compare.is_none()
    }

    pub fn tab_label(&self) -> String {
        if let Some(compare) = &self.changes.compare {
            format!("{} → {}", compare.base_ref, compare.head_ref)
        } else if let Some(commit) = &self.changes.commit {
            format!("{} {}", commit.short_hash, commit.subject)
        } else {
            format!("#{} {}", self.changes.mr.iid, self.changes.mr.title)
        }
    }

    pub fn handle_result(&mut self, result: &CommandResult) -> bool {
        use git_centola_types::CommandResult as R;
        match result {
            R::ReviewStarted { job } => {
                self.job = Some(job.clone());
                self.status = format!("review {} started", job.id);
                true
            }
            R::ReviewStartedWithChanges { job, changes } => {
                self.changes = changes.clone();
                self.job = Some(job.clone());
                self.selected_file = 0;
                self.status = format!("review {} started", job.id);
                true
            }
            R::ReviewStatus { job } => {
                if self.job.as_ref().is_none_or(|current| current.id == job.id) {
                    self.job = Some(job.clone());
                }
                true
            }
            R::ReviewSessions { sessions } => {
                self.status = format!("{} saved session(s)", sessions.len());
                true
            }
            R::ReviewSessionLoaded { view } => {
                self.changes = view.changes.clone();
                self.job = Some(view.job.clone());
                self.selected_file = 0;
                self.show_hidden_comments = false;
                self.pending_save = false;
                self.status = format!("loaded session {}", view.session.id);
                true
            }
            R::ReviewSessionSaved { saved } => {
                self.status = if *saved {
                    "saved review comments".to_owned()
                } else {
                    "could not save review comments".to_owned()
                };
                true
            }
            R::ReviewSessionDeleted { deleted } => {
                self.status = if *deleted {
                    "deleted review session".to_owned()
                } else {
                    "could not delete review session".to_owned()
                };
                true
            }
            R::ReviewPosted { results } => {
                if let Some(job) = self.job.as_mut() {
                    for result in results {
                        if let Some(comment) = job
                            .comments
                            .iter_mut()
                            .find(|comment| comment.id == result.id)
                        {
                            if result.ok {
                                comment.status = ReviewCommentStatus::Posted;
                                comment.discussion_id = result.discussion_id.clone();
                                comment.error = None;
                            } else {
                                comment.status = ReviewCommentStatus::Failed;
                                comment.error = result.error.clone();
                            }
                        }
                    }
                }
                let posted = results.iter().filter(|result| result.ok).count();
                self.pending_save = true;
                self.status = format!("posted {posted} comment(s)");
                true
            }
            R::ReviewPaused { paused } => {
                if *paused {
                    if let Some(job) = self.job.as_mut() {
                        job.state = ReviewJobState::Paused;
                    }
                    self.status = "review paused".to_owned();
                } else {
                    self.status = "review not running".to_owned();
                }
                true
            }
            R::ReviewResumed { job } => {
                self.job = Some(job.clone());
                self.status = "review resumed".to_owned();
                true
            }
            R::ReviewCancelled { cancelled } => {
                if *cancelled {
                    if let Some(job) = self.job.as_mut() {
                        job.state = ReviewJobState::Cancelled;
                    }
                    self.status = "review cancelled".to_owned();
                } else {
                    self.status = "review could not be cancelled".to_owned();
                }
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

    pub fn show(&mut self, ui: &mut egui::Ui, diff: &mut DiffViewer) -> Vec<ReviewAction> {
        let mut actions = Vec::new();
        let is_merge_request = self.is_merge_request();

        ui.horizontal_wrapped(|ui| {
            if let Some(compare) = &self.changes.compare {
                ui.strong(self.changes.mr.title.clone());
                ui.weak(format!(
                    "{} → {} · {:?} · {} ahead / {} behind",
                    compare.base_ref, compare.head_ref, compare.mode, compare.ahead, compare.behind
                ));
            } else if let Some(commit) = &self.changes.commit {
                ui.strong(format!("{} {}", commit.short_hash, commit.subject));
                ui.weak(commit.author.clone());
            } else {
                ui.strong(format!(
                    "#{} {}",
                    self.changes.mr.iid, self.changes.mr.title
                ));
                ui.weak(format!(
                    "{} → {} · {:?}",
                    self.changes.mr.source_branch,
                    self.changes.mr.target_branch,
                    self.changes.forge
                ));
            }
            if is_merge_request {
                if ui
                    .add_enabled(
                        crate::host::is_openable_url(&self.changes.mr.web_url),
                        egui::Button::new("Open in browser"),
                    )
                    .clicked()
                {
                    actions.push(ReviewAction::OpenUrl(self.changes.mr.web_url.clone()));
                }
                if self.changes.mr.iid > 0 {
                    if ui.button("Approve").clicked() {
                        actions.push(ReviewAction::Approve {
                            iid: self.changes.mr.iid,
                            forge: Some(self.changes.forge),
                        });
                    }
                    if ui.button("Checkout branch").clicked() {
                        actions.push(ReviewAction::Checkout {
                            iid: self.changes.mr.iid,
                            kind: Some(self.changes.forge),
                            branch: self.changes.mr.source_branch.clone(),
                        });
                    }
                }
            }
        });

        if let Some(job) = &self.job {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "Review {:?} · batch {} / {} · step {}",
                    job.state,
                    job.batch_index.max(1),
                    job.batch_total.max(1),
                    job.batch_step.max(1)
                ));
                let running = job.state == ReviewJobState::Running;
                let (toggle_icon, toggle_label, toggle_tooltip, toggle_action) = if running {
                    (
                        crate::icons::Icon::Pause,
                        "Pause",
                        "Pause review",
                        ReviewAction::Pause(job.id.clone()),
                    )
                } else {
                    (
                        crate::icons::Icon::Play,
                        "Resume",
                        "Resume review",
                        ReviewAction::Resume(job.id.clone()),
                    )
                };
                if crate::widgets::controls::compact_icon_button(
                    ui,
                    toggle_icon,
                    toggle_label,
                    toggle_tooltip,
                    true,
                )
                .clicked()
                {
                    actions.push(toggle_action);
                }
                if crate::widgets::controls::compact_icon_button(
                    ui,
                    crate::icons::Icon::Document,
                    "Model log",
                    "Open model log",
                    true,
                )
                .clicked()
                {
                    actions.push(ReviewAction::OpenLog(Box::new(job.clone())));
                }
            });
            if let Some(error) = &job.error {
                ui.colored_label(theme::DANGER, error);
            }
            if let Some(batch) = job.stalled_batch {
                ui.colored_label(
                    theme::WARNING,
                    format!("batch {} appears stalled", batch.max(1)),
                );
            }
        }

        let iid = self.changes.mr.iid;
        let diff_refs = self.changes.diff_refs.clone();
        let forge = is_merge_request.then_some(self.changes.forge);
        let comment_count = self.job.as_ref().map(|job| job.comments.len()).unwrap_or(0);

        show_panel_tabs(ui, &mut self.panel, comment_count);
        let panel_height = ui.available_height().max(160.0);
        ui.set_min_height(ui.available_height());
        let comments_salt = format!(
            "agent-comments-{}",
            self.job_id().unwrap_or("pending").to_owned()
        );
        match self.panel {
            ReviewPanelTab::Diff => {
                let diff_height = (panel_height - ui.spacing().item_spacing.y).max(160.0);
                show_changes(
                    ui,
                    &self.changes,
                    &mut self.selected_file,
                    diff,
                    diff_height,
                    "agent-files",
                );
            }
            ReviewPanelTab::Comments => {
                let mut outgoing = Vec::new();
                if let Some(job) = self.job.as_mut() {
                    if job.comments.is_empty() {
                        ui.weak("No review comments yet.");
                    } else {
                        let outcome = show_comments(
                            ui,
                            &mut job.comments,
                            &self.changes.files,
                            true,
                            iid > 0 && is_merge_request,
                            forge,
                            &mut self.show_hidden_comments,
                            (panel_height - 30.0).max(120.0),
                            &comments_salt,
                        );
                        if outcome.dirty {
                            self.pending_save = true;
                        }
                        outgoing = outcome.send;
                    }
                } else {
                    ui.weak("Start a review to collect comments.");
                }
                for comment in outgoing {
                    actions.push(ReviewAction::PostComments {
                        iid,
                        comments: vec![comment],
                        diff_refs: diff_refs.clone(),
                        forge,
                    });
                }
            }
        }

        if self.pending_save
            && let Some(job) = &self.job
        {
            actions.push(ReviewAction::SaveComments {
                session_id: job.id.clone(),
                comments: job.comments.clone(),
            });
            self.pending_save = false;
        }

        actions
    }
}

#[derive(Default)]
pub struct AgentWindowState {
    pub open: bool,
    pub sessions: Vec<AgentSession>,
    pub active: Option<usize>,
    pub saved_sessions: Vec<ReviewSession>,
    pub saved_open: bool,
    pub pending_delete: Option<String>,
    pub saved_status: String,
    pub saved_repo: Option<RepoId>,
    pub open_repos: Vec<RepoInfo>,
    pub repos: Vec<RepoInfo>,
}

#[derive(Default)]
pub struct AgentWindowResponse {
    pub refresh_sessions: bool,
    pub sessions_repo: Option<RepoId>,
    pub load_session: Option<String>,
    pub delete_session: Option<String>,
    pub close_session: Option<usize>,
    pub session_actions: Vec<(usize, ReviewAction)>,
}

impl AgentWindowState {
    pub fn add_session(&mut self, session: AgentSession) {
        self.sessions.push(session);
        self.active = Some(self.sessions.len() - 1);
        self.open = true;
    }

    pub fn session_index(&self, job_id: &str) -> Option<usize> {
        self.sessions
            .iter()
            .position(|session| session.job_id() == Some(job_id))
    }

    pub fn has_running_review(&self) -> bool {
        self.sessions
            .iter()
            .any(|session| session.running_job_id().is_some())
    }

    fn open_repo_entries(&self) -> Vec<(RepoId, String)> {
        let mut entries: Vec<(RepoId, String)> = Vec::new();
        for repo in self.open_repos.iter().chain(self.repos.iter()) {
            if !entries.iter().any(|(id, _)| *id == repo.id) {
                entries.push((repo.id, repo.name.clone()));
            }
        }
        entries
    }

    pub fn remove_session(&mut self, index: usize) {
        if index >= self.sessions.len() {
            return;
        }
        self.sessions.remove(index);
        self.active = match self.active {
            None => None,
            _ if self.sessions.is_empty() => None,
            Some(active) if active > index => Some(active - 1),
            Some(active) if active == index => Some(index.min(self.sessions.len() - 1)),
            Some(active) => Some(active),
        };
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        diff: &mut DiffViewer,
        active_repo: Option<RepoId>,
    ) -> AgentWindowResponse {
        let mut response = AgentWindowResponse::default();
        if !self.open {
            return response;
        }
        let open_repo_entries = self.open_repo_entries();
        if let Some(repo) = active_repo
            && (self.saved_repo.is_none()
                || self.saved_repo.is_some_and(|selected| {
                    !open_repo_entries.is_empty()
                        && !open_repo_entries.iter().any(|(open, _)| *open == selected)
                }))
        {
            self.saved_repo = Some(repo);
            self.saved_sessions.clear();
            self.pending_delete = None;
            response.refresh_sessions = true;
            response.sessions_repo = Some(repo);
        }

        // Header drags are applied before `egui::Area` loads its state for the
        // frame, because the area writes its cached state back at the end.
        let pending_drag_id = egui::Id::unique("centola-agent-header-drag");
        let pending_drag = ctx
            .data_mut(|data| data.remove_temp::<egui::Vec2>(pending_drag_id))
            .unwrap_or_default();
        if pending_drag != egui::Vec2::ZERO {
            let area_id = egui::Id::unique("centola-agent");
            if let Some(mut state) = egui::AreaState::load(ctx, area_id) {
                state.set_left_top_pos(state.left_top_pos() + pending_drag);
                ctx.memory_mut(|memory| {
                    memory
                        .areas_mut()
                        .set_state(egui::LayerId::new(egui::Order::Middle, area_id), state);
                });
            }
        }

        let mut open = true;
        let mut selected_tab = self.active;
        egui::Window::new("centola-agent")
            .id(egui::Id::unique("centola-agent"))
            .title_bar(false)
            .collapsible(false)
            .movable(false)
            .resizable(true)
            .constrain(true)
            .default_size(egui::vec2(1000.0, 700.0))
            .default_pos(ctx.content_rect().center() - egui::vec2(500.0, 350.0))
            .min_size(egui::vec2(520.0, 380.0))
            .show(ctx, |ui| {
                let palette = theme::active_palette(ui);
                let mut close_rect = egui::Rect::NOTHING;
                let header = ui.horizontal(|ui| {
                    let (logo_rect, _) = ui
                        .allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                    crate::icons::paint_agent_logo(ui.painter(), logo_rect);
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("Axente Centola")
                            .font(egui::FontId::new(16.0, theme::semibold_family()))
                            .color(palette.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close = crate::icons::button(
                            ui,
                            crate::icons::Icon::Close,
                            "Hide agent window",
                            true,
                        );
                        close_rect = close.rect;
                        if close.clicked() {
                            open = false;
                        }
                    });
                });
                // Only the header moves the window; dragging diff contents (such
                // as file names) must not shift it. Leave the close button out of
                // the drag area so it keeps receiving clicks.
                let mut drag_rect = header.response.rect;
                if close_rect != egui::Rect::NOTHING {
                    drag_rect.max.x = close_rect.min.x - ui.spacing().item_spacing.x;
                }
                let drag = ui.interact(
                    drag_rect,
                    ui.scope_id().with("centola-agent-drag"),
                    egui::Sense::drag(),
                );
                if drag.dragged() {
                    let delta = drag.drag_delta();
                    ui.ctx().data_mut(|data| {
                        *data.get_temp_mut_or_default::<egui::Vec2>(pending_drag_id) += delta;
                    });
                }

                ui.add_space(6.0);
                let mut open_saved = false;
                let spacing = 4.0;
                let mut content_width = 24.0;
                for session in &self.sessions {
                    content_width += crate::widgets::controls::tab_width(
                        ui,
                        &session.tab_label(),
                        true,
                    ) + spacing;
                }
                crate::widgets::controls::arrow_scroll_strip(
                    ui,
                    egui::Id::unique("agent-session-tabs"),
                    content_width,
                    30.0,
                    |ui| {
                        ui.spacing_mut().item_spacing.x = spacing;
                        for (index, session) in self.sessions.iter().enumerate() {
                            let active = self.active == Some(index);
                            let tab = crate::widgets::controls::view_tab(
                                ui,
                                crate::icons::Icon::Review,
                                &session.tab_label(),
                                active,
                                true,
                                session.running_job_id().is_some(),
                            );
                            if tab.close_clicked {
                                response.close_session = Some(index);
                            } else if tab.clicked {
                                selected_tab = Some(index);
                            }
                        }
                        if crate::icons::compact_button(
                            ui,
                            crate::icons::Icon::Plus,
                            "Saved sessions",
                            true,
                        )
                        .clicked()
                        {
                            open_saved = true;
                        }
                    },
                );
                if open_saved {
                    self.saved_open = true;
                    if let Some(repo) = active_repo {
                        if self.saved_repo != Some(repo) {
                            self.saved_repo = Some(repo);
                            self.saved_sessions.clear();
                            self.pending_delete = None;
                        }
                        response.sessions_repo = Some(repo);
                    } else if let Some(repo) = self.saved_repo {
                        response.sessions_repo = Some(repo);
                    }
                    response.refresh_sessions = true;
                }
                let status = if self.saved_open && !self.saved_status.is_empty() {
                    self.saved_status.clone()
                } else {
                    self.active
                        .and_then(|index| self.sessions.get(index))
                        .map(|session| session.status.clone())
                        .unwrap_or_default()
                };
                egui::Panel::bottom("centola-agent-status")
                    .frame(
                        egui::Frame::new()
                            .fill(palette.overlay)
                            .inner_margin(egui::Margin::symmetric(6, 5)),
                    )
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            if status.is_empty() {
                                ui.weak(
                                    egui::RichText::new("Ready").size(theme::STATUS_FONT_SIZE),
                                );
                            } else {
                                ui.weak(
                                    egui::RichText::new(&status).size(theme::STATUS_FONT_SIZE),
                                );
                            }
                        });
                    });
                if self.sessions.is_empty() {
                    ui.weak(
                        "No review sessions yet. Use Review with AI from a merge request, commit, or branch compare.",
                    );
                    ui.set_min_height(ui.available_height());
                } else {
                    ui.separator();
                    if let Some(index) = self.active
                        && let Some(session) = self.sessions.get_mut(index)
                    {
                        response.session_actions = session
                            .show(ui, diff)
                            .into_iter()
                            .map(|action| (index, action))
                            .collect();
                    }
                }
            });
        self.active = selected_tab;
        if !open {
            self.open = false;
        }
        if self.saved_open {
            show_saved_sessions_dialog(ctx, self, &mut response);
        }
        response
    }
}

pub(crate) const TABLE_SPACING: f32 = 14.0;

struct SavedSessionColumns {
    session: f32,
    mr: f32,
    title: f32,
    state: f32,
    comments: f32,
    updated: f32,
    actions: f32,
}

impl SavedSessionColumns {
    fn for_width(width: f32) -> Self {
        let spacing = TABLE_SPACING * 6.0;
        let fixed = [120.0, 44.0, 64.0, 72.0, 132.0, 132.0];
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
            updated: fixed[4] * scale,
            actions: fixed[5] * scale,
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

fn table_cell_aligned(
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

fn author_cell(row: &mut egui::Ui, width: f32, height: f32, name: &str) -> egui::Response {
    let (rect, response) = row.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let center = egui::pos2(rect.left() + 9.0, rect.center().y);
    let color = crate::icons::avatar_color(name);
    row.painter()
        .circle_filled(center, 8.5, color.gamma_multiply(0.85));
    row.painter().text(
        center,
        egui::Align2::CENTER_CENTER,
        crate::icons::initials(name),
        egui::FontId::proportional(8.5),
        egui::Color32::from_rgb(16, 18, 22),
    );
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

fn saved_sessions_header(ui: &mut egui::Ui, columns: &SavedSessionColumns, height: f32) {
    let _ = table_row(ui, height, false, false, egui::Sense::hover(), |row| {
        for (label, width) in [
            ("Session", columns.session),
            ("MR", columns.mr),
            ("Title", columns.title),
            ("State", columns.state),
            ("Comments", columns.comments),
            ("Updated", columns.updated),
        ] {
            table_cell(row, width, height, egui::RichText::new(label).strong());
        }
        table_actions(row, columns.actions, height, |_| {});
    });
}

fn show_saved_sessions_dialog(
    ctx: &egui::Context,
    state: &mut AgentWindowState,
    response: &mut AgentWindowResponse,
) {
    let mut close = false;
    let mut open_requested = None;
    let mut delete_requested = None;
    let content = ctx.content_rect();
    let width = (content.width() - 96.0).clamp(760.0, 1100.0);
    let table_height = (content.height() - 230.0).clamp(140.0, 460.0);
    let modal = crate::dialogs::show_modal(ctx, egui::Id::unique("agent-saved-sessions"), |ui| {
        ui.set_width(width);
        close = crate::dialogs::header(
            ui,
            "Saved sessions",
            &format!("{} saved session(s)", state.saved_sessions.len()),
        );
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
            let combo = egui::ComboBox::from_id_salt("agent-saved-sessions-repo")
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
                                table_cell(row, columns.mr, row_height, egui::RichText::new(mr));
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
                                table_cell(
                                    row,
                                    columns.updated,
                                    row_height,
                                    egui::RichText::new(format_timestamp(session.updated_at)),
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
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Close").clicked() {
                close = true;
            }
        });
    });
    if close || modal.should_close() {
        state.saved_open = false;
    }
    if let Some(id) = open_requested {
        response.sessions_repo = state.saved_repo;
        response.load_session = Some(id);
        state.saved_open = false;
    }
    if let Some(id) = delete_requested {
        response.sessions_repo = state.saved_repo;
        response.delete_session = Some(id.clone());
        state.pending_delete = Some(id);
    }
}

fn show_panel_tabs(ui: &mut egui::Ui, panel: &mut ReviewPanelTab, comments: usize) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.selectable_value(panel, ReviewPanelTab::Diff, "Diff");
        let label = if comments > 0 {
            format!("Comments ({comments})")
        } else {
            "Comments".to_owned()
        };
        ui.selectable_value(panel, ReviewPanelTab::Comments, label);
    });
    ui.add_space(6.0);
}

/// Format a Unix timestamp in milliseconds as a UTC date and time.
fn format_timestamp(millis: u64) -> String {
    if millis == 0 {
        return "—".to_owned();
    }
    let seconds = (millis / 1000) as i64;
    let days = seconds.div_euclid(86_400);
    let secs = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = secs / 3_600;
    let minute = (secs % 3_600) / 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

/// Convert days since the Unix epoch into a civil `(year, month, day)`.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// Truncate `text` from the left so it has at most `max_chars` characters,
/// prefixing the retained tail with an ellipsis.
fn ellipsize_left(text: &str, max_chars: usize) -> String {
    let len = text.chars().count();
    if len <= max_chars {
        return text.to_owned();
    }
    if max_chars == 0 {
        return String::new();
    }
    if max_chars == 1 {
        return "…".to_owned();
    }
    let tail: String = text.chars().skip(len - (max_chars - 1)).collect();
    format!("…{tail}")
}

pub fn show_changes(
    ui: &mut egui::Ui,
    changes: &ReviewChanges,
    selected_file: &mut usize,
    diff: &mut DiffViewer,
    height: f32,
    panel_id: &str,
) {
    if changes.files.is_empty() {
        ui.label("No changed files.");
        return;
    }
    if *selected_file >= changes.files.len() {
        *selected_file = changes.files.len() - 1;
    }
    let mut clicked = None;
    let counts: Vec<ChangeCounts> = changes
        .files
        .iter()
        .map(|file| {
            let (additions, deletions) = diff_line_counts(&file.diff);
            ChangeCounts {
                additions,
                deletions,
                binary: file.binary == Some(true),
            }
        })
        .collect();
    let widths = change_count_widths(&counts);
    let font = egui::FontId::new(
        egui::TextStyle::Body.resolve(ui.style()).size,
        egui::FontFamily::Monospace,
    );
    let palette = theme::active_palette(ui);
    let base = ui.visuals().text_color();
    let available_width = ui.available_width();
    let list_default = (available_width * 0.28).clamp(160.0, 300.0);
    let list_max = (available_width - 120.0).max(160.0);
    egui::Panel::left(panel_id)
        .resizable(true)
        .frame(egui::Frame::NONE)
        .default_size(list_default)
        .min_size(120.0)
        .max_size(list_max)
        .show(ui, |ui| {
            ui.strong(format!("Changes ({})", changes.files.len()));
            egui::ScrollArea::vertical()
                .id_salt((panel_id, "review-files"))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (index, file) in changes.files.iter().enumerate() {
                        let status = if file.new_file {
                            "A"
                        } else if file.deleted_file {
                            "D"
                        } else if file.renamed_file {
                            "R"
                        } else {
                            "M"
                        };
                        let char_width = ui
                            .ctx()
                            .fonts_mut(|fonts| fonts.glyph_width(&font, '0'))
                            .max(1.0);
                        let padding = ui.spacing().button_padding.x * 2.0 + 4.0;
                        let label_cols = ((ui.available_width() - padding).max(0.0) / char_width)
                            .floor() as usize;
                        let name_cols = label_cols.saturating_sub(widths.numbers + 1 + 2);
                        let name = ellipsize_left(&file.new_path, name_cols);
                        let text = format!("{status} {name}");
                        let label = change_count_job(
                            &text,
                            counts[index],
                            widths,
                            &font,
                            base,
                            palette.success,
                            palette.danger,
                        );
                        if ui
                            .add(
                                egui::Button::selectable(*selected_file == index, label).truncate(),
                            )
                            .clicked()
                        {
                            clicked = Some(index);
                        }
                    }
                });
        });
    let diff_width = (ui.available_width() - 8.0).max(120.0);
    ui.allocate_ui_with_layout(
        egui::vec2(diff_width, height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            let file = &changes.files[*selected_file];
            if file.binary == Some(true) {
                ui.monospace(&file.new_path);
                ui.weak("Binary file");
            } else if file.is_submodule == Some(true) {
                ui.monospace(&file.new_path);
                ui.weak("Submodule change");
            } else if file.diff.is_empty() {
                ui.monospace(&file.new_path);
                ui.weak("No diff available.");
            } else {
                diff.show(ui, &file.diff, &file.new_path);
            }
        },
    );
    if let Some(index) = clicked {
        *selected_file = index;
    }
}

#[derive(Default)]
struct CommentsOutcome {
    dirty: bool,
    send: Vec<ReviewComment>,
}

fn comment_file<'a>(files: &'a [ReviewFile], path: &str) -> Option<&'a ReviewFile> {
    files
        .iter()
        .find(|file| file.new_path == path)
        .or_else(|| files.iter().find(|file| file.old_path == path))
}

#[allow(clippy::too_many_arguments)]
fn show_comments(
    ui: &mut egui::Ui,
    comments: &mut [ReviewComment],
    files: &[ReviewFile],
    editable: bool,
    can_post: bool,
    forge: Option<ForgeKind>,
    show_hidden: &mut bool,
    height: f32,
    id_salt: &str,
) -> CommentsOutcome {
    let mut outcome = CommentsOutcome::default();
    let hidden_count = comments.iter().filter(|comment| comment.hidden).count();
    let send_label = match forge {
        Some(ForgeKind::GitLab) => "Send to GitLab",
        Some(ForgeKind::GitHub) => "Send to GitHub",
        None => "Send",
    };
    egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .auto_shrink([false, false])
        .max_height(height)
        .show(ui, |ui| {
            if hidden_count > 0 {
                ui.horizontal(|ui| {
                    ui.checkbox(show_hidden, format!("Show hidden ({hidden_count})"));
                });
            }
            for comment in comments.iter_mut() {
                if comment.hidden && !*show_hidden {
                    continue;
                }
                let posted = comment.status == ReviewCommentStatus::Posted;
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        severity_color(comment.severity),
                        format!("{:?}", comment.severity),
                    );
                    ui.monospace(&comment.file_path);
                    if let Some(line) = comment.new_line.or(comment.old_line) {
                        ui.weak(format!(":{line}"));
                    }
                    ui.weak(format!("{:?}", comment.status));
                    if comment.hidden {
                        ui.weak("hidden");
                    }
                });
                if let Some(file) = comment_file(files, &comment.file_path) {
                    show_code_excerpt(
                        ui,
                        &file.diff,
                        &file.new_path,
                        comment.old_line,
                        comment.new_line,
                    );
                }
                if editable {
                    let response = ui.add(
                        egui::TextEdit::multiline(&mut comment.body)
                            .id_salt(("review-comment-body", id_salt, comment.id.as_str()))
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    );
                    if response.changed() {
                        outcome.dirty = true;
                    }
                } else {
                    ui.label(&comment.body);
                }
                if let Some(error) = &comment.error {
                    ui.colored_label(theme::DANGER, error);
                }
                if editable {
                    ui.horizontal_wrapped(|ui| {
                        let mut approved = matches!(
                            comment.status,
                            ReviewCommentStatus::Approved | ReviewCommentStatus::Posted
                        );
                        if ui
                            .add_enabled(!posted, egui::Checkbox::new(&mut approved, "Approve"))
                            .changed()
                        {
                            comment.status = if approved {
                                ReviewCommentStatus::Approved
                            } else {
                                ReviewCommentStatus::Pending
                            };
                            outcome.dirty = true;
                        }
                        if ui
                            .button(if comment.hidden { "Unhide" } else { "Hide" })
                            .clicked()
                        {
                            comment.hidden = !comment.hidden;
                            outcome.dirty = true;
                        }
                        if !posted && ui.button("Reject").clicked() {
                            comment.status = ReviewCommentStatus::Rejected;
                            outcome.dirty = true;
                        }
                        if !posted && ui.button("Reset").clicked() {
                            comment.status = ReviewCommentStatus::Pending;
                            outcome.dirty = true;
                        }
                        if can_post
                            && !posted
                            && comment.status == ReviewCommentStatus::Approved
                            && ui.button(send_label).clicked()
                        {
                            outcome.send.push(comment.clone());
                        }
                    });
                }
                ui.add_space(8.0);
            }
        });
    outcome
}

fn severity_color(severity: ReviewSeverity) -> egui::Color32 {
    match severity {
        ReviewSeverity::Info => theme::ACCENT,
        ReviewSeverity::Warning => theme::WARNING,
        ReviewSeverity::Error => theme::DANGER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use git_centola_types::{
        CommandResult, DiffRefs, ForgeKind, ReviewChanges, ReviewCommentStage, ReviewFile,
        ReviewRequest, ReviewSeverity,
    };

    fn request(iid: u64) -> ReviewRequest {
        ReviewRequest {
            iid,
            title: "Fix the thing".to_owned(),
            author: "Ada".to_owned(),
            source_branch: "feature".to_owned(),
            target_branch: "main".to_owned(),
            state: "opened".to_owned(),
            web_url: String::new(),
            updated_at: String::new(),
            draft: false,
        }
    }

    fn changes(iid: u64) -> ReviewChanges {
        ReviewChanges {
            forge: ForgeKind::GitLab,
            mr: request(iid),
            files: vec![ReviewFile {
                old_path: "src/lib.rs".to_owned(),
                new_path: "src/lib.rs".to_owned(),
                new_file: false,
                deleted_file: false,
                renamed_file: false,
                diff: "diff --git a/src/lib.rs b/src/lib.rs".to_owned(),
                binary: None,
                is_submodule: None,
            }],
            diff_refs: DiffRefs {
                base_sha: "a".repeat(40),
                head_sha: "b".repeat(40),
                start_sha: "a".repeat(40),
            },
            commit: None,
            compare: None,
        }
    }

    fn job(id: &str) -> ReviewJob {
        ReviewJob {
            id: id.to_owned(),
            state: ReviewJobState::Done,
            batch_index: 0,
            batch_total: 1,
            batch_step: 0,
            trace: Vec::new(),
            prompts: Vec::new(),
            llm_duration_ms: 0,
            comments: vec![],
            error: None,
            stalled_batch: None,
        }
    }

    fn comment(status: ReviewCommentStatus) -> ReviewComment {
        ReviewComment {
            id: "c1".to_owned(),
            file_path: "src/lib.rs".to_owned(),
            old_line: None,
            new_line: Some(4),
            severity: ReviewSeverity::Warning,
            body: "Check this".to_owned(),
            status,
            stage: ReviewCommentStage::Parsed,
            hidden: false,
            discussion_id: None,
            error: None,
        }
    }

    #[test]
    fn loads_merge_request_lists() {
        let mut state = MergeRequestsState::default();
        assert!(state.handle_result(&CommandResult::ReviewRequests {
            requests: vec![request(7)],
        }));
        assert_eq!(state.selected_iid, Some(7));
        assert_eq!(state.requests.len(), 1);
    }

    #[test]
    fn saves_edited_comments_automatically() {
        let mut session = AgentSession::with_job(RepoId(1), changes(7), job("session-1"));
        session.job.as_mut().expect("job").comments = vec![comment(ReviewCommentStatus::Pending)];
        session.pending_save = true;
        let mut diff = DiffViewer::default();
        let mut actions = Vec::new();
        egui::__run_test_ui(|ui| {
            actions = session.show(ui, &mut diff);
        });
        assert!(matches!(
            actions.as_slice(),
            [ReviewAction::SaveComments { session_id, comments }]
                if session_id == "session-1" && comments.len() == 1
        ));
        assert!(!session.pending_save);
    }

    #[test]
    fn updates_comment_status_after_posting() {
        let mut session = AgentSession::with_job(RepoId(1), changes(7), job("session-1"));
        session.job.as_mut().expect("job").comments = vec![comment(ReviewCommentStatus::Approved)];
        assert!(session.handle_result(&CommandResult::ReviewPosted {
            results: vec![git_centola_types::ReviewPostResult {
                id: "c1".to_owned(),
                ok: true,
                discussion_id: Some("d1".to_owned()),
                error: None,
            }],
        }));
        let stored = &session.job.as_ref().expect("job").comments[0];
        assert_eq!(stored.status, ReviewCommentStatus::Posted);
        assert_eq!(stored.discussion_id.as_deref(), Some("d1"));
    }

    #[test]
    fn agent_window_tracks_sessions_by_job_id() {
        let mut window = AgentWindowState::default();
        window.add_session(AgentSession::with_job(
            RepoId(1),
            changes(7),
            job("session-1"),
        ));
        assert!(window.open);
        assert_eq!(window.session_index("session-1"), Some(0));
        window.remove_session(0);
        assert!(window.sessions.is_empty());
        assert_eq!(window.active, None);
    }

    #[test]
    fn closing_the_agent_window_keeps_running_reviews() {
        let mut window = AgentWindowState::default();
        let mut running = job("session-1");
        running.state = ReviewJobState::Running;
        window.add_session(AgentSession::with_job(RepoId(1), changes(7), running));
        assert!(window.has_running_review());
        window.open = false;
        assert!(!window.open);
        assert_eq!(window.sessions.len(), 1);
        assert!(window.has_running_review());
    }

    #[test]
    fn agent_window_renders_the_active_session() {
        let mut window = AgentWindowState::default();
        window.add_session(AgentSession::with_job(
            RepoId(1),
            changes(7),
            job("session-1"),
        ));
        let mut diff = DiffViewer::default();
        egui::__run_test_ui(|ui| {
            let response = window.show(ui.ctx(), &mut diff, Some(RepoId(1)));
            assert!(response.session_actions.is_empty());
        });
        assert!(window.open);
        assert_eq!(window.sessions.len(), 1);
        assert_eq!(window.active, Some(0));
    }

    #[test]
    fn agent_window_keeps_its_height_when_switching_panel_tabs() {
        use egui_kittest::Harness;

        let mut window = AgentWindowState::default();
        window.add_session(AgentSession::with_job(
            RepoId(1),
            changes(7),
            job("session-1"),
        ));
        let mut harness = Harness::builder()
            .with_size([1000.0, 700.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, state: &mut (AgentWindowState, DiffViewer)| {
                    let _ = state.0.show(ui.ctx(), &mut state.1, Some(RepoId(1)));
                },
                (window, DiffViewer::default()),
            );
        let height = |harness: &Harness<'_, (AgentWindowState, DiffViewer)>| {
            harness
                .ctx
                .memory(|memory| memory.area_rect(egui::Id::unique("centola-agent")))
                .expect("agent window")
                .height()
        };
        harness.run_steps(2);
        let diff_height = height(&harness);
        harness.state_mut().0.sessions[0].panel = ReviewPanelTab::Comments;
        harness.run_steps(2);
        assert_eq!(height(&harness), diff_height);
    }

    #[test]
    fn formats_session_timestamps_as_utc_dates() {
        assert_eq!(format_timestamp(0), "—");
        assert_eq!(format_timestamp(1_704_067_200_000), "2024-01-01 00:00 UTC");
        assert_eq!(format_timestamp(1_735_689_600_000), "2025-01-01 00:00 UTC");
        assert_eq!(format_timestamp(1_735_689_661_000), "2025-01-01 00:01 UTC");
    }

    #[test]
    fn ellipsizes_long_paths_on_the_left() {
        assert_eq!(ellipsize_left("src/lib.rs", 20), "src/lib.rs");
        assert_eq!(
            ellipsize_left("src/deeply/nested/file.rs", 12),
            "…ted/file.rs"
        );
        assert_eq!(ellipsize_left("src/lib.rs", 1), "…");
        assert_eq!(ellipsize_left("src/lib.rs", 0), "");
    }
}

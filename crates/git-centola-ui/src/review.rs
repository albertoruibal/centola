use std::path::PathBuf;

use eframe::egui;
use egui_dock::{AllowedSplits, DockArea, DockState, TabViewer};
use git_centola_types::{
    AgentJob, AgentTaskMode, CommandResult, DiffRefs, ForgeKind, RepoId, RepoInfo, ReviewChanges,
    ReviewComment, ReviewCommentStatus, ReviewFile, ReviewJob, ReviewJobState, ReviewRequest,
    ReviewSession, ReviewSessionView, ReviewSeverity,
};
use serde::{Deserialize, Serialize};

use crate::coding_agent::{CodingAgentAction, CodingAgentState};
use crate::dialogs::DialogMaximize;
use crate::theme;
use crate::widgets::diff::{
    ChangeCounts, DiffViewer, change_count_job_fitted, change_count_widths, diff_line_counts,
    show_code_excerpt,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewPanelTab {
    #[default]
    Diff,
    Comments,
}

/// Which saved-session list the restore dialog is showing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SavedSessionTab {
    #[default]
    Review,
    Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionMenuAction {
    NewSession,
    RestorePrevious,
}

/// Shared contents of the Axente add-button menu.
fn session_menu(ui: &mut egui::Ui) -> Option<SessionMenuAction> {
    let mut action = None;
    if ui.button("New session").clicked() {
        action = Some(SessionMenuAction::NewSession);
    }
    if ui.button("Restore previous session").clicked() {
        action = Some(SessionMenuAction::RestorePrevious);
    }
    if action.is_some() {
        ui.close();
    }
    action
}

/// Inert changes for sessions that do not render a review (implementation
/// sessions). The fields are never shown, but keep `AgentSession` uniform.
fn placeholder_changes() -> ReviewChanges {
    ReviewChanges {
        forge: ForgeKind::GitLab,
        mr: ReviewRequest {
            iid: 0,
            title: "New session".to_owned(),
            author: String::new(),
            source_branch: String::new(),
            target_branch: String::new(),
            state: String::new(),
            web_url: String::new(),
            updated_at: String::new(),
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        },
        files: Vec::new(),
        diff_refs: DiffRefs {
            base_sha: String::new(),
            head_sha: String::new(),
            start_sha: String::new(),
        },
        commit: None,
        compare: None,
    }
}

/// Stable identity for an agent session tab, independent of display position.
#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct AgentKey(pub u64);

/// An open agent session as persisted in `ui-state.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedAgentSession {
    pub repo_path: PathBuf,
    pub session_id: String,
    #[serde(default)]
    pub selected_file: usize,
    #[serde(default)]
    pub panel: ReviewPanelTab,
    #[serde(default)]
    pub show_hidden_comments: bool,
}

/// Open agent sessions in display order, plus the active index in that order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedAgentWindow {
    #[serde(default)]
    pub active: Option<usize>,
    #[serde(default)]
    pub sessions: Vec<PersistedAgentSession>,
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

fn latest_merge_request_review(sessions: &[ReviewSession], iid: u64) -> Option<&ReviewSession> {
    sessions
        .iter()
        .filter(|session| {
            session.iid == iid && session.commit.is_none() && session.compare.is_none()
        })
        .max_by_key(|session| session.updated_at)
}

fn review_state_label(state: ReviewJobState) -> &'static str {
    match state {
        ReviewJobState::Running => "Running",
        ReviewJobState::Paused => "Paused",
        ReviewJobState::Done => "Done",
        ReviewJobState::Error => "Error",
        ReviewJobState::Cancelled => "Cancelled",
    }
}

fn review_state_color(palette: &theme::Palette, state: ReviewJobState) -> egui::Color32 {
    match state {
        ReviewJobState::Running => palette.accent,
        ReviewJobState::Paused | ReviewJobState::Cancelled => palette.text_muted,
        ReviewJobState::Done => palette.success,
        ReviewJobState::Error => palette.danger,
    }
}

fn approval_cell(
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

fn merge_requests_header(ui: &mut egui::Ui, columns: &MergeRequestColumns, height: f32) {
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
                                if let Some(review_width) = columns.review {
                                    let (review_text, review_color, review_hover) =
                                        match &reviews[index] {
                                            Some((text, color, hover)) => {
                                                (text.as_str(), *color, Some(hover.as_str()))
                                            }
                                            None => ("—", palette.text_faint, None),
                                        };
                                    let review_response = table_cell(
                                        row,
                                        review_width,
                                        row_height,
                                        egui::RichText::new(review_text).color(review_color),
                                    );
                                    if let Some(review_hover) = review_hover {
                                        review_response.on_hover_text(review_hover);
                                    }
                                }
                                let (approval_text, approval_color, approval_hover) =
                                    approval_cell(request, palette);
                                let approval_response = table_cell(
                                    row,
                                    columns.approvals,
                                    row_height,
                                    egui::RichText::new(approval_text).color(approval_color),
                                );
                                if let Some(approval_hover) = approval_hover {
                                    approval_response.on_hover_text(approval_hover);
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

pub struct AgentSession {
    pub id: AgentKey,
    pub repo: RepoId,
    pub repo_path: PathBuf,
    pub changes: ReviewChanges,
    pub job: Option<ReviewJob>,
    /// Present for implementation sessions driven by the coding-agent harness.
    pub agent: Option<CodingAgentState>,
    pub selected_file: usize,
    pub panel: ReviewPanelTab,
    pub show_hidden_comments: bool,
    pub pending_save: bool,
    pub status: String,
}

impl AgentSession {
    pub fn with_job(repo: RepoId, changes: ReviewChanges, job: ReviewJob) -> Self {
        Self {
            id: AgentKey::default(),
            repo,
            repo_path: PathBuf::new(),
            changes,
            job: Some(job),
            agent: None,
            selected_file: 0,
            panel: ReviewPanelTab::Diff,
            show_hidden_comments: false,
            pending_save: false,
            status: String::new(),
        }
    }

    pub fn from_view(repo: RepoId, view: ReviewSessionView) -> Self {
        Self {
            id: AgentKey::default(),
            repo,
            repo_path: PathBuf::new(),
            changes: view.changes,
            job: Some(view.job),
            agent: None,
            selected_file: 0,
            panel: ReviewPanelTab::Diff,
            show_hidden_comments: false,
            pending_save: false,
            status: format!("loaded session {}", view.session.id),
        }
    }

    /// A new implementation session: a coding-agent task form waiting for input.
    pub fn new_agent(repo: RepoId) -> Self {
        let mut agent = CodingAgentState::default();
        agent.mode = AgentTaskMode::Feature;
        Self {
            id: AgentKey::default(),
            repo,
            repo_path: PathBuf::new(),
            changes: placeholder_changes(),
            job: None,
            agent: Some(agent),
            selected_file: 0,
            panel: ReviewPanelTab::Diff,
            show_hidden_comments: false,
            pending_save: false,
            status: String::new(),
        }
    }

    /// An implementation session restored from a persisted agent job.
    pub fn new_agent_with_job(repo: RepoId, job: AgentJob) -> Self {
        let mut agent = CodingAgentState::default();
        agent.mode = job.mode;
        agent.selected = Some(job.id.clone());
        agent.jobs = vec![job.clone()];
        agent.loaded = true;
        agent.status = format!("restored agent session {}", job.id);
        Self {
            id: AgentKey::default(),
            repo,
            repo_path: PathBuf::new(),
            changes: placeholder_changes(),
            job: None,
            agent: Some(agent),
            selected_file: 0,
            panel: ReviewPanelTab::Diff,
            show_hidden_comments: false,
            pending_save: false,
            status: String::new(),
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

    /// Whether this session has work in progress (review or implementation).
    pub fn is_busy(&self) -> bool {
        self.running_job_id().is_some()
            || self.agent.as_ref().is_some_and(CodingAgentState::is_busy)
    }

    pub fn is_implementation(&self) -> bool {
        self.agent.is_some()
    }

    pub fn is_merge_request(&self) -> bool {
        self.changes.commit.is_none() && self.changes.compare.is_none()
    }

    pub fn tab_author(&self) -> &str {
        if let Some(commit) = &self.changes.commit {
            commit.author.trim()
        } else {
            self.changes.mr.author.trim()
        }
    }

    pub fn tab_label(&self) -> String {
        if let Some(agent) = &self.agent {
            return agent.tab_label();
        }
        if let Some(compare) = &self.changes.compare {
            format!("{} → {}", compare.base_ref, compare.head_ref)
        } else if let Some(commit) = &self.changes.commit {
            commit.subject.clone()
        } else {
            self.changes.mr.title.clone()
        }
    }

    pub fn handle_result(&mut self, result: &CommandResult) -> bool {
        use git_centola_types::CommandResult as R;
        match result {
            R::ReviewStarted { job } => {
                self.job = Some(job.clone());
                self.status.clear();
                true
            }
            R::ReviewStartedWithChanges { job, changes } => {
                self.changes = changes.clone();
                self.job = Some(job.clone());
                self.selected_file = 0;
                self.status.clear();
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

    /// Render the review actions for the Axente window footer.
    ///
    /// Must be called from a right-to-left layout so the buttons line up with
    /// the dialog's bottom-right edge.
    fn show_footer_actions(&self, ui: &mut egui::Ui) -> Vec<ReviewAction> {
        use crate::widgets::controls;

        let mut actions = Vec::new();
        if self.is_implementation() {
            return actions;
        }
        let is_merge_request = self.is_merge_request();
        let has_merge_request = is_merge_request && self.changes.mr.iid > 0;

        // The footer is laid out right-to-left, so widgets are added from the
        // right edge leftwards. Add them in reverse of the visual order:
        // Checkout · Open in browser · Pause/Resume · Approve.
        if has_merge_request {
            let response = controls::secondary_icon_button(
                ui,
                crate::icons::Icon::Review,
                "Approve",
                "Approve the merge request",
                true,
            );
            if response.clicked() {
                actions.push(ReviewAction::Approve {
                    iid: self.changes.mr.iid,
                    forge: Some(self.changes.forge),
                });
            }
        }
        if let Some(job) = &self.job {
            let toggle = match job.state {
                ReviewJobState::Running => Some((
                    crate::icons::Icon::Pause,
                    "Pause",
                    "Pause review",
                    ReviewAction::Pause(job.id.clone()),
                )),
                ReviewJobState::Paused | ReviewJobState::Error | ReviewJobState::Cancelled => {
                    Some((
                        crate::icons::Icon::Play,
                        "Resume",
                        "Resume review",
                        ReviewAction::Resume(job.id.clone()),
                    ))
                }
                ReviewJobState::Done => None,
            };
            if let Some((toggle_icon, toggle_label, toggle_tooltip, toggle_action)) = toggle {
                let response = controls::secondary_icon_button(
                    ui,
                    toggle_icon,
                    toggle_label,
                    toggle_tooltip,
                    true,
                );
                if response.clicked() {
                    actions.push(toggle_action);
                }
            }
        }
        if is_merge_request {
            let openable = crate::host::is_openable_url(&self.changes.mr.web_url);
            let response = controls::secondary_icon_button(
                ui,
                crate::icons::Icon::Open,
                "Open in browser",
                "Open the merge request in your browser",
                openable,
            );
            if response.clicked() {
                actions.push(ReviewAction::OpenUrl(self.changes.mr.web_url.clone()));
            }
        }
        if has_merge_request {
            let response = controls::secondary_icon_button(
                ui,
                crate::icons::Icon::Branch,
                "Checkout",
                "Checkout the merge request branch",
                true,
            );
            if response.clicked() {
                actions.push(ReviewAction::Checkout {
                    iid: self.changes.mr.iid,
                    kind: Some(self.changes.forge),
                    branch: self.changes.mr.source_branch.clone(),
                });
            }
        }
        actions
    }

    fn review_status(&self) -> Option<String> {
        self.job.as_ref().map(|job| {
            let mut status = format!("Review {:?}", job.state);
            if job.llm_duration_ms > 0 {
                status.push_str(" · ");
                status.push_str(&format_duration_ms(job.llm_duration_ms));
            }
            status.push_str(&format!(
                " · batch {} / {} · step {}",
                job.batch_index.max(1),
                job.batch_total.max(1),
                job.batch_step.max(1)
            ));
            status
        })
    }

    pub fn show(&mut self, ui: &mut egui::Ui, diff: &mut DiffViewer) -> Vec<ReviewAction> {
        let mut actions = Vec::new();
        if self.is_implementation() {
            return actions;
        }
        ui.add_space(8.0);
        let is_merge_request = self.is_merge_request();

        let status = self.review_status();

        egui::Sides::new().shrink_left().truncate().show(
            ui,
            |ui| {
                let (description, strong) = if let Some(compare) = &self.changes.compare {
                    (
                        format!(
                            "{} → {} · {:?} · {} ahead / {} behind",
                            compare.base_ref,
                            compare.head_ref,
                            compare.mode,
                            compare.ahead,
                            compare.behind
                        ),
                        false,
                    )
                } else if let Some(commit) = &self.changes.commit {
                    (
                        format!("Commit: {} {}", commit.short_hash, commit.subject),
                        true,
                    )
                } else {
                    let kind = match self.changes.forge {
                        ForgeKind::GitLab => "Merge request",
                        ForgeKind::GitHub => "Pull request",
                    };
                    (
                        format!(
                            "{}: {} → {} · {:?}",
                            kind,
                            self.changes.mr.source_branch,
                            self.changes.mr.target_branch,
                            self.changes.forge
                        ),
                        false,
                    )
                };
                author_icon(ui, self.tab_author());
                let description = egui::RichText::new(description);
                let description = if strong {
                    description.strong()
                } else {
                    description.weak()
                };
                ui.add(egui::Label::new(description).truncate());
            },
            |ui| {
                if let Some(job) = &self.job
                    && let Some(batch) = job.stalled_batch
                {
                    ui.colored_label(
                        theme::WARNING,
                        format!("batch {} appears stalled", batch.max(1)),
                    );
                }
                if let Some(status) = &status {
                    let response = crate::widgets::controls::secondary_icon_button(
                        ui,
                        crate::icons::Icon::Document,
                        status,
                        "Open model log",
                        true,
                    );
                    if response.clicked()
                        && let Some(job) = &self.job
                    {
                        actions.push(ReviewAction::OpenLog(Box::new(job.clone())));
                    }
                }
            },
        );
        if let Some(job) = &self.job
            && let Some(error) = &job.error
        {
            ui.colored_label(theme::DANGER, error);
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

pub struct AgentWindowState {
    pub open: bool,
    pub sessions: Vec<AgentSession>,
    pub active: Option<usize>,
    pub dock: DockState<AgentKey>,
    next_key: u64,
    pub saved_sessions: Vec<ReviewSession>,
    pub saved_agent_sessions: Vec<AgentJob>,
    pub saved_tab: SavedSessionTab,
    pub saved_open: bool,
    pub saved_generation: u64,
    pub pending_delete: Option<String>,
    pub saved_status: String,
    pub saved_repo: Option<RepoId>,
    pub open_repos: Vec<RepoInfo>,
    pub repos: Vec<RepoInfo>,
    pub notice: String,
    pub maximize: DialogMaximize,
}

impl Default for AgentWindowState {
    fn default() -> Self {
        Self {
            open: false,
            sessions: Vec::new(),
            active: None,
            dock: DockState::new(Vec::new()),
            next_key: 0,
            saved_sessions: Vec::new(),
            saved_agent_sessions: Vec::new(),
            saved_tab: SavedSessionTab::default(),
            saved_open: false,
            saved_generation: 0,
            pending_delete: None,
            saved_status: String::new(),
            saved_repo: None,
            open_repos: Vec::new(),
            repos: Vec::new(),
            notice: String::new(),
            maximize: DialogMaximize::default(),
        }
    }
}

#[derive(Default)]
pub struct AgentWindowResponse {
    pub refresh_sessions: bool,
    pub sessions_repo: Option<RepoId>,
    pub load_session: Option<String>,
    pub delete_session: Option<String>,
    pub close_sessions: Vec<AgentKey>,
    pub session_actions: Vec<(usize, ReviewAction)>,
    pub coding_actions: Vec<(AgentKey, CodingAgentAction)>,
    pub changed: bool,
}

impl AgentWindowState {
    fn alloc_key(&mut self) -> AgentKey {
        let key = AgentKey(self.next_key);
        self.next_key += 1;
        key
    }

    pub fn index_of_key(&self, key: AgentKey) -> Option<usize> {
        self.sessions.iter().position(|session| session.id == key)
    }

    pub fn session_order(&self) -> Vec<AgentKey> {
        self.dock.main_surface().tabs().copied().collect()
    }

    pub fn add_session(&mut self, mut session: AgentSession) {
        let key = self.alloc_key();
        session.id = key;
        self.sessions.push(session);
        self.dock.main_surface_mut().push_to_first_leaf(key);
        self.active = Some(self.sessions.len() - 1);
        self.sync_dock_active();
        self.open = true;
    }

    /// Add a new implementation session, or focus an existing tab that already
    /// owns the restored agent job.
    pub fn add_agent_session(&mut self, repo: RepoId, job: Option<AgentJob>) -> AgentKey {
        self.notice.clear();
        if let Some(job) = job.as_ref()
            && let Some(index) = self.sessions.iter().position(|session| {
                session
                    .agent
                    .as_ref()
                    .is_some_and(|agent| agent.jobs.iter().any(|open| open.id == job.id))
            })
        {
            self.set_active_index(index);
            self.open = true;
            return self.sessions[index].id;
        }
        let session = match job {
            Some(job) => AgentSession::new_agent_with_job(repo, job),
            None => AgentSession::new_agent(repo),
        };
        self.add_session(session);
        self.sessions
            .last()
            .map(|session| session.id)
            .unwrap_or_default()
    }

    /// Insert a restored session without opening the agent window.
    pub fn insert_session_at(&mut self, position: usize, mut session: AgentSession) -> AgentKey {
        let key = self.alloc_key();
        session.id = key;
        let position = position.min(self.sessions.len());
        self.sessions.insert(position, session);
        self.insert_tab_at(position, key);
        self.sync_dock_active();
        key
    }

    fn insert_tab_at(&mut self, position: usize, key: AgentKey) {
        let surface = self.dock.main_surface_mut();
        for node in surface.iter_mut() {
            if let egui_dock::Node::Leaf(leaf) = node {
                let position = position.min(leaf.tabs.len());
                leaf.insert_tab(position, key);
                return;
            }
        }
        surface.push_to_first_leaf(key);
    }

    pub fn session_index(&self, job_id: &str) -> Option<usize> {
        self.sessions
            .iter()
            .position(|session| session.job_id() == Some(job_id))
    }

    pub fn set_active_index(&mut self, index: usize) {
        if index < self.sessions.len() {
            self.active = Some(index);
            self.sync_dock_active();
        }
    }

    pub fn set_active_key(&mut self, key: AgentKey) {
        if let Some(index) = self.index_of_key(key) {
            self.set_active_index(index);
        }
    }

    fn sync_dock_active(&mut self) {
        let Some(key) = self
            .active
            .and_then(|index| self.sessions.get(index))
            .map(|session| session.id)
        else {
            return;
        };
        if let Some((node, tab)) = self.dock.main_surface().find_tab(&key) {
            let _ = self.dock.main_surface_mut().set_active_tab(node, tab);
        }
    }

    /// Snapshot the open sessions in display order for `ui-state.json`.
    pub fn persisted(&self) -> PersistedAgentWindow {
        let mut sessions = Vec::new();
        let mut active = None;
        for key in self.dock.main_surface().tabs() {
            let Some(index) = self.index_of_key(*key) else {
                continue;
            };
            let session = &self.sessions[index];
            let Some(session_id) = session.job_id() else {
                continue;
            };
            if session.repo_path.as_os_str().is_empty() {
                continue;
            }
            if self.active == Some(index) {
                active = Some(sessions.len());
            }
            sessions.push(PersistedAgentSession {
                repo_path: session.repo_path.clone(),
                session_id: session_id.to_owned(),
                selected_file: session.selected_file,
                panel: session.panel,
                show_hidden_comments: session.show_hidden_comments,
            });
        }
        PersistedAgentWindow { active, sessions }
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
        let key = self.sessions.remove(index).id;
        if let Some((node, tab)) = self.dock.main_surface().find_tab(&key) {
            let _ = self.dock.main_surface_mut().remove_tab((node, tab));
        }
        self.active = match self.active {
            None => None,
            _ if self.sessions.is_empty() => None,
            Some(active) if active > index => Some(active - 1),
            Some(active) if active == index => Some(index.min(self.sessions.len() - 1)),
            Some(active) => Some(active),
        };
        self.sync_dock_active();
    }

    fn show_session_dock(
        &mut self,
        ui: &mut egui::Ui,
        diff: &mut DiffViewer,
        response: &mut AgentWindowResponse,
    ) -> Option<SessionMenuAction> {
        let reserve = agent_wants_arrows(
            ui,
            &self.dock,
            &self.sessions,
            AGENT_TAB_SPACING,
            AGENT_TAB_GUTTER,
        )
        .unwrap_or(false);
        let mut dock = std::mem::replace(&mut self.dock, DockState::new(Vec::new()));
        dock.translations.accessibility.add_button = "Session menu".to_owned();
        let order_before: Vec<AgentKey> = dock.main_surface().tabs().copied().collect();
        let active_before = self.active;
        let palette = *theme::active_palette(ui);
        let (open_saved, new_session, actions, coding_actions) = {
            let mut viewer = AgentDockViewer {
                sessions: &mut self.sessions,
                active: &mut self.active,
                diff,
                actions: Vec::new(),
                coding_actions: Vec::new(),
                palette,
                open_saved: false,
                new_session: false,
            };
            DockArea::new(&mut dock)
                .id(egui::Id::unique("agent-session-dock"))
                .style(agent_dock_style(ui, reserve))
                .allowed_splits(AllowedSplits::None)
                .show_add_buttons(true)
                .show_add_popup(true)
                .show_close_buttons(true)
                .show_leaf_close_all_buttons(false)
                .show_leaf_collapse_buttons(false)
                .hidable_tab_bars(false)
                .tab_context_menus(false)
                .show_inside(ui, &mut viewer);
            (
                viewer.open_saved,
                viewer.new_session,
                std::mem::take(&mut viewer.actions),
                std::mem::take(&mut viewer.coding_actions),
            )
        };
        self.dock = dock;
        agent_tab_arrows(ui, &mut self.dock, &self.sessions, reserve);
        let order_after = self.session_order();
        let removed: Vec<AgentKey> = order_before
            .iter()
            .copied()
            .filter(|key| !order_after.contains(key))
            .collect();
        response.close_sessions.extend(removed);
        if order_before != order_after || self.active != active_before {
            response.changed = true;
        }
        response.session_actions.extend(actions);
        response.coding_actions.extend(coding_actions);
        if new_session {
            Some(SessionMenuAction::NewSession)
        } else if open_saved {
            Some(SessionMenuAction::RestorePrevious)
        } else {
            None
        }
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
            self.saved_agent_sessions.clear();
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

        self.maximize.toggle_on_title_double_click(ctx);
        let force_rect = self.maximize.take_force_rect();
        let maximized = self.maximize.is_maximized();
        let mut open = true;
        let mut window = egui::Window::new("centola-agent")
            .id(egui::Id::unique("centola-agent"))
            .title_bar(false)
            .collapsible(false)
            .movable(false)
            .resizable(!maximized)
            .constrain(force_rect.is_none())
            .default_size(egui::vec2(1000.0, 700.0))
            .default_pos(ctx.content_rect().center() - egui::vec2(500.0, 350.0))
            .min_size(egui::vec2(520.0, 380.0));
        if let Some(rect) = force_rect {
            window = window.fixed_rect(rect);
        }
        let window = window
            .show(ctx, |ui| {
                if maximized {
                    let size = ui.available_size();
                    ui.set_min_size(size);
                }
                let palette = theme::active_palette(ui);
                let mut controls_rect = egui::Rect::NOTHING;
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
                        controls_rect = controls_rect.union(close.rect);
                        if close.clicked() {
                            open = false;
                        }
                    });
                });
                // Only the header moves the window; dragging diff contents (such
                // as file names) must not shift it. Keep the title-bar controls
                // out of the drag area so they keep receiving clicks.
                let mut drag_rect = header.response.rect;
                if controls_rect != egui::Rect::NOTHING {
                    drag_rect.max.x = controls_rect.min.x - ui.spacing().item_spacing.x;
                }
                self.maximize.set_title_rect(drag_rect);
                let drag = ui.interact(
                    drag_rect,
                    ui.scope_id().with("centola-agent-drag"),
                    if maximized {
                        egui::Sense::hover()
                    } else {
                        egui::Sense::drag()
                    },
                );
                if !maximized && drag.dragged() {
                    let delta = drag.drag_delta();
                    ui.ctx().data_mut(|data| {
                        *data.get_temp_mut_or_default::<egui::Vec2>(pending_drag_id) += delta;
                    });
                }

                ui.add_space(6.0);
                let status = if self.saved_open && !self.saved_status.is_empty() {
                    self.saved_status.clone()
                } else {
                    self.active
                        .and_then(|index| self.sessions.get(index))
                        .map(|session| session.status.clone())
                        .unwrap_or_else(|| self.notice.clone())
                };
                let active = if self.saved_open { None } else { self.active };
                egui::Panel::bottom("centola-agent-status")
                    .frame(
                        egui::Frame::new()
                            .fill(palette.overlay)
                            .inner_margin(egui::Margin::symmetric(6, 5)),
                    )
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let active_session = active
                            .and_then(|index| self.sessions.get(index).map(|session| (index, session)));
                        egui::Sides::new().shrink_left().truncate().show(
                            ui,
                            |ui| {
                                if status.is_empty() {
                                    ui.weak(
                                        egui::RichText::new("Ready")
                                            .size(theme::STATUS_FONT_SIZE),
                                    );
                                } else {
                                    ui.weak(
                                        egui::RichText::new(&status)
                                            .size(theme::STATUS_FONT_SIZE),
                                    );
                                }
                            },
                            |ui| {
                                if let Some((index, session)) = active_session {
                                    let actions = session.show_footer_actions(ui);
                                    response.session_actions.extend(
                                        actions
                                            .into_iter()
                                            .map(|action| (index, action)),
                                    );
                                }
                            },
                        );
                    });
                let menu_action = if self.sessions.is_empty() {
                    ui.weak(
                        "No sessions yet. Start a new implementation session or open a review from a merge request, commit, or branch compare.",
                    );
                    let response = crate::icons::compact_button(
                        ui,
                        crate::icons::Icon::Plus,
                        "Session menu",
                        true,
                    );
                    let mut action = None;
                    egui::Popup::menu(&response)
                        .style(crate::theme::menu_style)
                        .show(|ui| {
                            ui.set_min_width(theme::MENU_WIDTH);
                            action = session_menu(ui);
                        });
                    ui.set_min_height(ui.available_height());
                    action
                } else {
                    self.show_session_dock(ui, diff, &mut response)
                };
                match menu_action {
                    Some(SessionMenuAction::NewSession) => {
                        let repo = active_repo
                            .or(self.saved_repo)
                            .or_else(|| self.open_repos.first().map(|repo| repo.id));
                        if let Some(repo) = repo {
                            self.add_agent_session(repo, None);
                        } else {
                            self.notice = "Open a repository first.".to_owned();
                        }
                    }
                    Some(SessionMenuAction::RestorePrevious) => {
                        self.saved_open = true;
                        self.saved_generation = self.saved_generation.wrapping_add(1);
                        if let Some(repo) = active_repo {
                            if self.saved_repo != Some(repo) {
                                self.saved_repo = Some(repo);
                                self.saved_sessions.clear();
                                self.saved_agent_sessions.clear();
                                self.pending_delete = None;
                            }
                            response.sessions_repo = Some(repo);
                        } else if let Some(repo) = self.saved_repo {
                            response.sessions_repo = Some(repo);
                        }
                        response.refresh_sessions = true;
                    }
                    None => {}
                }
            });
        if let Some(window) = &window {
            self.maximize.observe_rect(window.response.rect);
        }
        if !open {
            self.open = false;
        }
        if self.saved_open {
            show_saved_sessions_dialog(ctx, self, &mut response);
        }
        response
    }
}

/// Width of the reserved strips at both ends of the Axente tab bar when the
/// session tabs overflow. Arrows are drawn inside these strips, so they never
/// cover a tab.
const AGENT_TAB_GUTTER: f32 = crate::workspace::SIDEBAR_TAB_GUTTER as f32;
const AGENT_TAB_SPACING: f32 = 4.0;
/// Blank lead-in reserved for the busy spinner so the tab title never shifts
/// when a review starts or stops.
const AGENT_TAB_SPINNER_SLOT: &str = "      ";
/// Width reserved by `egui_dock` for the tab close button.
const AGENT_TAB_CLOSE_SLOT: f32 = 24.0;

/// Tab caption for a session, reserving room for the spinner while a review is
/// running. The same string is used for measuring and rendering, so the tab
/// width stays stable.
fn agent_tab_label(session: &AgentSession) -> String {
    if session.is_busy() {
        format!("{AGENT_TAB_SPINNER_SLOT}{}", session.tab_label())
    } else {
        session.tab_label()
    }
}

/// Whether the agent session tabs overflow and can fit the reserved arrow
/// gutters. Returns `None` until the dock has been laid out at least once.
fn agent_wants_arrows(
    ui: &egui::Ui,
    dock: &DockState<AgentKey>,
    sessions: &[AgentSession],
    spacing: f32,
    gutter: f32,
) -> Option<bool> {
    let mut seen = false;
    let mut wants = false;
    for node in dock.main_surface().iter() {
        let egui_dock::Node::Leaf(leaf) = node else {
            continue;
        };
        if leaf.tab_bar_hidden || leaf.rect.width() <= 0.0 {
            continue;
        }
        seen = true;
        let content_width = agent_content_width(ui, sessions, &leaf.tabs, spacing);
        let full_width = leaf.rect.width() - 12.0;
        let usable = leaf.rect.width() - 2.0 * gutter;
        wants |= content_width > full_width + 0.5 && usable > 40.0;
    }
    seen.then_some(wants)
}

fn agent_content_width(
    ui: &egui::Ui,
    sessions: &[AgentSession],
    tabs: &[AgentKey],
    spacing: f32,
) -> f32 {
    let mut width = 0.0;
    for (index, key) in tabs.iter().enumerate() {
        if index > 0 {
            width += spacing;
        }
        let label = sessions
            .iter()
            .find(|session| session.id == *key)
            .map(agent_tab_label)
            .unwrap_or_default();
        let galley = egui::WidgetText::from(label).into_galley(
            ui,
            None,
            f32::INFINITY,
            egui::TextStyle::Button,
        );
        width += galley.size().x + 16.0 + 24.0;
    }
    width
}

/// Paint the left/right chevrons over the reserved gutters of the agent tab
/// bar, mirroring the main window's sidebar arrows.
fn agent_tab_arrows(
    ui: &mut egui::Ui,
    dock: &mut DockState<AgentKey>,
    sessions: &[AgentSession],
    reserve: bool,
) {
    let style = agent_dock_style(ui, reserve);
    let margin = style.tab_bar.inner_margin.left as f32;
    let spacing = style.tab.spacing;
    let bar_height = (style.tab_bar.height
        - style.tab_bar.inner_margin.top as f32
        - style.tab_bar.inner_margin.bottom as f32)
        .max(0.0);
    let bar_top = style.tab_bar.inner_margin.top as f32;
    let gutter = AGENT_TAB_GUTTER;
    let mut any_wants = false;

    for (position, node) in dock.main_surface_mut().iter_mut().enumerate() {
        let egui_dock::Node::Leaf(leaf) = node else {
            continue;
        };
        if leaf.tab_bar_hidden || leaf.rect.width() <= 0.0 {
            continue;
        }

        let content_width = agent_content_width(ui, sessions, &leaf.tabs, spacing);
        let full_width = (leaf.rect.width() - 12.0).max(0.0);
        let usable = leaf.rect.width() - 2.0 * gutter;
        let wants = content_width > full_width + 0.5 && usable > 40.0;
        any_wants |= wants;
        if content_width <= full_width + 0.5 {
            leaf.scroll = 0.0;
            continue;
        }
        if !reserve || !wants {
            continue;
        }

        let (inner, left_rect, right_rect) = agent_arrow_rects(
            leaf.rect,
            margin,
            crate::widgets::controls::TAB_SCROLL_ARROW_WIDTH,
            leaf.rect.min.y + bar_top,
            bar_height,
        );
        let available = inner.width().max(1.0);
        let overflow = (content_width - available).max(0.0);
        leaf.scroll = leaf.scroll.clamp(-overflow, 0.0);

        let arrow = crate::widgets::controls::TAB_SCROLL_ARROW_WIDTH;
        let step = (available * 0.8).max(arrow);
        let id = egui::Id::unique(("agent-tabs", position));
        if crate::widgets::controls::tab_scroll_arrow(
            ui,
            id.with("left"),
            left_rect,
            crate::icons::Icon::ChevronLeft,
            "Scroll agent tabs left",
            leaf.scroll < -0.5,
        )
        .clicked()
        {
            leaf.scroll = (leaf.scroll + step).min(0.0);
        }
        if crate::widgets::controls::tab_scroll_arrow(
            ui,
            id.with("right"),
            right_rect,
            crate::icons::Icon::ChevronRight,
            "Scroll agent tabs right",
            leaf.scroll > -overflow + 0.5,
        )
        .clicked()
        {
            leaf.scroll = (leaf.scroll - step).max(-overflow);
        }
    }
    if reserve != any_wants {
        ui.ctx().request_repaint();
    }
}

/// Inner tab-bar rect plus the two arrow rects, which sit in the reserved
/// gutters outside the inner rect so they never cover a tab.
fn agent_arrow_rects(
    leaf: egui::Rect,
    gutter: f32,
    arrow: f32,
    top: f32,
    height: f32,
) -> (egui::Rect, egui::Rect, egui::Rect) {
    let inner = egui::Rect::from_min_max(
        egui::pos2(leaf.min.x + gutter, top),
        egui::pos2(leaf.max.x - gutter, top + height),
    );
    let offset = ((gutter - arrow) / 2.0).max(0.0);
    let left = egui::Rect::from_min_size(
        egui::pos2(leaf.min.x + offset, top),
        egui::vec2(arrow, height),
    );
    let right = egui::Rect::from_min_size(
        egui::pos2(leaf.max.x - gutter + offset, top),
        egui::vec2(arrow, height),
    );
    (inner, left, right)
}

/// Dock styling for the tabs inside the Axente dialog: the tab bar and tab
/// bodies use the dialog background so the dock does not punch a canvas-colored
/// hole through the window.
fn agent_dock_style(ui: &egui::Ui, reserve_tab_arrows: bool) -> egui_dock::Style {
    let palette = theme::active_palette(ui);
    let mut style = egui_dock::Style::from_egui(ui.style().as_ref());
    style.main_surface_border_stroke = egui::Stroke::NONE;
    style.main_surface_border_rounding = egui::CornerRadius::same(0);
    style.dock_area_padding = None;
    style.separator.width = 0.0;
    style.separator.color_idle = egui::Color32::TRANSPARENT;
    style.separator.color_hovered = palette.accent;
    style.separator.color_dragged = palette.accent;

    style.tab_bar.bg_fill = palette.overlay;
    style.tab_bar.height = 32.0;
    let side_margin = if reserve_tab_arrows {
        AGENT_TAB_GUTTER as i8
    } else {
        8
    };
    let left_margin = if reserve_tab_arrows { side_margin } else { 0 };
    style.tab_bar.inner_margin = egui::Margin {
        left: left_margin,
        right: side_margin,
        top: 2,
        bottom: 0,
    };
    style.tab_bar.corner_radius = egui::CornerRadius::same(0);
    style.tab_bar.hline_color = egui::Color32::TRANSPARENT;
    style.tab_bar.show_scroll_bar_on_overflow = false;

    let active = egui_dock::TabInteractionStyle {
        outline_color: egui::Color32::TRANSPARENT,
        corner_radius: egui::CornerRadius::same(6),
        bg_fill: palette.tab_selected(),
        text_color: palette.text,
    };
    let inactive = egui_dock::TabInteractionStyle {
        outline_color: egui::Color32::TRANSPARENT,
        corner_radius: egui::CornerRadius::same(6),
        bg_fill: palette.overlay,
        text_color: palette.text_muted,
    };
    let hovered = egui_dock::TabInteractionStyle {
        outline_color: egui::Color32::TRANSPARENT,
        corner_radius: egui::CornerRadius::same(6),
        bg_fill: palette.hover,
        text_color: palette.text,
    };
    style.tab.active = active.clone();
    style.tab.focused = active.clone();
    style.tab.active_with_kb_focus = active;
    style.tab.inactive = inactive.clone();
    style.tab.inactive_with_kb_focus = inactive;
    style.tab.hovered = hovered.clone();
    style.tab.focused_with_kb_focus = hovered;
    style.tab.spacing = AGENT_TAB_SPACING;
    style.tab.minimum_width = None;
    style.tab.hline_below_active_tab_name = false;
    style.tab.tab_body = egui_dock::TabBodyStyle {
        inner_margin: egui::Margin::same(0),
        stroke: egui::Stroke::NONE,
        corner_radius: egui::CornerRadius::same(0),
        bg_fill: palette.overlay,
        hidden_tab_bar_drag_height: Some(0.0),
    };
    style.buttons.show_tab_bar_size = 0.0;
    style.buttons.close_tab_color = palette.text_faint;
    style.buttons.close_tab_active_color = palette.text;
    style.buttons.close_tab_bg_fill = palette.tab_close_hover();
    style.buttons.add_tab_color = palette.text_muted;
    style.buttons.add_tab_active_color = palette.text;
    style.buttons.add_tab_bg_fill = palette.hover;
    style.buttons.add_tab_border_color = egui::Color32::TRANSPARENT;
    style.overlay.selection_color = palette.accent_soft();
    style.overlay.button_color = palette.accent;
    style.overlay.button_border_stroke = egui::Stroke::NONE;
    style
}

struct AgentDockViewer<'a> {
    sessions: &'a mut Vec<AgentSession>,
    active: &'a mut Option<usize>,
    diff: &'a mut DiffViewer,
    actions: Vec<(usize, ReviewAction)>,
    coding_actions: Vec<(AgentKey, CodingAgentAction)>,
    palette: theme::Palette,
    open_saved: bool,
    new_session: bool,
}

impl TabViewer for AgentDockViewer<'_> {
    type Tab = AgentKey;

    fn id(&mut self, tab: &mut Self::Tab) -> egui::Id {
        egui::Id::unique(("agent-session", tab.0))
    }

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        let Some(session) = self.sessions.iter().find(|session| session.id == *tab) else {
            return egui::WidgetText::default();
        };
        egui::RichText::new(agent_tab_label(session)).into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        let Some(index) = self.sessions.iter().position(|session| session.id == *tab) else {
            return;
        };
        *self.active = Some(index);
        if self.sessions[index].is_implementation() {
            let actions = self.sessions[index]
                .agent
                .as_mut()
                .map(|agent| agent.show(ui, true))
                .unwrap_or_default();
            let status = self.sessions[index]
                .agent
                .as_ref()
                .map(|agent| agent.status.clone())
                .unwrap_or_default();
            self.sessions[index].status = status;
            self.coding_actions
                .extend(actions.into_iter().map(|action| (*tab, action)));
            return;
        }
        let actions = self.sessions[index].show(ui, self.diff);
        self.actions
            .extend(actions.into_iter().map(|action| (index, action)));
    }

    fn on_tab_button(&mut self, tab: &mut Self::Tab, response: &egui::Response) {
        let Some(session) = self.sessions.iter().find(|session| session.id == *tab) else {
            return;
        };
        if !session.is_busy() {
            return;
        }
        paint_agent_tab_spinner(response, &agent_tab_label(session), self.palette);
    }

    fn is_closeable(&self, _tab: &Self::Tab) -> bool {
        true
    }

    fn add_popup(&mut self, ui: &mut egui::Ui, _path: egui_dock::NodePath) {
        crate::theme::menu_style(ui.style_mut());
        ui.set_min_width(theme::MENU_WIDTH);
        ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
            ui.set_min_width(theme::MENU_WIDTH);
            match session_menu(ui) {
                Some(SessionMenuAction::NewSession) => self.new_session = true,
                Some(SessionMenuAction::RestorePrevious) => self.open_saved = true,
                None => {}
            }
        });
    }

    fn allowed_in_windows(&self, _tab: &mut Self::Tab) -> bool {
        false
    }

    fn scroll_bars(&self, _tab: &Self::Tab) -> [bool; 2] {
        [false, false]
    }
}

/// Paint the animated busy spinner in the blank lead-in reserved by
/// [`agent_tab_label`]. `egui_dock` tab titles only accept text, so the spinner
/// is drawn over the tab button from [`TabViewer::on_tab_button`].
fn paint_agent_tab_spinner(response: &egui::Response, label: &str, palette: theme::Palette) {
    let ctx = &response.ctx;
    let painter = ctx.layer_painter(response.layer_id);
    let font_id = ctx
        .global_style()
        .text_styles
        .get(&egui::TextStyle::Button)
        .cloned()
        .unwrap_or_else(|| egui::FontId::proportional(14.0));
    let galley = painter.layout_no_wrap(label.to_owned(), font_id.clone(), palette.text);
    let slot = painter
        .layout_no_wrap(AGENT_TAB_SPINNER_SLOT.to_owned(), font_id, palette.text)
        .size()
        .x;
    // `egui_dock` centers the title in the tab minus the close button.
    let mut text_rect = response.rect;
    text_rect.set_width((text_rect.width() - AGENT_TAB_CLOSE_SLOT).max(0.0));
    let text_pos = egui::Align2::CENTER_CENTER
        .pos_in_rect(&text_rect.shrink2(egui::vec2(8.0, 0.0)))
        - galley.size() / 2.0;
    let size = (response.rect.height() - 16.0)
        .clamp(8.0, 14.0)
        .min(slot.max(8.0));
    let rect = egui::Rect::from_center_size(
        egui::pos2(text_pos.x + slot / 2.0, text_pos.y + galley.size().y / 2.0),
        egui::Vec2::splat(size),
    );
    let mut overlay = egui::Ui::new(
        ctx.clone(),
        response.id.with("busy-spinner"),
        egui::UiBuilder::new()
            .layer_id(response.layer_id)
            .max_rect(response.rect),
    );
    overlay.put(
        rect,
        egui::Spinner::new().size(size).color(palette.text_muted),
    );
}

pub(crate) const TABLE_SPACING: f32 = 14.0;

/// Compact duration that always fits a table Time column.
pub(crate) fn format_duration_ms(duration_ms: u64) -> String {
    if duration_ms == 0 {
        return String::new();
    }
    if duration_ms < 1000 {
        return format!("{duration_ms} ms");
    }
    let seconds = duration_ms as f64 / 1000.0;
    if seconds < 60.0 {
        return format!("{seconds:.1}s");
    }
    let total = duration_ms / 1000;
    let minutes = total / 60;
    let seconds = total % 60;
    if minutes < 60 {
        format!("{minutes}m{seconds:02}s")
    } else {
        format!("{}h{:02}m", minutes / 60, minutes % 60)
    }
}

struct SavedSessionColumns {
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

fn paint_avatar(painter: &egui::Painter, center: egui::Pos2, name: &str) {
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

fn author_icon(ui: &mut egui::Ui, name: &str) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    let (rect, response) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
    paint_avatar(ui.painter(), rect.center(), name);
    response.on_hover_text(name);
    ui.add_space(4.0);
}

fn author_cell(row: &mut egui::Ui, width: f32, height: f32, name: &str) -> egui::Response {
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

fn saved_sessions_header(ui: &mut egui::Ui, columns: &SavedSessionColumns, height: f32) {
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

fn show_saved_sessions_dialog(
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
                        let label = change_count_job_fitted(
                            ui,
                            &file.new_path,
                            &format!("{status} "),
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
        CommandResult, DiffRefs, ForgeKind, ReviewChanges, ReviewCommentStage, ReviewCommitInfo,
        ReviewFile, ReviewRequest, ReviewSeverity,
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
            approved: false,
            approvals: 0,
            approvals_required: 0,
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

    fn session(id: &str, iid: u64, state: ReviewJobState, updated_at: u64) -> ReviewSession {
        ReviewSession {
            id: id.to_owned(),
            iid,
            title: "Fix the thing".to_owned(),
            state,
            updated_at,
            provider_id: None,
            comment_count: 0,
            batch_index: 0,
            batch_total: 1,
            llm_duration_ms: 0,
            forge: ForgeKind::GitLab,
            commit: None,
            compare: None,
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
    fn tracks_the_last_ai_review_for_each_merge_request() {
        let mut state = MergeRequestsState::default();
        assert!(state.handle_result(&CommandResult::ReviewSessions {
            sessions: vec![
                session("older", 7, ReviewJobState::Error, 10),
                session("newer", 7, ReviewJobState::Done, 20),
                session("other", 8, ReviewJobState::Running, 30),
            ],
        }));
        assert!(state.sessions_loaded);
        assert_eq!(
            state.latest_review(7).map(|session| session.id.as_str()),
            Some("newer")
        );
        assert_eq!(
            state.latest_review(8).map(|session| session.id.as_str()),
            Some("other")
        );
        assert!(state.latest_review(9).is_none());
    }

    #[test]
    fn ignores_commit_and_compare_reviews_when_matching_merge_requests() {
        let mut state = MergeRequestsState::default();
        let mut commit_review = session("commit", 7, ReviewJobState::Done, 20);
        commit_review.commit = Some("abc12345".to_owned());
        let mut compare_review = session("compare", 7, ReviewJobState::Done, 30);
        compare_review.compare = Some("main...feature".to_owned());
        state.sessions = vec![commit_review, compare_review];
        assert!(state.latest_review(7).is_none());
    }

    #[test]
    fn labels_review_states_for_the_merge_request_table() {
        assert_eq!(review_state_label(ReviewJobState::Running), "Running");
        assert_eq!(review_state_label(ReviewJobState::Paused), "Paused");
        assert_eq!(review_state_label(ReviewJobState::Done), "Done");
        assert_eq!(review_state_label(ReviewJobState::Error), "Error");
        assert_eq!(review_state_label(ReviewJobState::Cancelled), "Cancelled");
    }

    #[test]
    fn merge_request_tab_label_omits_the_id() {
        let session = AgentSession::with_job(RepoId(1), changes(1044), job("session-1"));
        assert_eq!(session.tab_label(), "Fix the thing");
    }

    #[test]
    fn commit_tab_label_omits_the_hash() {
        let mut changes = changes(0);
        changes.commit = Some(ReviewCommitInfo {
            hash: "a".repeat(40),
            short_hash: "abcdef12".to_owned(),
            subject: "Fix the thing".to_owned(),
            author: "Ada".to_owned(),
            timestamp: 0,
            base_hash: None,
        });
        let session = AgentSession::with_job(RepoId(1), changes, job("session-1"));
        assert_eq!(session.tab_label(), "Fix the thing");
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
    fn inserts_restored_sessions_in_order_without_opening_the_window() {
        let mut window = AgentWindowState::default();
        for (id, position) in [("b", 1), ("a", 0), ("c", 2)] {
            let mut session = AgentSession::with_job(RepoId(1), changes(7), job(id));
            session.repo_path = PathBuf::from("/tmp/repo");
            window.insert_session_at(position, session);
        }
        assert!(!window.open);
        let ids = |window: &AgentWindowState| {
            window
                .session_order()
                .iter()
                .filter_map(|key| window.index_of_key(*key))
                .map(|index| window.sessions[index].job_id().expect("job id").to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&window), ["a", "b", "c"]);

        window.set_active_index(1);
        let persisted = window.persisted();
        let stored: Vec<_> = persisted
            .sessions
            .iter()
            .map(|session| session.session_id.as_str())
            .collect();
        assert_eq!(stored, ["a", "b", "c"]);
        assert_eq!(persisted.active, Some(1));
        assert_eq!(persisted.sessions[0].repo_path, PathBuf::from("/tmp/repo"));
    }

    #[test]
    fn removing_a_session_also_removes_its_dock_tab() {
        let mut window = AgentWindowState::default();
        window.add_session(AgentSession::with_job(
            RepoId(1),
            changes(7),
            job("session-1"),
        ));
        window.add_session(AgentSession::with_job(
            RepoId(1),
            changes(8),
            job("session-2"),
        ));
        let removed = window.sessions[0].id;
        window.remove_session(0);
        assert_eq!(window.sessions.len(), 1);
        assert!(!window.session_order().contains(&removed));
        assert_eq!(window.session_order().len(), 1);
    }

    #[test]
    fn the_agent_dock_uses_the_dialog_background() {
        egui::__run_test_ui(|ui| {
            let palette = crate::theme::active_palette(ui);
            let style = agent_dock_style(ui, false);
            assert_eq!(style.tab_bar.bg_fill, palette.overlay);
            assert_eq!(style.tab.tab_body.bg_fill, palette.overlay);
            assert_eq!(style.tab.inactive.bg_fill, palette.overlay);
            assert_eq!(style.tab_bar.inner_margin.left, 0);
            let reserved = agent_dock_style(ui, true);
            assert_eq!(reserved.tab_bar.inner_margin.left, AGENT_TAB_GUTTER as i8);
        });
    }

    #[test]
    fn agent_session_tabs_scroll_with_arrows_instead_of_a_scroll_bar() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut window = AgentWindowState::default();
        for index in 0..12 {
            window.add_session(AgentSession::with_job(
                RepoId(1),
                changes(7 + index),
                job(&format!("session-{index}")),
            ));
        }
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
        harness.run_steps(2);

        harness.get_by_label("Scroll agent tabs right").click();
        harness.run_steps(2);

        let scroll = harness
            .state()
            .0
            .dock
            .main_surface()
            .iter()
            .find_map(|node| match node {
                egui_dock::Node::Leaf(leaf) => Some(leaf.scroll),
                _ => None,
            });
        assert!(
            scroll.is_some_and(|scroll| scroll < 0.0),
            "the agent right arrow did not scroll the session tabs"
        );
    }

    #[test]
    fn formats_session_timestamps_as_utc_dates() {
        assert_eq!(format_timestamp(0), "—");
        assert_eq!(format_timestamp(1_704_067_200_000), "2024-01-01 00:00 UTC");
        assert_eq!(format_timestamp(1_735_689_600_000), "2025-01-01 00:00 UTC");
        assert_eq!(format_timestamp(1_735_689_661_000), "2025-01-01 00:01 UTC");
    }
}

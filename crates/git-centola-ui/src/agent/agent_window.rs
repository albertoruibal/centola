use super::*;

/// The two independent Centola session windows. The coder hosts coding-agent
/// jobs, the reviewer hosts AI code reviews.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentWindowKind {
    Coder,
    Auditor,
    #[default]
    Reviewer,
}

impl AgentWindowKind {
    pub fn title(self) -> &'static str {
        match self {
            AgentWindowKind::Coder => "Coder",
            AgentWindowKind::Auditor => "Auditor",
            AgentWindowKind::Reviewer => "Reviewer",
        }
    }

    pub fn saved_sessions_title(self) -> &'static str {
        match self {
            AgentWindowKind::Coder => "Coder saved sessions",
            AgentWindowKind::Auditor => "Auditor saved sessions",
            AgentWindowKind::Reviewer => "Reviewer saved sessions",
        }
    }

    pub fn id_prefix(self) -> &'static str {
        match self {
            AgentWindowKind::Coder => "coder",
            AgentWindowKind::Auditor => "auditor",
            AgentWindowKind::Reviewer => "reviewer",
        }
    }

    pub fn empty_message(self) -> &'static str {
        match self {
            AgentWindowKind::Coder => {
                "No coder sessions yet. Start a new session to describe a task."
            }
            AgentWindowKind::Auditor => {
                "No audits yet. Start a new audit to scan a revision or diff."
            }
            AgentWindowKind::Reviewer => {
                "No reviews yet. Review a merge request, commit, or branch compare to open one here."
            }
        }
    }

    pub(super) fn allows_new_session(self) -> bool {
        matches!(self, AgentWindowKind::Coder | AgentWindowKind::Auditor)
    }
}

pub struct AgentWindowState {
    pub kind: AgentWindowKind,
    pub open: bool,
    pub sessions: Vec<AgentSession>,
    pub active: Option<usize>,
    pub dock: DockState<AgentKey>,
    next_key: u64,
    pub saved_sessions: Vec<SessionSummary>,
    pub saved_open: bool,
    pub saved_generation: u64,
    pub pending_delete: Option<String>,
    pub saved_status: String,
    pub saved_repo: Option<RepoId>,
    pub open_repos: Vec<RepoInfo>,
    pub repos: Vec<RepoInfo>,
    pub notice: String,
    pub maximize: DialogMaximize,
    /// Repositories whose backend agent jobs were already requested this run,
    /// so opening the window does not recreate tabs on every frame.
    requested_coder_repos: std::collections::HashSet<RepoId>,
}

impl Default for AgentWindowState {
    fn default() -> Self {
        Self {
            kind: AgentWindowKind::default(),
            open: false,
            sessions: Vec::new(),
            active: None,
            dock: DockState::new(Vec::new()),
            next_key: 0,
            saved_sessions: Vec::new(),
            saved_open: false,
            saved_generation: 0,
            pending_delete: None,
            saved_status: String::new(),
            saved_repo: None,
            open_repos: Vec::new(),
            repos: Vec::new(),
            notice: String::new(),
            maximize: DialogMaximize::default(),
            requested_coder_repos: std::collections::HashSet::new(),
        }
    }
}

#[derive(Default)]
pub struct AgentWindowResponse {
    pub refresh_sessions: bool,
    pub sessions_repo: Option<RepoId>,
    pub open_saved_session: Option<SessionSummary>,
    pub delete_saved_session: Option<SessionSummary>,
    pub close_sessions: Vec<AgentKey>,
    pub session_actions: Vec<(usize, ReviewerAction)>,
    pub coding_actions: Vec<(AgentKey, CoderAction)>,
    pub auditor_actions: Vec<(AgentKey, AuditorAction)>,
    /// Request the backend agent jobs for this repo so each can be shown as
    /// its own tab.
    pub load_coder_jobs: Option<RepoId>,
    pub changed: bool,
}

impl AgentWindowState {
    pub fn coder() -> Self {
        Self {
            kind: AgentWindowKind::Coder,
            ..Self::default()
        }
    }

    pub fn auditor() -> Self {
        Self {
            kind: AgentWindowKind::Auditor,
            ..Self::default()
        }
    }

    pub fn reviewer() -> Self {
        Self {
            kind: AgentWindowKind::Reviewer,
            ..Self::default()
        }
    }

    pub(super) fn save_dialog_id(&self) -> egui::Id {
        egui::Id::unique(("centola-saved-sessions", self.kind.id_prefix()))
    }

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

    pub fn add_session(&mut self, session: AgentSession) {
        self.push_session(session);
        self.active = Some(self.sessions.len() - 1);
        self.sync_dock_active();
        self.open = true;
    }

    /// Push a session and its dock tab without changing the active tab or
    /// opening the window.
    fn push_session(&mut self, mut session: AgentSession) -> AgentKey {
        let key = self.alloc_key();
        session.id = key;
        self.sessions.push(session);
        self.dock.main_surface_mut().push_to_first_leaf(key);
        if self.active.is_none() {
            self.active = Some(self.sessions.len() - 1);
        }
        key
    }

    /// Add a new implementation session, or focus an existing tab that already
    /// owns the restored agent job.
    pub fn add_coder_session(&mut self, repo: RepoId, job: Option<AgentJob>) -> AgentKey {
        self.add_job_session(
            repo,
            job,
            |window, repo, job| window.coder_job_session_index(repo, &job.id),
            |repo, job| match job {
                Some(job) => AgentSession::new_coder_with_job(repo, job),
                None => AgentSession::new_coder(repo),
            },
        )
    }

    pub fn add_auditor_session(&mut self, repo: RepoId, job: Option<AuditJob>) -> AgentKey {
        self.add_job_session(
            repo,
            job,
            |window, repo, job| window.auditor_job_session_index(repo, job.id.as_str()),
            |repo, job| match job {
                Some(job) => AgentSession::new_auditor_with_job(repo, job),
                None => AgentSession::new_auditor(repo),
            },
        )
    }

    fn add_job_session<J>(
        &mut self,
        repo: RepoId,
        job: Option<J>,
        existing: impl FnOnce(&Self, RepoId, &J) -> Option<usize>,
        create: impl FnOnce(RepoId, Option<J>) -> AgentSession,
    ) -> AgentKey {
        self.notice.clear();
        if let Some(job) = job.as_ref()
            && let Some(index) = existing(self, repo, job)
        {
            self.set_active_index(index);
            self.open = true;
            return self.sessions[index].id;
        }
        self.add_session(create(repo, job));
        self.sessions
            .last()
            .map(|session| session.id)
            .unwrap_or_default()
    }

    fn auditor_job_session_index(&self, repo: RepoId, job_id: &str) -> Option<usize> {
        self.sessions.iter().position(|session| {
            session.repo == repo
                && session
                    .auditor
                    .as_ref()
                    .is_some_and(|auditor| auditor.job_id() == Some(job_id))
        })
    }

    fn coder_job_session_index(&self, repo: RepoId, job_id: &str) -> Option<usize> {
        self.sessions.iter().position(|session| {
            session.repo == repo
                && session
                    .coder
                    .as_ref()
                    .is_some_and(|agent| agent.jobs.iter().any(|job| job.id == job_id))
        })
    }

    /// Give every backend agent job its own tab. Existing tabs are refreshed in
    /// place, and an empty sponsor tab (the one that triggered the load) is
    /// reused for the first job instead of leaving a stray draft behind.
    pub fn sync_coder_jobs(
        &mut self,
        repo: RepoId,
        jobs: &[AgentJob],
        sponsor: Option<AgentKey>,
    ) -> bool {
        let mut changed = false;
        let mut sponsor = sponsor.filter(|key| {
            self.index_of_key(*key).is_some_and(|index| {
                self.sessions[index].repo == repo
                    && self.sessions[index]
                        .coder
                        .as_ref()
                        .is_some_and(|agent| agent.jobs.is_empty())
            })
        });
        for job in jobs {
            if let Some(index) = self.coder_job_session_index(repo, &job.id) {
                changed |= Self::set_single_job(&mut self.sessions[index], job);
                continue;
            }
            if let Some(key) = sponsor.take()
                && let Some(index) = self.index_of_key(key)
            {
                changed |= Self::set_single_job(&mut self.sessions[index], job);
                continue;
            }
            let session = AgentSession::new_coder_with_job(repo, job.clone());
            self.push_session(session);
            changed = true;
        }
        if changed {
            self.sync_dock_active();
        }
        changed
    }

    fn set_single_job(session: &mut AgentSession, job: &AgentJob) -> bool {
        let Some(agent) = session.coder.as_mut() else {
            return false;
        };
        let same_job = agent.jobs.len() == 1 && agent.jobs[0].id == job.id;
        let changed = !same_job || agent.jobs[0] != *job;
        agent.jobs = vec![job.clone()];
        agent.selected = Some(job.id.clone());
        agent.loaded = true;
        if !same_job {
            agent.prompts.clear();
            agent.history.clear();
            agent.panel = crate::agent::CoderPanel::Conversation;
            agent.diff = None;
            agent.diff_for = None;
        }
        changed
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

    pub fn has_running_reviewer(&self) -> bool {
        self.sessions
            .iter()
            .any(|session| session.running_job_id().is_some())
    }

    pub fn has_running_coder(&self) -> bool {
        self.sessions
            .iter()
            .any(|session| session.coder.as_ref().is_some_and(CoderState::is_busy))
    }

    pub fn has_running_auditor(&self) -> bool {
        self.sessions
            .iter()
            .any(|session| session.auditor.as_ref().is_some_and(AuditorState::is_busy))
    }

    pub(super) fn open_repo_entries(&self) -> Vec<(RepoId, String)> {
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
        ai: &PublicAiSettings,
    ) -> Option<SessionAction> {
        let kind = self.kind;
        let action_bar_width = agent_action_bar_width(kind);
        let reserve = agent_wants_arrows(
            ui,
            &self.dock,
            &self.sessions,
            AGENT_TAB_SPACING,
            AGENT_TAB_GUTTER,
            action_bar_width,
        )
        .unwrap_or(false);
        let mut dock = std::mem::replace(&mut self.dock, DockState::new(Vec::new()));
        let order_before: Vec<AgentKey> = dock.main_surface().tabs().copied().collect();
        let active_before = self.active;
        let palette = *theme::active_palette(ui);
        let repos = self.open_repo_entries();
        let (actions, coding_actions, auditor_actions) = {
            let mut viewer = AgentDockViewer {
                kind,
                sessions: &mut self.sessions,
                active: &mut self.active,
                diff,
                actions: Vec::new(),
                coding_actions: Vec::new(),
                auditor_actions: Vec::new(),
                palette,
                repos: &repos,
                ai,
            };
            DockArea::new(&mut dock)
                .id(egui::Id::unique(("agent-session-dock", kind.id_prefix())))
                .style(agent_dock_style(ui, reserve, kind))
                .allowed_splits(AllowedSplits::None)
                .show_add_buttons(false)
                .show_add_popup(false)
                .show_close_buttons(true)
                .show_leaf_close_all_buttons(false)
                .show_leaf_collapse_buttons(false)
                .hidable_tab_bars(false)
                .tab_context_menus(false)
                .show_inside(ui, &mut viewer);
            (
                std::mem::take(&mut viewer.actions),
                std::mem::take(&mut viewer.coding_actions),
                std::mem::take(&mut viewer.auditor_actions),
            )
        };
        self.dock = dock;
        agent_tab_arrows(
            ui,
            &mut self.dock,
            &self.sessions,
            reserve,
            kind,
            action_bar_width,
        );
        let action = agent_action_buttons(ui, &self.dock, kind, reserve);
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
        response.auditor_actions.extend(auditor_actions);
        action
    }

    pub fn top_bar_actions_width(
        &self,
        ui: &egui::Ui,
        ai: &PublicAiSettings,
        compact: bool,
    ) -> f32 {
        if self.saved_open {
            return 0.0;
        }
        self.active
            .and_then(|index| self.sessions.get(index))
            .map(|session| session.top_bar_actions_width(ui, ai, compact))
            .unwrap_or(0.0)
    }

    pub fn show_top_bar_actions(
        &mut self,
        ui: &mut egui::Ui,
        ai: &PublicAiSettings,
        compact: bool,
    ) -> AgentWindowResponse {
        let mut response = AgentWindowResponse::default();
        if self.saved_open {
            return response;
        }
        let Some(index) = self.active else {
            return response;
        };
        let Some(session) = self.sessions.get_mut(index) else {
            return response;
        };
        if session.is_implementation() {
            let actions = session.show_coder_actions(ui, compact);
            response
                .coding_actions
                .extend(actions.into_iter().map(|action| (session.id, action)));
        } else if session.is_auditor() {
            let actions = session.show_auditor_actions(ui, compact);
            response
                .auditor_actions
                .extend(actions.into_iter().map(|action| (session.id, action)));
        } else {
            let actions = session.show_review_actions(ui, ai, compact);
            response
                .session_actions
                .extend(actions.into_iter().map(|action| (index, action)));
        }
        response
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        diff: &mut DiffViewer,
        active_repo: Option<RepoId>,
        ai: &PublicAiSettings,
    ) -> AgentWindowResponse {
        let rect = ctx.content_rect();
        egui::Area::new(egui::Id::unique((
            "centola-agent-page",
            self.kind.id_prefix(),
        )))
        .order(egui::Order::Background)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            ui.set_min_size(rect.size());
            self.show_page(ui, diff, active_repo, ai)
        })
        .inner
    }

    pub fn show_page(
        &mut self,
        ui: &mut egui::Ui,
        diff: &mut DiffViewer,
        active_repo: Option<RepoId>,
        ai: &PublicAiSettings,
    ) -> AgentWindowResponse {
        let mut response = AgentWindowResponse::default();
        let kind = self.kind;
        if kind == AgentWindowKind::Coder
            && let Some(repo) = active_repo
            && self.requested_coder_repos.insert(repo)
        {
            response.load_coder_jobs = Some(repo);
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

        let palette = theme::active_palette(ui);
        let active = if self.saved_open { None } else { self.active };
        let status = if self.saved_open && !self.saved_status.is_empty() {
            self.saved_status.clone()
        } else {
            active
                .and_then(|index| self.sessions.get(index))
                .map(AgentSession::status_line)
                .unwrap_or_else(|| self.notice.clone())
        };
        let status_is_error = active
            .and_then(|index| self.sessions.get(index))
            .is_some_and(AgentSession::status_is_error);
        let mut log_action = None;
        egui::Panel::bottom(("centola-session-status", kind.id_prefix()))
            .frame(crate::widgets::controls::status_bar_frame(palette))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                crate::widgets::controls::status_bar_row(ui, |ui| {
                    egui::Sides::new()
                        .height(crate::widgets::controls::STATUS_BAR_CONTENT_HEIGHT)
                        .shrink_left()
                        .truncate()
                        .show(
                            ui,
                            |ui| {
                                let text = if status.is_empty() { "Ready" } else { &status };
                                let color = if status_is_error {
                                    palette.danger
                                } else {
                                    palette.text_muted
                                };
                                ui.label(
                                    egui::RichText::new(text)
                                        .font(egui::FontId::new(
                                            theme::STATUS_FONT_SIZE,
                                            theme::monospace_family(),
                                        ))
                                        .color(color),
                                );
                            },
                            |ui| {
                                if let Some(index) = active
                                    && let Some(session) = self.sessions.get(index)
                                {
                                    log_action = session.show_model_log(ui);
                                }
                            },
                        );
                });
            });
        if let Some(action) = log_action {
            match action {
                SessionLogAction::Reviewer(action) => {
                    if let Some(index) = active {
                        response.session_actions.push((index, action));
                    }
                }
                SessionLogAction::Coder(key, action) => {
                    response.coding_actions.push((key, action));
                }
                SessionLogAction::Auditor(key, action) => {
                    response.auditor_actions.push((key, action));
                }
            }
        }
        let menu_action = if self.sessions.is_empty() {
            let style = agent_dock_style(ui, false, kind);
            let bar_height = style.tab_bar.height.max(0.0);
            let bar = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), bar_height),
                egui::Sense::hover(),
            );
            ui.painter()
                .rect_filled(bar.0, style.tab_bar.corner_radius, style.tab_bar.bg_fill);
            let width = agent_action_bar_width(kind);
            let bar_top = style.tab_bar.inner_margin.top as f32;
            let bar_content_height = (bar_height
                - style.tab_bar.inner_margin.top as f32
                - style.tab_bar.inner_margin.bottom as f32)
                .max(0.0);
            let actions_rect = egui::Rect::from_min_max(
                egui::pos2(
                    bar.0.max.x - AGENT_ACTION_EDGE_PADDING - width,
                    bar.0.min.y + bar_top,
                ),
                egui::pos2(
                    bar.0.max.x - AGENT_ACTION_EDGE_PADDING,
                    bar.0.min.y + bar_top + bar_content_height,
                ),
            );
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(actions_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center))
                    .id_salt(("agent-session-empty-actions", kind.id_prefix())),
            );
            child.spacing_mut().item_spacing = egui::vec2(AGENT_ACTION_GAP, 0.0);
            let action = session_icon_buttons(&mut child, kind);
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    left: 8,
                    right: 8,
                    top: 8,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    ui.weak(kind.empty_message());
                    ui.set_min_height(ui.available_height());
                });
            action
        } else {
            self.show_session_dock(ui, diff, &mut response, ai)
        };
        match menu_action {
            Some(SessionAction::NewSession) if kind.allows_new_session() => {
                let repo = active_repo
                    .or(self.saved_repo)
                    .or_else(|| self.open_repos.first().map(|repo| repo.id));
                if let Some(repo) = repo {
                    match kind {
                        AgentWindowKind::Auditor => {
                            self.add_auditor_session(repo, None);
                        }
                        _ => {
                            self.add_coder_session(repo, None);
                        }
                    }
                } else {
                    self.notice = "Open a repository first.".to_owned();
                }
            }
            Some(SessionAction::NewSession) => {}
            Some(SessionAction::RestorePrevious) => {
                self.saved_open = true;
                self.saved_generation = self.saved_generation.wrapping_add(1);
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
            None => {}
        }
        if self.saved_open {
            show_saved_sessions_dialog(ui.ctx(), self, &mut response);
        }
        response
    }
}

/// Width of the reserved strips at both ends of a session tab bar when the
/// session tabs overflow. Arrows are drawn inside these strips, so they never
/// cover a tab.
pub(super) const AGENT_TAB_GUTTER: f32 = crate::workspace::SIDEBAR_TAB_GUTTER as f32;
pub(super) const AGENT_TAB_SPACING: f32 = 4.0;
/// Blank lead-in reserved for the busy spinner so the tab title never shifts
/// when a review starts or stops.
pub(super) const AGENT_TAB_SPINNER_SLOT: &str = "      ";
/// Width reserved by `egui_dock` for the tab close button.
pub(super) const AGENT_TAB_CLOSE_SLOT: f32 = 24.0;

/// Tab caption for a session, reserving room for the spinner while a review is
/// running. The same string is used for measuring and rendering, so the tab
/// width stays stable.
pub(super) fn agent_tab_label(session: &AgentSession) -> String {
    if session.is_busy() {
        format!("{AGENT_TAB_SPINNER_SLOT}{}", session.tab_label())
    } else {
        session.tab_label()
    }
}

/// Whether the agent session tabs overflow and can fit the reserved arrow
/// gutters. Returns `None` until the dock has been laid out at least once.
pub(super) fn agent_wants_arrows(
    ui: &egui::Ui,
    dock: &DockState<AgentKey>,
    sessions: &[AgentSession],
    spacing: f32,
    gutter: f32,
    right_inset: f32,
) -> Option<bool> {
    crate::widgets::controls::tab_wants_arrows(
        ui,
        dock,
        spacing,
        gutter,
        right_inset,
        |_| true,
        |ui, tabs, spacing| agent_content_width(ui, sessions, tabs, spacing),
    )
}

pub(super) fn agent_content_width(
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
pub(super) fn agent_tab_arrows(
    ui: &mut egui::Ui,
    dock: &mut DockState<AgentKey>,
    sessions: &[AgentSession],
    reserve: bool,
    kind: AgentWindowKind,
    right_inset: f32,
) {
    let style = agent_dock_style(ui, reserve, kind);
    crate::widgets::controls::paint_tab_arrows(
        ui,
        dock,
        &style,
        reserve,
        AGENT_TAB_GUTTER,
        right_inset,
        |position| egui::Id::unique(("agent-tabs", kind.id_prefix(), position)),
        "Scroll agent tabs left",
        "Scroll agent tabs right",
        |_| true,
        |ui, tabs, spacing| agent_content_width(ui, sessions, tabs, spacing),
    );
}

fn agent_action_buttons(
    ui: &mut egui::Ui,
    dock: &DockState<AgentKey>,
    kind: AgentWindowKind,
    reserve: bool,
) -> Option<SessionAction> {
    let style = agent_dock_style(ui, reserve, kind);
    let bar_top = style.tab_bar.inner_margin.top as f32;
    let bar_height = (style.tab_bar.height
        - style.tab_bar.inner_margin.top as f32
        - style.tab_bar.inner_margin.bottom as f32)
        .max(0.0);
    let width = agent_action_bar_width(kind);
    let mut action = None;
    for (position, node) in dock.main_surface().iter().enumerate() {
        let egui_dock::Node::Leaf(leaf) = node else {
            continue;
        };
        if leaf.tab_bar_hidden || leaf.rect.width() <= 0.0 {
            continue;
        }
        let top = leaf.rect.min.y + bar_top;
        let rect = egui::Rect::from_min_max(
            egui::pos2(leaf.rect.max.x - AGENT_ACTION_EDGE_PADDING - width, top),
            egui::pos2(
                leaf.rect.max.x - AGENT_ACTION_EDGE_PADDING,
                top + bar_height,
            ),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center))
                .id_salt(("agent-session-actions", kind.id_prefix(), position)),
        );
        child.spacing_mut().item_spacing = egui::vec2(AGENT_ACTION_GAP, 0.0);
        if let Some(clicked) = session_icon_buttons(&mut child, kind) {
            action = Some(clicked);
        }
    }
    action
}

/// Dock styling for agent session tabs, sharing the Git repository tab style.
pub(super) fn agent_dock_style(
    ui: &egui::Ui,
    reserve_tab_arrows: bool,
    kind: AgentWindowKind,
) -> egui_dock::Style {
    let mut style = crate::workspace::repo_dock_style(ui, reserve_tab_arrows);
    style.tab_bar.inner_margin.right += agent_action_bar_width(kind).ceil() as i8;
    style
}

pub(super) struct AgentDockViewer<'a> {
    kind: AgentWindowKind,
    sessions: &'a mut Vec<AgentSession>,
    active: &'a mut Option<usize>,
    diff: &'a mut DiffViewer,
    actions: Vec<(usize, ReviewerAction)>,
    coding_actions: Vec<(AgentKey, CoderAction)>,
    auditor_actions: Vec<(AgentKey, AuditorAction)>,
    palette: theme::Palette,
    repos: &'a [(RepoId, String)],
    ai: &'a PublicAiSettings,
}

impl TabViewer for AgentDockViewer<'_> {
    type Tab = AgentKey;

    fn id(&mut self, tab: &mut Self::Tab) -> egui::Id {
        egui::Id::unique(("agent-session", self.kind.id_prefix(), tab.0))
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
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: 8,
                right: 8,
                top: 0,
                bottom: 0,
            })
            .show(ui, |ui| {
                if self.sessions[index].is_auditor() {
                    let repo = self.sessions[index].repo;
                    let actions = {
                        let session = &mut self.sessions[index];
                        if let Some(auditor) = session.auditor.as_mut() {
                            auditor.show(ui, repo, self.ai)
                        } else {
                            Vec::new()
                        }
                    };
                    let status = self.sessions[index]
                        .auditor
                        .as_ref()
                        .map(|auditor| auditor.status.clone())
                        .unwrap_or_default();
                    self.sessions[index].status = status;
                    self.auditor_actions
                        .extend(actions.into_iter().map(|action| (*tab, action)));
                    return;
                }
                if self.sessions[index].is_implementation() {
                    let repos = self.repos;
                    let actions = {
                        let session = &mut self.sessions[index];
                        if let Some(agent) = session.coder.as_mut() {
                            agent.show_session(ui, true, self.ai, &mut session.repo, repos)
                        } else {
                            Vec::new()
                        }
                    };
                    let status = self.sessions[index]
                        .coder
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
            });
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
pub(super) fn paint_agent_tab_spinner(
    response: &egui::Response,
    label: &str,
    palette: theme::Palette,
) {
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

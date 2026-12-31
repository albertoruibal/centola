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

    pub fn empty_title(self) -> &'static str {
        match self {
            AgentWindowKind::Coder => "No coder sessions yet.",
            AgentWindowKind::Auditor => "No audits yet.",
            AgentWindowKind::Reviewer => "No reviews yet.",
        }
    }

    pub fn empty_body(self) -> &'static str {
        match self {
            AgentWindowKind::Coder => "Start a new session to describe a task.",
            AgentWindowKind::Auditor => "Start a new audit to scan a revision or diff.",
            AgentWindowKind::Reviewer => {
                "Review a merge request, commit, or branch compare to open one here."
            }
        }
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
    pub saved_status: StatusMessage,
    pub saved_repo: Option<RepoId>,
    pub open_repos: Vec<RepoInfo>,
    pub repos: Vec<RepoInfo>,
    pub audit_instructions: String,
    pub notice: StatusMessage,
    pub maximize: DialogMaximize,
    pub save_opened_frame: Option<u64>,
    pub save_just_opened: bool,
    /// Repositories whose backend agent jobs were already requested this run,
    /// so opening the window does not recreate tabs on every frame.
    requested_coder_repos: std::collections::HashSet<RepoId>,
    prompt_focus_pending: bool,
    /// The "Enable VNC viewer tab" coder setting, mirrored for the VNC tab.
    pub vnc_enabled: bool,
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
            saved_status: StatusMessage::default(),
            saved_repo: None,
            open_repos: Vec::new(),
            repos: Vec::new(),
            audit_instructions: git_centola_types::AuditRule::default().instructions,
            notice: StatusMessage::default(),
            maximize: DialogMaximize::default(),
            save_opened_frame: None,
            save_just_opened: false,
            requested_coder_repos: std::collections::HashSet::new(),
            prompt_focus_pending: false,
            vnc_enabled: false,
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
    pub fn request_prompt_focus(&mut self) {
        self.prompt_focus_pending = true;
    }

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
        // A session closed in the coder web interface (discarded or deleted)
        // disappears from the backend job list, so drop its desktop tab too.
        // Draft tabs with no job yet are kept, and sessions from other repos
        // are never touched.
        let stale: Vec<usize> = self
            .sessions
            .iter()
            .enumerate()
            .filter_map(|(index, session)| {
                if session.repo != repo {
                    return None;
                }
                let agent = session.coder.as_ref()?;
                if agent.jobs.is_empty() {
                    return None;
                }
                let listed = agent
                    .jobs
                    .iter()
                    .any(|job| jobs.iter().any(|candidate| candidate.id == job.id));
                (!listed).then_some(index)
            })
            .collect();
        for index in stale.into_iter().rev() {
            self.remove_session(index);
            changed = true;
        }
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

    pub fn move_session_to(&mut self, key: AgentKey, target_position: usize) -> bool {
        let mut order = self.session_order();
        let Some(from) = order.iter().position(|candidate| *candidate == key) else {
            return false;
        };
        let target = target_position.min(order.len().saturating_sub(1));
        if from == target {
            return false;
        }
        let key = order.remove(from);
        order.insert(target, key);
        self.dock = DockState::new(order);
        self.sync_dock_active();
        true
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

    fn persisted_session_id<'a>(&self, session: &'a AgentSession) -> Option<&'a str> {
        match self.kind {
            AgentWindowKind::Reviewer => session.job_id(),
            AgentWindowKind::Coder => session
                .coder
                .as_ref()
                .and_then(|agent| agent.selected_job().or_else(|| agent.jobs.last()))
                .map(|job| job.id.as_str()),
            AgentWindowKind::Auditor => session.auditor.as_ref().and_then(AuditorState::job_id),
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
            let Some(session_id) = self.persisted_session_id(session) else {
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
    ) {
        let kind = self.kind;
        for node in self.dock.main_surface_mut().iter_mut() {
            if let egui_dock::Node::Leaf(leaf) = node {
                leaf.tab_bar_hidden = true;
            }
        }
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
                vnc_enabled: self.vnc_enabled,
            };
            DockArea::new(&mut dock)
                .id(egui::Id::unique(("agent-session-dock", kind.id_prefix())))
                .style(agent_dock_style(ui, kind))
                .allowed_splits(AllowedSplits::None)
                .show_add_buttons(false)
                .show_add_popup(false)
                .show_close_buttons(false)
                .show_leaf_close_all_buttons(false)
                .show_leaf_collapse_buttons(false)
                .hidable_tab_bars(true)
                .tab_context_menus(false)
                .show_inside(ui, &mut viewer);
            (
                std::mem::take(&mut viewer.actions),
                std::mem::take(&mut viewer.coding_actions),
                std::mem::take(&mut viewer.auditor_actions),
            )
        };
        self.dock = dock;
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
        if kind == AgentWindowKind::Coder && self.active != active_before {
            self.request_prompt_focus();
        }
        response.session_actions.extend(actions);
        response.coding_actions.extend(coding_actions);
        response.auditor_actions.extend(auditor_actions);
    }

    pub fn top_bar_actions_width(&self, ui: &egui::Ui, compact: bool) -> f32 {
        if self.saved_open {
            return 0.0;
        }
        self.active
            .and_then(|index| self.sessions.get(index))
            .map(|session| session.top_bar_actions_width(ui, compact))
            .unwrap_or(0.0)
    }

    pub fn show_top_bar_actions(
        &mut self,
        ui: &mut egui::Ui,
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
            let actions = session.show_review_actions(ui, compact);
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

        if kind == AgentWindowKind::Coder
            && self.prompt_focus_pending
            && let Some(agent) = self
                .active
                .and_then(|index| self.sessions.get_mut(index))
                .and_then(|session| session.coder.as_mut())
        {
            agent.request_prompt_focus();
            self.prompt_focus_pending = false;
        }
        let palette = theme::active_palette(ui);
        let active = if self.saved_open { None } else { self.active };
        let status = if self.saved_open && !self.saved_status.is_empty() {
            self.saved_status.clone()
        } else {
            active
                .and_then(|index| self.sessions.get(index))
                .map(|session| session.status_message().clone())
                .unwrap_or_else(|| self.notice.clone())
        };
        let mut log_action = None;
        crate::widgets::controls::show_status_bar_panel(
            ui,
            egui::Panel::bottom(("centola-session-status", kind.id_prefix())),
            palette,
            |ui| {
                ui.set_min_width(ui.available_width());
                crate::widgets::controls::status_bar_row(ui, |ui| {
                    egui::Sides::new()
                        .height(crate::widgets::controls::STATUS_BAR_CONTENT_HEIGHT)
                        .shrink_left()
                        .truncate()
                        .show(
                            ui,
                            |ui| {
                                let status = if status.is_empty() {
                                    StatusMessage::info("Ready")
                                } else {
                                    status
                                };
                                crate::widgets::controls::status_message(ui, &status);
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
            },
        );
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
        if self.sessions.is_empty() {
            crate::widgets::controls::centered_empty_state(
                ui,
                ("agent-session-empty-message", kind.id_prefix()),
                kind.empty_title(),
                kind.empty_body(),
            );
        } else {
            self.show_session_dock(ui, diff, &mut response, ai);
        }
        if self.saved_open {
            show_saved_sessions_dialog(ui.ctx(), self, &mut response);
        }
        response
    }
}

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

/// Dock styling for agent session tabs, sharing the Git repository tab style.
pub(super) fn agent_dock_style(ui: &egui::Ui, _kind: AgentWindowKind) -> egui_dock::Style {
    let mut style = crate::workspace::repo_dock_style(ui, false);
    style.buttons.show_tab_bar_size = 0.0;
    style.buttons.show_tab_bar_color = egui::Color32::TRANSPARENT;
    style.buttons.show_tab_bar_active_color = egui::Color32::TRANSPARENT;
    style.tab.tab_body.hidden_tab_bar_drag_height = Some(0.0);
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
    vnc_enabled: bool,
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
        egui::text::LayoutJob::single_section(
            agent_tab_label(session),
            egui::TextFormat {
                font_id: crate::workspace::tab_font(),
                color: egui::Color32::PLACEHOLDER,
                ..Default::default()
            },
        )
        .into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        let Some(index) = self.sessions.iter().position(|session| session.id == *tab) else {
            return;
        };
        *self.active = Some(index);
        if self.sessions[index].is_auditor() {
            let repos = self.repos;
            let actions = {
                let session = &mut self.sessions[index];
                if let Some(auditor) = session.auditor.as_mut() {
                    auditor.show(ui, &mut session.repo, repos, self.ai)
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
            let vnc_enabled = self.vnc_enabled;
            let actions = {
                let session = &mut self.sessions[index];
                if let Some(agent) = session.coder.as_mut() {
                    agent.vnc_enabled = vnc_enabled;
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
        let actions = self.sessions[index].show(ui, self.diff, self.ai);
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
    let font_id = crate::workspace::tab_font();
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

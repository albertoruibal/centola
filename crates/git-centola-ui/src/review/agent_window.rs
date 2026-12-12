use super::*;

/// The two independent Centola session windows. The coder hosts coding-agent
/// jobs, the reviewer hosts AI code reviews.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentWindowKind {
    Coder,
    #[default]
    Reviewer,
}

impl AgentWindowKind {
    pub fn title(self) -> &'static str {
        match self {
            AgentWindowKind::Coder => "Centola Coder",
            AgentWindowKind::Reviewer => "Centola Reviewer",
        }
    }

    pub fn id_prefix(self) -> &'static str {
        match self {
            AgentWindowKind::Coder => "coder",
            AgentWindowKind::Reviewer => "reviewer",
        }
    }

    pub fn empty_message(self) -> &'static str {
        match self {
            AgentWindowKind::Coder => {
                "No agent sessions yet. Start a new session to describe a task."
            }
            AgentWindowKind::Reviewer => {
                "No reviews yet. Review a merge request, commit, or branch compare to open one here."
            }
        }
    }

    pub(super) fn allows_new_session(self) -> bool {
        matches!(self, AgentWindowKind::Coder)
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
    requested_agent_repos: std::collections::HashSet<RepoId>,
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
            requested_agent_repos: std::collections::HashSet::new(),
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
    pub session_actions: Vec<(usize, ReviewAction)>,
    pub coding_actions: Vec<(AgentKey, CodingAgentAction)>,
    /// Request the backend agent jobs for this repo so each can be shown as
    /// its own tab.
    pub load_agent_jobs: Option<RepoId>,
    pub changed: bool,
}

impl AgentWindowState {
    pub fn coder() -> Self {
        Self {
            kind: AgentWindowKind::Coder,
            ..Self::default()
        }
    }

    pub fn reviewer() -> Self {
        Self {
            kind: AgentWindowKind::Reviewer,
            ..Self::default()
        }
    }

    fn area_id(&self) -> egui::Id {
        egui::Id::unique(("centola-session-window", self.kind.id_prefix()))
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
    pub fn add_agent_session(&mut self, repo: RepoId, job: Option<AgentJob>) -> AgentKey {
        self.notice.clear();
        if let Some(job) = job.as_ref()
            && let Some(index) = self.agent_job_session_index(repo, &job.id)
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

    fn agent_job_session_index(&self, repo: RepoId, job_id: &str) -> Option<usize> {
        self.sessions.iter().position(|session| {
            session.repo == repo
                && session
                    .agent
                    .as_ref()
                    .is_some_and(|agent| agent.jobs.iter().any(|job| job.id == job_id))
        })
    }

    /// Give every backend agent job its own tab. Existing tabs are refreshed in
    /// place, and an empty sponsor tab (the one that triggered the load) is
    /// reused for the first job instead of leaving a stray draft behind.
    pub fn sync_agent_jobs(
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
                        .agent
                        .as_ref()
                        .is_some_and(|agent| agent.jobs.is_empty())
            })
        });
        for job in jobs {
            if let Some(index) = self.agent_job_session_index(repo, &job.id) {
                changed |= Self::set_single_job(&mut self.sessions[index], job);
                continue;
            }
            if let Some(key) = sponsor.take()
                && let Some(index) = self.index_of_key(key)
            {
                changed |= Self::set_single_job(&mut self.sessions[index], job);
                continue;
            }
            let session = AgentSession::new_agent_with_job(repo, job.clone());
            self.push_session(session);
            changed = true;
        }
        if changed {
            self.sync_dock_active();
        }
        changed
    }

    fn set_single_job(session: &mut AgentSession, job: &AgentJob) -> bool {
        let Some(agent) = session.agent.as_mut() else {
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
            agent.panel = crate::coding_agent::CodingAgentPanel::Conversation;
            agent.diff = None;
            agent.diff_for = None;
        }
        changed
    }

    /// Remove a session selected by its stable key.
    pub fn remove_session_by_key(&mut self, key: AgentKey) -> bool {
        let Some(index) = self.index_of_key(key) else {
            return false;
        };
        self.remove_session(index);
        true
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

    pub fn has_running_agent(&self) -> bool {
        self.sessions.iter().any(|session| {
            session
                .agent
                .as_ref()
                .is_some_and(CodingAgentState::is_busy)
        })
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
        let repos = self.open_repo_entries();
        let kind = self.kind;
        let (open_saved, new_session, actions, coding_actions) = {
            let mut viewer = AgentDockViewer {
                kind,
                sessions: &mut self.sessions,
                active: &mut self.active,
                diff,
                actions: Vec::new(),
                coding_actions: Vec::new(),
                palette,
                repos: &repos,
                open_saved: false,
                new_session: false,
            };
            DockArea::new(&mut dock)
                .id(egui::Id::unique(("agent-session-dock", kind.id_prefix())))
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
        agent_tab_arrows(ui, &mut self.dock, &self.sessions, reserve, kind);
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
        let kind = self.kind;
        let area_id = self.area_id();
        if kind == AgentWindowKind::Coder
            && let Some(repo) = active_repo
            && self.requested_agent_repos.insert(repo)
        {
            response.load_agent_jobs = Some(repo);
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
        let pending_drag_id = area_id.with("header-drag");
        let pending_drag = ctx
            .data_mut(|data| data.remove_temp::<egui::Vec2>(pending_drag_id))
            .unwrap_or_default();
        if pending_drag != egui::Vec2::ZERO
            && let Some(mut state) = egui::AreaState::load(ctx, area_id)
        {
            state.set_left_top_pos(state.left_top_pos() + pending_drag);
            ctx.memory_mut(|memory| {
                memory
                    .areas_mut()
                    .set_state(egui::LayerId::new(egui::Order::Middle, area_id), state);
            });
        }

        self.maximize.toggle_on_title_double_click(ctx);
        let force_rect = self.maximize.take_force_rect();
        let maximized = self.maximize.is_maximized();
        let mut open = true;
        let base_pos = ctx.content_rect().center() - egui::vec2(500.0, 350.0);
        let default_pos = match kind {
            AgentWindowKind::Coder => base_pos - egui::vec2(28.0, 28.0),
            AgentWindowKind::Reviewer => base_pos,
        };
        let window_name = match kind {
            AgentWindowKind::Coder => "centola coder window",
            AgentWindowKind::Reviewer => "centola reviewer window",
        };
        let mut window = egui::Window::new(window_name)
            .id(area_id)
            .title_bar(false)
            .collapsible(false)
            .movable(false)
            .resizable(!maximized)
            .constrain(force_rect.is_none())
            .default_size(egui::vec2(1000.0, 700.0))
            .default_pos(default_pos)
            .min_size(egui::vec2(520.0, 380.0));
        if let Some(rect) = force_rect {
            window = window.fixed_rect(rect);
        }
        let window = window.show(ctx, |ui| {
            if maximized {
                let size = ui.available_size();
                ui.set_min_size(size);
            }
            let palette = theme::active_palette(ui);
            let mut controls_rect = egui::Rect::NOTHING;
            let header = ui.horizontal(|ui| {
                let (logo_rect, _) =
                    ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                match kind {
                    AgentWindowKind::Coder => {
                        crate::icons::paint_coder_logo(ui.painter(), logo_rect)
                    }
                    AgentWindowKind::Reviewer => {
                        crate::icons::paint_reviewer_logo(ui.painter(), logo_rect)
                    }
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(kind.title())
                        .font(egui::FontId::new(16.0, theme::semibold_family()))
                        .color(palette.text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close_tooltip = match kind {
                        AgentWindowKind::Coder => "Hide coder window",
                        AgentWindowKind::Reviewer => "Hide reviewer window",
                    };
                    let close =
                        crate::icons::button(ui, crate::icons::Icon::Close, close_tooltip, true);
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
                ui.scope_id()
                    .with(("centola-session-drag", kind.id_prefix())),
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
            egui::Panel::bottom(("centola-session-status", kind.id_prefix()))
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
                                ui.weak(egui::RichText::new("Ready").size(theme::STATUS_FONT_SIZE));
                            } else {
                                ui.weak(egui::RichText::new(&status).size(theme::STATUS_FONT_SIZE));
                            }
                        },
                        |ui| {
                            if let Some((index, session)) = active_session {
                                if session.is_implementation() {
                                    let actions = session.show_footer_agent_actions(ui);
                                    response.coding_actions.extend(
                                        actions.into_iter().map(|action| (session.id, action)),
                                    );
                                } else {
                                    let actions = session.show_footer_actions(ui);
                                    response
                                        .session_actions
                                        .extend(actions.into_iter().map(|action| (index, action)));
                                }
                            }
                        },
                    );
                });
            let menu_action = if self.sessions.is_empty() {
                ui.weak(kind.empty_message());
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
                        action = session_menu(ui, kind);
                    });
                ui.set_min_height(ui.available_height());
                action
            } else {
                self.show_session_dock(ui, diff, &mut response)
            };
            match menu_action {
                Some(SessionMenuAction::NewSession) if kind.allows_new_session() => {
                    let repo = active_repo
                        .or(self.saved_repo)
                        .or_else(|| self.open_repos.first().map(|repo| repo.id));
                    if let Some(repo) = repo {
                        self.add_agent_session(repo, None);
                    } else {
                        self.notice = "Open a repository first.".to_owned();
                    }
                }
                Some(SessionMenuAction::NewSession) => {}
                Some(SessionMenuAction::RestorePrevious) => {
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
        let id = egui::Id::unique(("agent-tabs", kind.id_prefix(), position));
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
pub(super) fn agent_arrow_rects(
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

/// Dock styling for the tabs inside a session dialog: the tab bar and tab
/// bodies use the dialog background so the dock does not punch a canvas-colored
/// hole through the window.
pub(super) fn agent_dock_style(ui: &egui::Ui, reserve_tab_arrows: bool) -> egui_dock::Style {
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

pub(super) struct AgentDockViewer<'a> {
    kind: AgentWindowKind,
    sessions: &'a mut Vec<AgentSession>,
    active: &'a mut Option<usize>,
    diff: &'a mut DiffViewer,
    actions: Vec<(usize, ReviewAction)>,
    coding_actions: Vec<(AgentKey, CodingAgentAction)>,
    palette: theme::Palette,
    repos: &'a [(RepoId, String)],
    open_saved: bool,
    new_session: bool,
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
        let kind = self.kind;
        *self.active = Some(index);
        if self.sessions[index].is_implementation() {
            let repos = self.repos;
            let overlay = self.palette.overlay;
            let actions = {
                let session = &mut self.sessions[index];
                let mut actions = session.show_agent_header(ui);
                // A draft session keeps its task composer pinned to the bottom
                // of the tab; the scrollable body fills the space above it.
                if session
                    .agent
                    .as_ref()
                    .is_some_and(|agent| agent.jobs.is_empty())
                {
                    let repo = &mut session.repo;
                    if let Some(agent) = session.agent.as_mut() {
                        let composer_actions =
                            egui::Panel::bottom(("agent-composer", kind.id_prefix(), tab.0))
                                .resizable(false)
                                .frame(egui::Frame::side_top_panel(ui.style()).fill(overlay))
                                .show(ui, |ui| agent.show_composer(ui, true, repo, repos))
                                .inner;
                        actions.extend(composer_actions);
                    }
                } else if let Some(agent) = session.agent.as_mut() {
                    let composer_actions =
                        egui::Panel::bottom(("agent-follow-up", kind.id_prefix(), tab.0))
                            .resizable(false)
                            .frame(egui::Frame::side_top_panel(ui.style()).fill(overlay))
                            .show(ui, |ui| agent.show_follow_up_composer(ui, true))
                            .inner;
                    actions.extend(composer_actions);
                }
                egui::ScrollArea::vertical()
                    .id_salt(("agent-session-body", kind.id_prefix(), tab.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(agent) = session.agent.as_mut() {
                            actions.extend(agent.show_in_session(ui, true));
                        }
                    });
                actions
            };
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
            match session_menu(ui, self.kind) {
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

use super::style::{add_terminal_panel, hide_fixed_tab_bars};
use super::*;

impl Workspace {
    pub fn load(path: &Path) -> Self {
        let Ok(bytes) = fs::read(path) else {
            return Self::default();
        };
        let Ok(persisted) = serde_json::from_slice::<PersistedWorkspace>(&bytes) else {
            return Self::default();
        };
        if persisted.version != STATE_VERSION {
            return Self::default();
        }
        let tabs: Vec<RepoTab> = persisted
            .tabs
            .into_iter()
            .enumerate()
            .map(|(id, tab)| {
                let title = if tab.title.is_empty() {
                    tab_title(&tab.path)
                } else {
                    tab.title
                };
                let active = tab.selection.active_panel;
                RepoTab::new(
                    RepoKey(id as u64),
                    tab.path,
                    title,
                    tab.selection,
                    restore_dock(tab.panels, active),
                )
            })
            .collect();
        let active = persisted.active.filter(|index| *index < tabs.len());
        let repo_dock = DockState::new(tabs.iter().map(|tab| tab.id).collect());
        let mut workspace = Self {
            next_tab_id: tabs.len() as u64,
            tabs,
            active,
            repo_dock,
            agent: persisted.agent,
            coder_agent: persisted.coder_agent,
            auditor_agent: persisted.auditor_agent,
            closed_coder_jobs: persisted.closed_coder_jobs.into_iter().collect(),
            sidebar_collapsed: persisted.sidebar_collapsed,
            sidebar_width: persisted
                .sidebar_width
                .clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH),
            editor: persisted.editor,
            last_open_dir: persisted.last_open_dir,
        };
        workspace.sync_dock_active();
        workspace
    }

    /// Take the agent sessions captured by the previous run so the app can
    /// reload them once their repositories are open.
    pub fn take_reviewer_restore(&mut self) -> PersistedAgentWindow {
        std::mem::take(&mut self.agent)
    }

    /// Store the current open agent sessions for the next save.
    pub fn set_agent_state(&mut self, agent: PersistedAgentWindow) {
        self.agent = agent;
    }

    /// Take the coder sessions captured by the previous run.
    pub fn take_coder_restore(&mut self) -> PersistedAgentWindow {
        std::mem::take(&mut self.coder_agent)
    }

    /// Store the current open coder sessions for the next save.
    pub fn set_coder_state(&mut self, agent: PersistedAgentWindow) {
        self.coder_agent = agent;
    }

    /// Take the auditor sessions captured by the previous run.
    pub fn take_auditor_restore(&mut self) -> PersistedAgentWindow {
        std::mem::take(&mut self.auditor_agent)
    }

    /// Store the current open auditor sessions for the next save.
    pub fn set_auditor_state(&mut self, agent: PersistedAgentWindow) {
        self.auditor_agent = agent;
    }

    /// The directory last chosen in a host folder picker.
    pub fn last_open_dir(&self) -> Option<&Path> {
        self.last_open_dir.as_deref()
    }

    /// Remember the directory chosen in a host folder picker so the next one
    /// starts there.
    pub fn set_last_open_dir(&mut self, directory: Option<PathBuf>) {
        self.last_open_dir = directory;
    }

    pub fn sidebar_collapsed(&self) -> bool {
        self.sidebar_collapsed
    }

    pub fn set_sidebar_collapsed(&mut self, collapsed: bool) {
        self.sidebar_collapsed = collapsed;
    }

    pub fn sidebar_width(&self) -> f32 {
        self.sidebar_width
            .clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH)
    }

    pub fn set_sidebar_width(&mut self, width: f32) {
        self.sidebar_width = width.clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH);
    }

    pub fn take_editor_restore(&mut self) -> PersistedEditor {
        std::mem::take(&mut self.editor)
    }

    pub fn set_editor_state(&mut self, editor: PersistedEditor) {
        self.editor = editor;
    }

    /// Whether the user closed this coder agent job's tab, so listing the
    /// repository's jobs must not create it again.
    pub fn coder_job_closed(&self, id: &str) -> bool {
        self.closed_coder_jobs.contains(id)
    }

    /// Remember that a coder agent job tab was closed by the user.
    pub fn close_coder_job(&mut self, id: impl Into<String>) {
        self.closed_coder_jobs.insert(id.into());
    }

    /// Forget a closed job when the user reopens it from the saved sessions.
    pub fn reopen_coder_job(&mut self, id: &str) {
        self.closed_coder_jobs.remove(id);
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let order = self.display_order();
        let active = self
            .active
            .and_then(|index| order.iter().position(|candidate| *candidate == index));
        let mut closed_coder_jobs: Vec<String> = self.closed_coder_jobs.iter().cloned().collect();
        closed_coder_jobs.sort();
        let persisted = PersistedWorkspace {
            version: STATE_VERSION,
            active,
            tabs: order
                .iter()
                .map(|&index| {
                    let tab = &self.tabs[index];
                    PersistedTab {
                        path: tab.path.clone(),
                        title: tab.title.clone(),
                        selection: tab.selection.clone(),
                        panels: tab.dock.main_surface().tabs().copied().collect(),
                    }
                })
                .collect(),
            agent: self.agent.clone(),
            coder_agent: self.coder_agent.clone(),
            auditor_agent: self.auditor_agent.clone(),
            closed_coder_jobs,
            sidebar_collapsed: self.sidebar_collapsed,
            sidebar_width: self.sidebar_width(),
            editor: PersistedEditor {
                tabs: self.editor.tabs.clone(),
                active: self.editor.active,
            },
            last_open_dir: self.last_open_dir.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&persisted)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, bytes)?;
        fs::rename(temporary, path)
    }

    pub fn tabs(&self) -> &[RepoTab] {
        &self.tabs
    }

    pub fn tabs_mut(&mut self) -> &mut [RepoTab] {
        &mut self.tabs
    }

    pub fn active_index(&self) -> Option<usize> {
        self.active
    }

    pub fn active_tab(&self) -> Option<&RepoTab> {
        self.active.and_then(|index| self.tabs.get(index))
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut RepoTab> {
        self.active.and_then(|index| self.tabs.get_mut(index))
    }

    pub fn active_path(&self) -> Option<PathBuf> {
        self.active_tab().map(|tab| tab.path.clone())
    }

    pub fn key_at(&self, index: usize) -> Option<RepoKey> {
        self.tabs.get(index).map(|tab| tab.id)
    }

    pub fn index_of_key(&self, key: RepoKey) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == key)
    }

    pub fn title_of_key(&self, key: RepoKey) -> Option<&str> {
        self.index_of_key(key)
            .and_then(|index| self.tabs.get(index))
            .map(|tab| tab.title.as_str())
    }

    /// Display order of repository tabs.
    pub fn repo_order(&self) -> Vec<RepoKey> {
        self.repo_dock.main_surface().tabs().copied().collect()
    }

    pub fn move_repo_to(&mut self, key: RepoKey, target_position: usize) -> bool {
        let mut order = self.repo_order();
        let Some(from) = order.iter().position(|candidate| *candidate == key) else {
            return false;
        };
        let target = target_position.min(order.len().saturating_sub(1));
        if from == target {
            return false;
        }
        let key = order.remove(from);
        order.insert(target, key);
        self.repo_dock = DockState::new(order);
        self.sync_dock_active();
        true
    }

    pub fn set_active(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active = Some(index);
            self.sync_dock_active();
        }
    }

    fn display_order(&self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.tabs.len());
        for key in self.repo_dock.main_surface().tabs() {
            if let Some(index) = self.index_of_key(*key)
                && !order.contains(&index)
            {
                order.push(index);
            }
        }
        for index in 0..self.tabs.len() {
            if !order.contains(&index) {
                order.push(index);
            }
        }
        order
    }

    fn sync_dock_active(&mut self) {
        let Some(key) = self.active.and_then(|index| self.key_at(index)) else {
            return;
        };
        if let Some((node, tab)) = self.repo_dock.main_surface().find_tab(&key) {
            let _ = self.repo_dock.main_surface_mut().set_active_tab(node, tab);
        }
    }

    fn push_tab(
        &mut self,
        path: PathBuf,
        title: String,
        selection: TabSelection,
        dock: DockState<PanelKind>,
    ) -> usize {
        let id = RepoKey(self.next_tab_id);
        self.next_tab_id += 1;
        self.tabs
            .push(RepoTab::new(id, path, title, selection, dock));
        let index = self.tabs.len() - 1;
        self.repo_dock.main_surface_mut().push_to_first_leaf(id);
        index
    }

    pub fn reveal_terminal(&mut self, index: usize) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        add_terminal_panel(&mut tab.dock);
        if let Some((node, panel)) = tab.dock.main_surface().find_tab(&PanelKind::Terminal) {
            let _ = tab.dock.main_surface_mut().set_active_tab(node, panel);
        }
    }

    pub fn open_repo(&mut self, repo: RepoInfo) -> usize {
        let index = self
            .tabs
            .iter()
            .position(|tab| same_path(&tab.path, &repo.path))
            .unwrap_or_else(|| {
                self.push_tab(
                    repo.path.clone(),
                    tab_title(&repo.path),
                    TabSelection::default(),
                    default_dock(),
                )
            });
        let tab = &mut self.tabs[index];
        tab.path = repo.path.clone();
        tab.title = tab_title(&repo.path);
        tab.repo = Some(repo);
        self.set_active(index);
        index
    }

    pub fn attach_repo(&mut self, repo: &RepoInfo) -> bool {
        let Some(tab) = self
            .tabs
            .iter_mut()
            .find(|tab| same_path(&tab.path, &repo.path))
        else {
            return false;
        };
        tab.path = repo.path.clone();
        tab.title = tab_title(&repo.path);
        tab.repo = Some(repo.clone());
        true
    }

    pub fn open_path(&mut self, path: PathBuf) -> usize {
        if let Some(index) = self.tabs.iter().position(|tab| same_path(&tab.path, &path)) {
            self.set_active(index);
            return index;
        }
        let index = self.push_tab(
            path.clone(),
            tab_title(&path),
            TabSelection::default(),
            default_dock(),
        );
        self.set_active(index);
        index
    }

    pub fn close(&mut self, index: usize) {
        self.close_at(index, None);
    }

    pub fn close_at(&mut self, index: usize, display_position: Option<usize>) {
        if index >= self.tabs.len() {
            return;
        }
        let key = self.tabs[index].id;
        let was_active = self.active == Some(index);
        let position = display_position
            .or_else(|| {
                self.repo_order()
                    .iter()
                    .position(|candidate| *candidate == key)
            })
            .unwrap_or(index);
        self.tabs.remove(index);
        if let Some((node, tab)) = self.repo_dock.main_surface().find_tab(&key) {
            let _ = self.repo_dock.main_surface_mut().remove_tab((node, tab));
        }
        if self.tabs.is_empty() {
            self.active = None;
            return;
        }
        if was_active {
            let order = self.repo_order();
            let next = order
                .get(position.min(order.len().saturating_sub(1)))
                .copied()
                .and_then(|key| self.index_of_key(key));
            self.active = next.or_else(|| Some(index.min(self.tabs.len() - 1)));
        } else if let Some(active) = self.active
            && index < active
        {
            self.active = Some(active - 1);
        }
        self.sync_dock_active();
    }

    pub fn title_of(&self, index: usize) -> Option<&str> {
        self.tabs.get(index).map(|tab| tab.title.as_str())
    }
}

pub(crate) fn same_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

pub(super) fn tab_title(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

pub(super) fn restore_dock(panels: Vec<PanelKind>, active: PanelKind) -> DockState<PanelKind> {
    let mut dock = default_dock();
    if panels.contains(&PanelKind::Terminal) {
        add_terminal_panel(&mut dock);
    }
    for panel in PanelKind::MAIN_PANELS {
        if dock.main_surface().find_tab(&panel).is_none() {
            dock.main_surface_mut().push_to_first_leaf(panel);
        }
    }
    let active = if dock.main_surface().find_tab(&active).is_some() {
        active
    } else {
        PanelKind::History
    };
    if let Some((node, tab)) = dock.main_surface().find_tab(&active) {
        let _ = dock.main_surface_mut().set_active_tab(node, tab);
    }
    hide_fixed_tab_bars(&mut dock);
    dock
}

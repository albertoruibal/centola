use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use eframe::egui::{Color32, CornerRadius, Margin, Stroke};
use egui_dock::{DockState, NodeIndex};
use git_centola_types::{Commit, OperationKind, RepoInfo, RepoStatus, StashEntry};
use serde::{Deserialize, Serialize};

use crate::coding_agent::CodingAgentState;
use crate::icons::Icon;
use crate::review::{MergeRequestsState, PersistedAgentWindow};
use crate::theme;
use crate::widgets::commit_graph::GraphLayout;
use crate::widgets::terminal::TerminalSession;

const STATE_VERSION: u32 = 6;

/// Stable identity for a repository tab, independent of its display position.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoKey(pub u64);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelKind {
    #[default]
    History,
    Commit,
    Status,
    Branches,
    Tags,
    Remotes,
    Submodules,
    Worktrees,
    Stashes,
    Operations,
    Terminal,
    Agent,
    MergeRequests,
}

impl PanelKind {
    pub const ALL: [PanelKind; 13] = [
        PanelKind::History,
        PanelKind::Commit,
        PanelKind::Status,
        PanelKind::Branches,
        PanelKind::MergeRequests,
        PanelKind::Tags,
        PanelKind::Remotes,
        PanelKind::Submodules,
        PanelKind::Worktrees,
        PanelKind::Stashes,
        PanelKind::Operations,
        PanelKind::Terminal,
        PanelKind::Agent,
    ];

    const MAIN_PANELS: [PanelKind; 1] = [PanelKind::History];

    pub const SIDEBAR_PANELS: [PanelKind; 8] = [
        PanelKind::Commit,
        PanelKind::Branches,
        PanelKind::Tags,
        PanelKind::Remotes,
        PanelKind::Submodules,
        PanelKind::Worktrees,
        PanelKind::Agent,
        PanelKind::MergeRequests,
    ];

    pub fn title(self) -> &'static str {
        match self {
            PanelKind::History => "History",
            PanelKind::Commit => "Detail",
            PanelKind::Status => "Status",
            PanelKind::Branches => "Branches",
            PanelKind::Tags => "Tags",
            PanelKind::Remotes => "Remotes",
            PanelKind::Submodules => "Submodules",
            PanelKind::Worktrees => "Worktrees",
            PanelKind::Stashes => "Stashes",
            PanelKind::Operations => "Operations",
            PanelKind::Terminal => "Terminal",
            PanelKind::Agent => "Agent",
            PanelKind::MergeRequests => "Merge requests",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            PanelKind::History => Icon::History,
            PanelKind::Commit => Icon::Detail,
            PanelKind::Status => Icon::Commit,
            PanelKind::Branches => Icon::Branch,
            PanelKind::Tags => Icon::Tag,
            PanelKind::Remotes => Icon::Push,
            PanelKind::Submodules => Icon::Folder,
            PanelKind::Worktrees => Icon::Open,
            PanelKind::Stashes => Icon::Stash,
            PanelKind::Operations => Icon::Refresh,
            PanelKind::Terminal => Icon::Terminal,
            PanelKind::Agent => Icon::Review,
            PanelKind::MergeRequests => Icon::Review,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabSelection {
    pub selected_commit: Option<String>,
    pub diff_path: Option<String>,
    pub search: String,
    pub branch_search: String,
    pub tag_search: String,
    pub graph_zoom: f32,
    pub graph_pan_x: f32,
    pub active_panel: PanelKind,
}

impl Default for TabSelection {
    fn default() -> Self {
        Self {
            selected_commit: None,
            diff_path: None,
            search: String::new(),
            branch_search: String::new(),
            tag_search: String::new(),
            graph_zoom: 1.0,
            graph_pan_x: 0.0,
            active_panel: PanelKind::History,
        }
    }
}

pub struct RepoTab {
    pub id: RepoKey,
    pub path: PathBuf,
    pub title: String,
    pub repo: Option<RepoInfo>,
    pub selection: TabSelection,
    pub dock: DockState<PanelKind>,
    pub merge_requests: MergeRequestsState,
    pub coding_agent: CodingAgentState,
    pub terminals: HashMap<PathBuf, TerminalSession>,
    pub terminal_failed: HashSet<PathBuf>,
    pub active_terminal: Option<PathBuf>,
    pub history: Option<HistorySnapshot>,
}

/// In-memory history for an inactive repository tab.
pub struct HistorySnapshot {
    pub commits: Vec<Commit>,
    pub stashes: Vec<StashEntry>,
    pub operation: Option<OperationKind>,
    pub status: Option<RepoStatus>,
    pub exhausted: bool,
    pub layout: Option<CachedHistoryLayout>,
}

/// A graph layout reused while the search text and history revision match.
pub struct CachedHistoryLayout {
    pub search: String,
    pub layout: GraphLayout,
}

impl RepoTab {
    fn new(
        id: RepoKey,
        path: PathBuf,
        title: String,
        selection: TabSelection,
        dock: DockState<PanelKind>,
    ) -> Self {
        Self {
            id,
            path,
            title,
            repo: None,
            selection,
            dock,
            merge_requests: MergeRequestsState::default(),
            coding_agent: CodingAgentState::default(),
            terminals: HashMap::new(),
            terminal_failed: HashSet::new(),
            active_terminal: None,
            history: None,
        }
    }
}

pub struct Workspace {
    tabs: Vec<RepoTab>,
    active: Option<usize>,
    repo_dock: DockState<RepoKey>,
    next_tab_id: u64,
    agent: PersistedAgentWindow,
}

impl Default for Workspace {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: None,
            repo_dock: DockState::new(Vec::new()),
            next_tab_id: 0,
            agent: PersistedAgentWindow::default(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct PersistedWorkspace {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    active: Option<usize>,
    #[serde(default)]
    tabs: Vec<PersistedTab>,
    #[serde(default)]
    agent: PersistedAgentWindow,
}

#[derive(Serialize, Deserialize)]
struct PersistedTab {
    path: PathBuf,
    #[serde(default)]
    title: String,
    #[serde(default)]
    selection: TabSelection,
    #[serde(default)]
    panels: Vec<PanelKind>,
}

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
        };
        workspace.sync_dock_active();
        workspace
    }

    /// Take the agent sessions captured by the previous run so the app can
    /// reload them once their repositories are open.
    pub fn take_agent_restore(&mut self) -> PersistedAgentWindow {
        std::mem::take(&mut self.agent)
    }

    /// Store the current open agent sessions for the next save.
    pub fn set_agent_state(&mut self, agent: PersistedAgentWindow) {
        self.agent = agent;
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let order = self.display_order();
        let active = self
            .active
            .and_then(|index| order.iter().position(|candidate| *candidate == index));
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

    /// Display order of repository tabs, from left to right.
    pub fn repo_order(&self) -> Vec<RepoKey> {
        self.repo_dock.main_surface().tabs().copied().collect()
    }

    pub fn take_repo_dock(&mut self) -> DockState<RepoKey> {
        std::mem::replace(&mut self.repo_dock, DockState::new(Vec::new()))
    }

    pub fn put_repo_dock(&mut self, dock: DockState<RepoKey>) {
        self.repo_dock = dock;
    }

    #[cfg(test)]
    pub fn repo_scroll(&self) -> Option<f32> {
        self.repo_dock
            .main_surface()
            .iter()
            .find_map(|node| match node {
                egui_dock::Node::Leaf(leaf) => Some(leaf.scroll),
                _ => None,
            })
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

    pub fn reveal_panel(&mut self, index: usize, panel: PanelKind) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        if let Some((node, tab_index)) = tab.dock.main_surface().find_tab(&panel) {
            let _ = tab.dock.main_surface_mut().set_active_tab(node, tab_index);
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

fn same_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn tab_title(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

fn restore_dock(panels: Vec<PanelKind>, active: PanelKind) -> DockState<PanelKind> {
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

/// Width of the reserved strips at both ends of the sidebar tab bar when the
/// panel tabs overflow. Arrows are drawn inside these strips, so they never
/// cover a tab.
pub const SIDEBAR_TAB_GUTTER: i8 = 30;
pub const SIDEBAR_TAB_SPACING: f32 = 4.0;
pub const REPO_TAB_SPACING: f32 = 4.0;

pub fn repo_dock_style(ui: &eframe::egui::Ui, reserve_tab_arrows: bool) -> egui_dock::Style {
    let palette = theme::active_palette(ui);
    let mut style = egui_dock::Style::from_egui(ui.style().as_ref());
    style.main_surface_border_stroke = Stroke::NONE;
    style.main_surface_border_rounding = CornerRadius::same(0);
    style.dock_area_padding = None;
    style.separator.width = 0.0;
    style.separator.color_idle = Color32::TRANSPARENT;
    style.separator.color_hovered = palette.accent;
    style.separator.color_dragged = palette.accent;

    style.tab_bar.bg_fill = palette.canvas;
    style.tab_bar.height = 34.0;
    let side_margin = if reserve_tab_arrows {
        SIDEBAR_TAB_GUTTER
    } else {
        8
    };
    style.tab_bar.inner_margin = Margin {
        left: side_margin,
        right: side_margin,
        top: 2,
        bottom: 0,
    };
    style.tab_bar.corner_radius = CornerRadius::same(0);
    style.tab_bar.hline_color = Color32::TRANSPARENT;
    style.tab_bar.show_scroll_bar_on_overflow = false;

    let active = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(6),
        bg_fill: palette.tab_selected(),
        text_color: palette.text,
    };
    let inactive = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(6),
        bg_fill: palette.canvas,
        text_color: palette.text_muted,
    };
    let hovered = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(6),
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
    style.tab.spacing = REPO_TAB_SPACING;
    style.tab.minimum_width = None;
    style.tab.hline_below_active_tab_name = false;
    style.tab.tab_body = egui_dock::TabBodyStyle {
        inner_margin: Margin::same(0),
        stroke: Stroke::NONE,
        corner_radius: CornerRadius::same(0),
        bg_fill: palette.canvas,
        hidden_tab_bar_drag_height: Some(0.0),
    };
    style.buttons.show_tab_bar_size = 0.0;
    style.buttons.close_tab_color = palette.text_faint;
    style.buttons.close_tab_active_color = palette.text;
    style.buttons.close_tab_bg_fill = palette.tab_close_hover();
    style.buttons.add_tab_color = palette.text_muted;
    style.buttons.add_tab_active_color = palette.text;
    style.buttons.add_tab_bg_fill = palette.hover;
    style.buttons.add_tab_border_color = Color32::TRANSPARENT;
    style.overlay.selection_color = palette.accent_soft();
    style.overlay.button_color = palette.accent;
    style.overlay.button_border_stroke = Stroke::NONE;
    style
}

pub fn dock_style(ui: &eframe::egui::Ui, reserve_tab_arrows: bool) -> egui_dock::Style {
    let palette = theme::active_palette(ui);
    let mut style = egui_dock::Style::from_egui(ui.style().as_ref());
    style.main_surface_border_stroke = Stroke::NONE;
    style.main_surface_border_rounding = CornerRadius::same(8);
    style.dock_area_padding = Some(Margin::same(6));
    style.separator.width = 0.0;
    style.separator.color_idle = Color32::TRANSPARENT;
    style.separator.color_hovered = palette.accent;
    style.separator.color_dragged = palette.accent;

    style.tab_bar.bg_fill = palette.panel;
    style.tab_bar.height = 36.0;
    let side_margin = if reserve_tab_arrows {
        SIDEBAR_TAB_GUTTER
    } else {
        6
    };
    style.tab_bar.inner_margin = Margin {
        left: side_margin,
        right: side_margin,
        top: 3,
        bottom: 3,
    };
    style.tab_bar.corner_radius = CornerRadius::same(8);
    style.tab_bar.hline_color = Color32::TRANSPARENT;
    style.tab_bar.show_scroll_bar_on_overflow = false;

    let active = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(6),
        bg_fill: palette.tab_selected(),
        text_color: palette.text,
    };
    let inactive = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(6),
        bg_fill: palette.panel,
        text_color: palette.text_muted,
    };
    let hovered = egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::same(6),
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
    style.tab.spacing = SIDEBAR_TAB_SPACING;
    style.tab.minimum_width = None;
    style.tab.hline_below_active_tab_name = false;
    style.tab.tab_body = egui_dock::TabBodyStyle {
        inner_margin: Margin::same(10),
        stroke: Stroke::NONE,
        corner_radius: CornerRadius::same(8),
        bg_fill: palette.panel,
        hidden_tab_bar_drag_height: Some(0.0),
    };
    style.buttons.show_tab_bar_size = 0.0;

    style.buttons.close_tab_color = palette.text_faint;
    style.buttons.close_tab_active_color = palette.text;
    style.buttons.close_tab_bg_fill = palette.tab_close_hover();
    style.overlay.selection_color = palette.accent_soft();
    style.overlay.button_color = palette.accent;
    style.overlay.button_border_stroke = Stroke::NONE;
    style
}

fn hide_fixed_tab_bars(dock: &mut DockState<PanelKind>) {
    for node in dock.main_surface_mut().iter_mut() {
        if let egui_dock::Node::Leaf(leaf) = node
            && leaf.tabs.len() == 1
            && matches!(leaf.tabs[0], PanelKind::History | PanelKind::Terminal)
        {
            leaf.tab_bar_hidden = true;
        }
    }
}

pub fn default_dock() -> DockState<PanelKind> {
    let mut dock = DockState::new(vec![PanelKind::History]);
    dock.main_surface_mut().split_right(
        NodeIndex::root(),
        0.64,
        PanelKind::SIDEBAR_PANELS.to_vec(),
    );
    hide_fixed_tab_bars(&mut dock);
    dock
}

fn add_terminal_panel(dock: &mut DockState<PanelKind>) {
    if dock.main_surface().find_tab(&PanelKind::Terminal).is_some() {
        return;
    }
    dock.main_surface_mut()
        .split_below(NodeIndex::root(), 0.7, vec![PanelKind::Terminal]);
    hide_fixed_tab_bars(dock);
}

#[cfg(test)]
mod tests {
    use super::*;
    use git_centola_types::RepoId;

    fn repo(path: &str) -> RepoInfo {
        RepoInfo {
            id: RepoId(1),
            path: PathBuf::from(path),
            git_dir: PathBuf::from(path).join(".git"),
            name: "fixture".to_owned(),
        }
    }

    #[test]
    fn the_commit_panel_is_labelled_detail() {
        assert_eq!(PanelKind::Commit.title(), "Detail");
    }

    #[test]
    fn attaches_repo_to_matching_tab_without_activating_it() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/one"));
        workspace.open_path(PathBuf::from("/tmp/two"));
        workspace.set_active(0);
        let mut info = repo("/tmp/two");
        info.id = RepoId(2);

        assert!(workspace.attach_repo(&info));
        assert_eq!(workspace.active_index(), Some(0));
        assert_eq!(
            workspace.tabs()[1].repo.as_ref().map(|repo| repo.id),
            Some(RepoId(2))
        );
        assert!(workspace.tabs()[0].repo.is_none());
        assert!(!workspace.attach_repo(&repo("/tmp/missing")));
    }

    #[test]
    fn default_layout_contains_the_history_and_sidebar_panels() {
        let dock = default_dock();
        for panel in PanelKind::MAIN_PANELS {
            assert!(
                dock.main_surface().find_tab(&panel).is_some(),
                "missing {panel:?}"
            );
        }
        for panel in PanelKind::SIDEBAR_PANELS {
            assert!(
                dock.main_surface().find_tab(&panel).is_some(),
                "missing {panel:?}"
            );
        }
        for panel in PanelKind::ALL {
            if !PanelKind::MAIN_PANELS.contains(&panel)
                && !PanelKind::SIDEBAR_PANELS.contains(&panel)
            {
                assert!(
                    dock.main_surface().find_tab(&panel).is_none(),
                    "unexpected {panel:?}"
                );
            }
        }
    }

    #[test]
    fn merge_requests_is_the_last_sidebar_tab_by_default() {
        assert_eq!(
            PanelKind::SIDEBAR_PANELS.last(),
            Some(&PanelKind::MergeRequests)
        );
    }

    #[test]
    fn restoring_a_layout_drops_removed_side_panels() {
        let panels = PanelKind::ALL
            .into_iter()
            .filter(|panel| *panel != PanelKind::Terminal)
            .collect();
        let dock = restore_dock(panels, PanelKind::Status);
        for panel in PanelKind::MAIN_PANELS
            .into_iter()
            .chain(PanelKind::SIDEBAR_PANELS)
        {
            assert!(
                dock.main_surface().find_tab(&panel).is_some(),
                "missing {panel:?}"
            );
        }
        for panel in PanelKind::ALL {
            if !PanelKind::MAIN_PANELS.contains(&panel)
                && !PanelKind::SIDEBAR_PANELS.contains(&panel)
            {
                assert!(
                    dock.main_surface().find_tab(&panel).is_none(),
                    "unexpected {panel:?}"
                );
            }
        }
    }

    #[test]
    fn commit_and_sidebar_tabs_are_panels_beside_history() {
        let dock = default_dock();
        let surface = dock.main_surface();
        let (history_node, _) = surface.find_tab(&PanelKind::History).expect("history");
        for panel in PanelKind::SIDEBAR_PANELS {
            let (sidebar_node, _) = surface.find_tab(&panel).expect("sidebar panel");
            assert_ne!(history_node, sidebar_node);
            let parent = sidebar_node.parent().expect("sidebar parent");
            assert!(surface[parent].is_horizontal());
            assert!(sidebar_node.is_right());
        }
    }

    #[test]
    fn terminal_spans_the_full_bottom_width() {
        let mut dock = default_dock();
        add_terminal_panel(&mut dock);
        let surface = dock.main_surface();
        let (history_node, _) = surface.find_tab(&PanelKind::History).expect("history");
        let (terminal_node, _) = surface.find_tab(&PanelKind::Terminal).expect("terminal");
        assert_ne!(history_node, terminal_node);
        assert_eq!(terminal_node.parent(), Some(NodeIndex::root()));
        assert_eq!(terminal_node, NodeIndex::root().right());
        assert!(surface[NodeIndex::root()].is_vertical());
        assert_eq!(history_node.parent(), Some(NodeIndex::root().left()));
    }

    #[test]
    fn terminal_has_no_tab_bar() {
        let mut dock = default_dock();
        add_terminal_panel(&mut dock);
        let (node, _) = dock
            .main_surface()
            .find_tab(&PanelKind::Terminal)
            .expect("terminal");
        let leaf = match &dock.main_surface()[node] {
            egui_dock::Node::Leaf(leaf) => leaf,
            _ => panic!("terminal lives in a leaf"),
        };
        assert!(leaf.tab_bar_hidden);
    }

    #[test]
    fn reveal_terminal_adds_the_panel_once() {
        let mut workspace = Workspace::default();
        let index = workspace.open_repo(repo("/tmp/one"));
        assert!(
            workspace.tabs()[index]
                .dock
                .main_surface()
                .find_tab(&PanelKind::Terminal)
                .is_none()
        );
        workspace.reveal_terminal(index);
        workspace.reveal_terminal(index);
        let terminals = workspace.tabs()[index]
            .dock
            .main_surface()
            .tabs()
            .filter(|panel| **panel == PanelKind::Terminal)
            .count();
        assert_eq!(terminals, 1);
    }

    #[test]
    fn restoring_a_reordered_layout_keeps_the_default_arrangement() {
        let dock = restore_dock(
            vec![PanelKind::History, PanelKind::Commit, PanelKind::Terminal],
            PanelKind::History,
        );
        let surface = dock.main_surface();
        let (terminal_node, _) = surface.find_tab(&PanelKind::Terminal).expect("terminal");
        let parent = terminal_node.parent().expect("terminal parent");
        assert!(surface[parent].is_vertical());
        assert!(terminal_node.is_right());
        let (commit_node, _) = surface.find_tab(&PanelKind::Commit).expect("commit");
        let parent = commit_node.parent().expect("commit parent");
        assert!(surface[parent].is_horizontal());
        assert!(commit_node.is_right());
    }

    #[test]
    fn opening_a_repo_reuses_the_existing_tab() {
        let mut workspace = Workspace::default();
        let first = workspace.open_repo(repo("/tmp/one"));
        let second = workspace.open_repo(repo("/tmp/one"));
        assert_eq!(first, second);
        assert_eq!(workspace.tabs().len(), 1);
        assert_eq!(workspace.active_index(), Some(first));
    }

    #[test]
    fn closing_adjusts_the_active_tab() {
        let mut workspace = Workspace::default();
        workspace.open_repo(repo("/tmp/one"));
        workspace.open_repo(repo("/tmp/two"));
        workspace.set_active(1);
        workspace.close(0);
        assert_eq!(workspace.tabs().len(), 1);
        assert_eq!(workspace.active_index(), Some(0));
        workspace.close(0);
        assert!(workspace.tabs().is_empty());
        assert_eq!(workspace.active_index(), None);
    }

    #[test]
    fn opening_repos_appends_to_the_repo_dock() {
        let mut workspace = Workspace::default();
        let one = workspace.open_path(PathBuf::from("/tmp/one"));
        let two = workspace.open_path(PathBuf::from("/tmp/two"));
        let key_one = workspace.key_at(one).expect("one key");
        let key_two = workspace.key_at(two).expect("two key");

        assert_eq!(workspace.repo_order(), vec![key_one, key_two]);
    }

    #[test]
    fn closing_active_tab_selects_the_next_display_tab() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/one"));
        workspace.open_path(PathBuf::from("/tmp/two"));
        workspace.open_path(PathBuf::from("/tmp/three"));
        workspace.set_active(1);
        workspace.close(1);

        let active = workspace.active_index().expect("active tab");
        assert_eq!(workspace.title_of(active), Some("three"));
        let keys = workspace.repo_order();
        assert_eq!(keys.len(), 2);
        assert_eq!(
            keys.iter()
                .filter_map(|key| workspace.title_of_key(*key))
                .collect::<Vec<_>>(),
            ["one", "three"]
        );
    }

    #[test]
    fn closing_a_reordered_active_tab_uses_the_display_neighbor() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/one"));
        workspace.open_path(PathBuf::from("/tmp/two"));
        workspace.open_path(PathBuf::from("/tmp/three"));
        workspace.set_active(0);

        let key_two = workspace.key_at(1).expect("two key");
        let (node, tab) = workspace
            .repo_dock
            .main_surface()
            .find_tab(&key_two)
            .expect("two tab");
        let _ = workspace
            .repo_dock
            .main_surface_mut()
            .remove_tab((node, tab));
        workspace
            .repo_dock
            .main_surface_mut()
            .push_to_first_leaf(key_two);
        assert_eq!(
            workspace
                .repo_order()
                .iter()
                .filter_map(|key| workspace.title_of_key(*key))
                .collect::<Vec<_>>(),
            ["one", "three", "two"]
        );

        workspace.close_at(0, Some(0));
        let active = workspace.active_index().expect("active tab");
        assert_eq!(workspace.title_of(active), Some("three"));
    }

    #[test]
    fn persists_reordered_repo_tabs_and_active_selection() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("ui-state.json");
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/one"));
        workspace.open_path(PathBuf::from("/tmp/two"));
        workspace.open_path(PathBuf::from("/tmp/three"));
        workspace.set_active(0);

        let key_one = workspace.key_at(0).expect("one key");
        let (node, tab) = workspace
            .repo_dock
            .main_surface()
            .find_tab(&key_one)
            .expect("one tab");
        let _ = workspace
            .repo_dock
            .main_surface_mut()
            .remove_tab((node, tab));
        workspace
            .repo_dock
            .main_surface_mut()
            .push_to_first_leaf(key_one);
        workspace.save(&path).expect("save");

        let loaded = Workspace::load(&path);
        assert_eq!(
            loaded
                .repo_order()
                .iter()
                .filter_map(|key| loaded.title_of_key(*key))
                .collect::<Vec<_>>(),
            ["two", "three", "one"]
        );
        let active = loaded.active_index().expect("active tab");
        assert_eq!(loaded.title_of(active), Some("one"));
        assert_eq!(
            loaded
                .tabs()
                .iter()
                .map(|tab| tab.title.as_str())
                .collect::<Vec<_>>(),
            ["two", "three", "one"]
        );
    }

    #[test]
    fn persists_tabs_selection_and_layout() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("ui-state.json");
        let mut workspace = Workspace::default();
        let index = workspace.open_repo(repo("/tmp/one"));
        workspace.tabs_mut()[index].selection.selected_commit = Some("abc".to_owned());
        workspace.tabs_mut()[index].selection.search = "review".to_owned();
        workspace.tabs_mut()[index].selection.branch_search = "feat".to_owned();
        workspace.tabs_mut()[index].selection.tag_search = "v1".to_owned();
        workspace.save(&path).expect("save");

        let loaded = Workspace::load(&path);
        assert_eq!(loaded.tabs().len(), 1);
        assert_eq!(loaded.active_index(), Some(index));
        let tab = loaded.active_tab().expect("tab");
        assert_eq!(tab.selection.selected_commit.as_deref(), Some("abc"));
        assert_eq!(tab.selection.search, "review");
        assert_eq!(tab.selection.branch_search, "feat");
        assert_eq!(tab.selection.tag_search, "v1");
        assert!(
            tab.dock
                .main_surface()
                .find_tab(&PanelKind::History)
                .is_some()
        );
    }

    #[test]
    fn persists_the_active_sidebar_panel() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("ui-state.json");
        let mut workspace = Workspace::default();
        let index = workspace.open_repo(repo("/tmp/one"));
        workspace.tabs_mut()[index].selection.active_panel = PanelKind::MergeRequests;
        workspace.save(&path).expect("save");

        let loaded = Workspace::load(&path);
        let tab = loaded.active_tab().expect("tab");
        assert_eq!(tab.selection.active_panel, PanelKind::MergeRequests);
    }

    #[test]
    fn ignores_missing_or_corrupt_state() {
        let directory = tempfile::tempdir().expect("tempdir");
        let missing = Workspace::load(&directory.path().join("missing.json"));
        assert!(missing.tabs().is_empty());

        let corrupt_path = directory.path().join("corrupt.json");
        fs::write(&corrupt_path, b"{not json").expect("write");
        let corrupt = Workspace::load(&corrupt_path);
        assert!(corrupt.tabs().is_empty());
    }

    #[test]
    fn persists_open_agent_sessions_and_order() {
        use crate::review::{PersistedAgentSession, ReviewPanelTab};

        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("ui-state.json");
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/one"));
        workspace.set_agent_state(PersistedAgentWindow {
            active: Some(1),
            sessions: vec![
                PersistedAgentSession {
                    repo_path: PathBuf::from("/tmp/one"),
                    session_id: "one".to_owned(),
                    selected_file: 2,
                    panel: ReviewPanelTab::Comments,
                    show_hidden_comments: true,
                },
                PersistedAgentSession {
                    repo_path: PathBuf::from("/tmp/two"),
                    session_id: "two".to_owned(),
                    selected_file: 0,
                    panel: ReviewPanelTab::Diff,
                    show_hidden_comments: false,
                },
            ],
        });
        workspace.save(&path).expect("save");

        let mut loaded = Workspace::load(&path);
        let agent = loaded.take_agent_restore();
        assert_eq!(agent.active, Some(1));
        assert_eq!(agent.sessions.len(), 2);
        assert_eq!(agent.sessions[0].session_id, "one");
        assert_eq!(agent.sessions[0].selected_file, 2);
        assert_eq!(agent.sessions[0].panel, ReviewPanelTab::Comments);
        assert!(agent.sessions[0].show_hidden_comments);
        assert_eq!(agent.sessions[1].session_id, "two");
        assert!(loaded.take_agent_restore().sessions.is_empty());
    }

    #[test]
    fn loads_a_workspace_without_agent_state() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("ui-state.json");
        fs::write(&path, br#"{"version":6,"active":null,"tabs":[]}"#).expect("write");

        let mut loaded = Workspace::load(&path);
        assert!(loaded.tabs().is_empty());
        assert!(loaded.take_agent_restore().sessions.is_empty());
    }
}

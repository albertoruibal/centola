use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use eframe::egui::{Color32, CornerRadius, Margin, Stroke};
use egui_dock::{DockState, NodeIndex};
use git_centola_types::{Commit, OperationKind, RepoInfo, RepoStatus, StashEntry};
use serde::{Deserialize, Serialize};

use crate::agent::{MergeRequestsState, PersistedAgentWindow};
use crate::icons::Icon;
use crate::theme;
use crate::widgets::commit_graph::GraphLayout;
use crate::widgets::terminal::TerminalSession;

const STATE_VERSION: u32 = 6;

pub const DEFAULT_SIDEBAR_WIDTH: f32 = 200.0;
pub const MIN_SIDEBAR_WIDTH: f32 = 160.0;
pub const MAX_SIDEBAR_WIDTH: f32 = 480.0;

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
    /// Legacy panel kept so older `ui-state.json` files still deserialize.
    /// The worktree explorer is a full page in the left sidebar now.
    Explorer,
    Stashes,
    Operations,
    Terminal,
    /// Legacy panel kept so older `ui-state.json` files still deserialize.
    /// Agent tasks live in the Centola Coder window now; reviews live in the
    /// Centola Reviewer window.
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

    pub const SIDEBAR_PANELS: [PanelKind; 7] = [
        PanelKind::Commit,
        PanelKind::Branches,
        PanelKind::Tags,
        PanelKind::Remotes,
        PanelKind::Submodules,
        PanelKind::Worktrees,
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
            PanelKind::Explorer => "Explorer",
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
            PanelKind::Explorer => Icon::Folder,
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
    coder_agent: PersistedAgentWindow,
    auditor_agent: PersistedAgentWindow,
    /// Coder agent jobs whose tabs the user closed, so reopening a repository
    /// or restarting the app does not bring them back.
    closed_coder_jobs: HashSet<String>,
    sidebar_collapsed: bool,
    sidebar_width: f32,
    editor: PersistedEditor,
    /// The folder chosen last in a host folder picker, so the dialog reopens
    /// there next time.
    last_open_dir: Option<PathBuf>,
}

impl Default for Workspace {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: None,
            repo_dock: DockState::new(Vec::new()),
            next_tab_id: 0,
            agent: PersistedAgentWindow::default(),
            coder_agent: PersistedAgentWindow::default(),
            auditor_agent: PersistedAgentWindow::default(),
            closed_coder_jobs: HashSet::new(),
            sidebar_collapsed: false,
            sidebar_width: DEFAULT_SIDEBAR_WIDTH,
            editor: PersistedEditor::default(),
            last_open_dir: None,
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
    #[serde(default, rename = "coder", alias = "coder_agent")]
    coder_agent: PersistedAgentWindow,
    #[serde(default, rename = "auditor", alias = "auditor_agent")]
    auditor_agent: PersistedAgentWindow,
    #[serde(default, rename = "closed_agent_jobs", alias = "closed_coder_jobs")]
    closed_coder_jobs: Vec<String>,
    #[serde(default)]
    sidebar_collapsed: bool,
    #[serde(default = "default_sidebar_width")]
    sidebar_width: f32,
    #[serde(default)]
    editor: PersistedEditor,
    #[serde(default)]
    last_open_dir: Option<PathBuf>,
}

fn default_sidebar_width() -> f32 {
    DEFAULT_SIDEBAR_WIDTH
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedEditorSource {
    pub kind: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub short_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedEditorTab {
    pub repo_path: PathBuf,
    pub path: String,
    pub source: PersistedEditorSource,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PersistedEditor {
    #[serde(default)]
    pub tabs: Vec<PersistedEditorTab>,
    #[serde(default)]
    pub active: Option<usize>,
}

mod persist;
mod style;
#[cfg(test)]
mod tests;

pub(crate) use persist::same_path;
pub(crate) use style::{
    DOCK_AREA_PADDING, TITLE_TAB_HEIGHT, TabIcon, paint_title_tab_ghost, tab_button,
    tab_button_width, tab_font, title_tab_button, title_tab_width,
};
pub use style::{
    REPO_TAB_SPACING, SIDEBAR_TAB_GUTTER, SIDEBAR_TAB_SPACING, default_dock, dock_style,
    repo_dock_style,
};

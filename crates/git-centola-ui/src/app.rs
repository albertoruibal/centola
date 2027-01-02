use std::collections::HashMap;
use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use eframe::egui;
use egui_dock::{DockArea, DockState, TabViewer};
use git_centola_backend::{
    AppPaths, Backend, EventChannel, RepoWatcher, Settings, Theme, run_dispatcher,
};
use git_centola_types::{
    AuditRule, AuditScope, Command, CommandEnvelope, CommandKind, ConflictResolution, Event,
    PublicAiSettings, RefKind, RepoId, RequestId, ResetMode, ReviewChanges, ReviewRule,
    SessionKind, SettingsPatch, StashEntry, UiSettingsPatch, WorktreeInfo,
};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::agent::{
    AgentCompletionWatcher, AgentKey, AgentSession, AgentWindowKind, AgentWindowResponse,
    AgentWindowState, MergeRequestAction, PersistedAgentSession, ReviewStartTarget, ReviewerAction,
    ReviewerPanelTab, TABLE_SPACING, table_actions, table_cell, table_cell_with_tooltip, table_row,
};
use crate::agent::{AuditorAction, CoderAction};
use crate::dates;
use crate::dialogs::{ConfirmIntent, DialogAction, Dialogs, NameMode, PromptIntent};
use crate::editor::EditorState;
use crate::host;
use crate::icons::{self, Icon};
use crate::search::{branch_matches, filter_commits, tag_matches};
use crate::state::{AppState, HISTORY_PAGE_SIZE};
use crate::theme;
use crate::widgets::commit_graph::{
    CommitGraph, GraphAction, GraphInteraction, GraphLayout, GraphNodeKind, GraphRow, ROW_HEIGHT,
};
use crate::widgets::controls;
use crate::widgets::diff::{
    ChangeCounts, DiffView, DiffViewer, change_count_job_fitted, change_count_widths,
    ellipsize_left, file_path_job_fitted, shared_layout, store_layout,
};
use crate::widgets::terminal::TerminalSession;
use crate::workspace::{
    CachedHistoryLayout, HistorySnapshot, PanelKind, PersistedEditor, PersistedEditorSource,
    PersistedEditorTab, RepoKey, Workspace, default_dock,
};

mod actions;
mod helpers;
mod refs;
mod tab_viewers;
mod tables;
mod window;

use helpers::*;
use navigation::*;
use refs::*;
use tab_viewers::*;
use tables::*;
use title_tabs::*;
use top_bar::*;
use window::*;
mod core;
mod detail_panel;
mod dialog_open;
mod dialogs;
mod editor_page;
mod events;
pub(super) mod explorer_panel;
mod history;
mod menus;
mod merge_requests_panel;
mod navigation;
mod operations_panel;
mod persistence;
mod refs_panels;
mod repo_close;
mod repo_helpers;
mod sandboxes_panel;
mod session_actions;
mod skills_panel;

use sandboxes_panel::*;
use skills_panel::*;
mod status_bar;
mod status_panel;
mod tab_dock;
mod tabs;
mod terminal;
mod terminal_panel;
#[cfg(test)]
mod tests;
mod title_tabs;
mod toolbar;
mod top_bar;
mod web;
mod worktree_panels;

const REFRESH_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(100);
const ACTIVITY_POLL_SECONDS: f64 = 0.75;
/// How long the file watcher keeps running after leaving the git tab before
/// being dropped, so quick hops to the editor or an agent page do not pay for
/// tearing down and re-registering every recursive watch.
const WATCHER_STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// Height of the controls inside the combined title bar / toolbar row.
pub struct CentolaApp {
    state: AppState,
    workspace: Workspace,
    editor: EditorState,
    commands: mpsc::Sender<CommandEnvelope>,
    event_tx: EventChannel,
    event_rx: mpsc::Receiver<Event>,
    cancel: CancellationToken,
    runtime: Option<Runtime>,
    watcher: Option<RepoWatcher>,
    watcher_repo: Option<RepoId>,
    /// When set, the watcher is stopped once this instant passes while the
    /// git tab stays hidden.
    watcher_stop_deadline: Option<std::time::Instant>,
    next_request: u64,
    graph: GraphInteraction,
    diff_viewer: DiffViewer,
    diff_view: DiffView,
    dialogs: Dialogs,
    page: AppPage,
    skills: SkillsPageState,
    sandboxes: SandboxesPageState,
    coder: AgentWindowState,
    reviewer: AgentWindowState,
    auditor: AgentWindowState,
    theme: Theme,
    ai_available: bool,
    ai_settings: PublicAiSettings,
    agent_finish_sound: bool,
    agent_completion: AgentCompletionWatcher,
    review_rule: ReviewRule,
    audit_rule: AuditRule,
    ignore_globs: Vec<String>,
    pending_theme: Option<Theme>,
    ui_state_path: PathBuf,
    last_activity_poll: f64,
    last_review_poll: f64,
    refresh_pending: bool,
    last_refresh: Option<std::time::Instant>,
    reveal_detail: bool,
    pending_open_file: Option<(PathBuf, String)>,
    detail_view: DetailView,
    editor_restore: Vec<PersistedEditorTab>,
    editor_restore_active: Option<PersistedEditorTab>,
    history_layout: Option<CachedHistoryLayout>,
    history_layout_revision: u64,
    pending: HashMap<RequestId, PendingRequest>,
    sidebar_resized: bool,
    title_tab_drag: Option<TitleTabKey>,
    reviewer_restore: Vec<Option<PersistedAgentSession>>,
    reviewer_restore_active: Option<usize>,
    coder_restore: Vec<Option<PersistedAgentSession>>,
    coder_restore_active: Option<usize>,
    auditor_restore: Vec<Option<PersistedAgentSession>>,
    auditor_restore_active: Option<usize>,
    /// Open agent session tabs keyed by `(repo_path, session_id)`, mirrored
    /// into cross-process holds so their sandbox containers stay alive while
    /// the tab is open.
    open_session_repos: Vec<(PathBuf, String)>,
    /// Cross-process session holds for [`Self::open_session_repos`].
    open_session_holds: Vec<git_centola_backend::agent::sandbox::OpenSessionHold>,
    web: web::WebInterface,
}

impl CentolaApp {
    fn theme_color(&self) -> egui::Color32 {
        theme::accent_for(self.theme)
    }
}

impl eframe::App for CentolaApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        #[cfg(not(target_os = "macos"))]
        let _ = frame;
        if let Some(theme) = self.pending_theme.take() {
            theme::apply(ui.ctx(), theme);
        }
        self.drain_events(ui.ctx());
        self.sync_open_session_repos();
        self.sync_web_active_coder_sessions();
        if self.pump_web_interface() {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        self.poll_terminals(ui.ctx());
        self.poll_activity(ui);
        self.poll_reviewer_jobs(ui);
        self.graph.ai_available = self.ai_available;

        let palette = theme::active_palette(ui);
        self.sync_web_theme_palette(palette);
        let collapsed = self.workspace.sidebar_collapsed();
        let panel_id = if collapsed {
            "app-sidebar-collapsed"
        } else {
            "app-sidebar"
        };
        let size_range = if collapsed {
            egui::Rangef::new(SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_COLLAPSED_WIDTH)
        } else {
            egui::Rangef::new(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
        };
        let sidebar = egui::Panel::left(panel_id)
            .resizable(!collapsed)
            .default_size(self.sidebar_width())
            .size_range(size_range)
            .frame(
                egui::Frame::new()
                    .fill(palette.panel)
                    .inner_margin(self.sidebar_margin())
                    .stroke(egui::Stroke::new(SIDEBAR_BORDER_WIDTH, palette.border)),
            )
            .show(ui, |ui| self.sidebar(ui));
        if collapsed {
            self.sidebar_resized = false;
        } else {
            let width = sidebar.response.rect.width();
            let width_in_range = (SIDEBAR_MIN_WIDTH..=SIDEBAR_MAX_WIDTH).contains(&width);
            if width_in_range && (width - self.workspace.sidebar_width()).abs() > 0.5 {
                self.workspace.set_sidebar_width(width);
                self.sidebar_resized = true;
            }
            let dragging = ui.ctx().input(|input| input.pointer.any_down());
            if self.sidebar_resized && !dragging {
                self.persist_workspace();
                self.sidebar_resized = false;
            }
        }

        let _title_bar = egui::Panel::top("toolbar")
            .exact_size(TITLE_BAR_CONTENT_HEIGHT + 2.0 * TITLE_BAR_VERTICAL_MARGIN as f32)
            .frame(title_bar_frame(palette))
            .show(ui, |ui| {
                self.toolbar(ui);
            });
        paint_title_bar_border(ui, _title_bar.response.rect, palette);

        #[cfg(target_os = "macos")]
        {
            frame.set_traffic_lights_position(
                ui.ctx(),
                egui::Rangef::new(0.0, _title_bar.response.rect.height()),
                12.0,
            );
        }

        if self.page == AppPage::History {
            controls::show_status_bar_panel(ui, egui::Panel::bottom("status-bar"), palette, |ui| {
                self.status_bar(ui)
            });
        }

        let open_repos: Vec<_> = self
            .workspace
            .tabs()
            .iter()
            .filter_map(|tab| tab.repo.clone())
            .collect();
        let audit_instructions = self.audit_rule.instructions.clone();
        for window in [&mut self.coder, &mut self.reviewer, &mut self.auditor] {
            window.open_repos = open_repos.clone();
            window.audit_instructions = audit_instructions.clone();
            if let Some(repo) = &self.state.repo
                && !window.open_repos.iter().any(|open| open.id == repo.id)
            {
                window.open_repos.push(repo.clone());
            }
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(palette.canvas))
            .show(ui, |ui| {
                if self.page == AppPage::History {
                    self.repo_content(ui);
                } else {
                    self.page_content(ui);
                }
            });

        let viewport = ui.ctx().input(|input| input.viewport().clone());
        if !viewport.fullscreen.unwrap_or(false) && !self.dialogs.any_open() {
            paint_window_border(ui, palette.border);
        }
        let custom_resize = !cfg!(target_os = "macos")
            && !viewport.maximized.unwrap_or(false)
            && !viewport.fullscreen.unwrap_or(false);
        show_resize_handles(ui.ctx(), ui.ctx().content_rect(), custom_resize);

        let actions = self.dialogs.show_all(ui.ctx(), self.ai_available);
        self.handle_dialog_actions(ui.ctx(), actions);
        self.sync_diff_view(ui.ctx());
        self.sync_watcher();
        if let Some(remaining) = self.pending_watcher_stop() {
            ui.ctx().request_repaint_after(remaining);
        }
    }
}

impl Drop for CentolaApp {
    fn drop(&mut self) {
        self.persist_workspace();
        self.web.shutdown();
        self.open_session_holds.clear();
        self.cancel.cancel();
        self.watcher_repo = None;
        self.watcher_stop_deadline = None;
        self.watcher.take();
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_millis(250));
        }
    }
}

pub fn run() -> Result<(), Box<dyn Error>> {
    let paths = AppPaths::discover()?;
    host::integrate_desktop();
    let instance = host::claim_single_instance(&paths);
    if instance
        .as_ref()
        .is_some_and(|instance| !instance.is_single())
    {
        eprintln!("centola: another instance is already running");
        return Ok(());
    }

    #[allow(unused_mut)]
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([960.0, 600.0])
        .with_title(host::APP_NAME)
        .with_app_id(host::APP_ID)
        .with_icon(host::window_icon());

    // Windows/Linux get fully custom chrome. macOS keeps its native traffic
    // lights, but lets the content extend into a transparent title bar.
    #[cfg(not(target_os = "macos"))]
    {
        viewport = viewport.with_decorations(false);
    }
    #[cfg(target_os = "macos")]
    {
        viewport = viewport
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
            .with_titlebar_buttons_shown(true)
            .with_movable_by_background(false);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let creator = Box::new(
        |context: &eframe::CreationContext<'_>| -> Result<
            Box<dyn eframe::App>,
            Box<dyn Error + Send + Sync>,
        > { Ok(Box::new(CentolaApp::new(context)?)) },
    );
    eframe::run_native(host::APP_NAME, options, creator)?;
    drop(instance);
    Ok(())
}

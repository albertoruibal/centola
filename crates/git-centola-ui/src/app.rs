use std::collections::HashMap;
use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use eframe::egui;
use egui_dock::{AllowedSplits, DockArea, DockState, TabViewer};
use git_centola_backend::{AppPaths, Backend, RepoWatcher, Settings, Theme, run_dispatcher};
use git_centola_types::{
    Command, CommandEnvelope, CommandKind, ConflictResolution, Event, PublicAiSettings, RefKind,
    RepoId, RequestId, ResetMode, ReviewChanges, ReviewRule, SessionKind, SettingsPatch,
    StashEntry, UiSettingsPatch, WorktreeInfo,
};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::agent::{
    AgentKey, AgentSession, AgentWindowKind, AgentWindowResponse, AgentWindowState,
    MergeRequestAction, PersistedAgentSession, ReviewStartTarget, ReviewerAction, ReviewerPanelTab,
    TABLE_SPACING, table_cell, table_row,
};
use crate::agent::{AuditorAction, CoderAction};
use crate::dates;
use crate::dialogs::{ConfirmIntent, DialogAction, Dialogs, NameMode, PromptIntent};
use crate::host;
use crate::icons::{self, Icon};
use crate::search::{branch_matches, filter_commits, tag_matches};
use crate::state::{AppState, HISTORY_PAGE_SIZE};
use crate::theme;
use crate::toasts::{ToastKind, Toasts};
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
    CachedHistoryLayout, HistorySnapshot, PanelKind, RepoKey, Workspace, default_dock,
    repo_dock_style,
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
use top_bar::*;
use window::*;
mod core;
mod detail_panel;
mod dialog_open;
mod dialogs;
mod events;
mod history;
mod menus;
mod merge_requests_panel;
mod navigation;
mod operations_panel;
mod persistence;
mod refs_panels;
mod repo_helpers;
mod session_actions;
mod status_bar;
mod status_panel;
mod tab_dock;
mod tabs;
mod terminal;
mod top_bar;
mod terminal_panel;
#[cfg(test)]
mod tests;
mod toolbar;
mod worktree_panels;

const REFRESH_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(100);
const ACTIVITY_POLL_SECONDS: f64 = 0.75;

/// Height of the controls inside the combined title bar / toolbar row.
pub struct CentolaApp {
    state: AppState,
    workspace: Workspace,
    commands: mpsc::Sender<CommandEnvelope>,
    event_tx: mpsc::Sender<Event>,
    event_rx: mpsc::Receiver<Event>,
    cancel: CancellationToken,
    runtime: Option<Runtime>,
    watcher: Option<RepoWatcher>,
    next_request: u64,
    graph: GraphInteraction,
    diff_viewer: DiffViewer,
    diff_view: DiffView,
    dialogs: Dialogs,
    page: AppPage,
    coder: AgentWindowState,
    reviewer: AgentWindowState,
    auditor: AgentWindowState,
    toasts: Toasts,
    theme: Theme,
    ai_available: bool,
    ai_settings: PublicAiSettings,
    review_rule: ReviewRule,
    pending_theme: Option<Theme>,
    ui_state_path: PathBuf,
    last_notice: Option<String>,
    last_error: Option<String>,
    last_activity_poll: f64,
    last_review_poll: f64,
    refresh_pending: bool,
    last_refresh: Option<std::time::Instant>,
    reveal_detail: bool,
    detail_view: DetailView,
    history_layout: Option<CachedHistoryLayout>,
    history_layout_revision: u64,
    pending: HashMap<RequestId, PendingRequest>,
    repo_dock_suspended: bool,
    pending_persist: bool,
    reviewer_restore: Vec<Option<PersistedAgentSession>>,
    reviewer_restore_active: Option<usize>,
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
        let now = ui.input(|input| input.time);
        self.drain_events(now, ui.ctx());
        self.poll_activity(ui);
        self.poll_reviewer_jobs(ui);
        self.graph.ai_available = self.ai_available;

        let palette = theme::active_palette(ui);
        egui::Panel::left("app-sidebar")
            .resizable(false)
            .exact_size(self.sidebar_width())
            .frame(
                egui::Frame::new()
                    .fill(palette.panel)
                    .inner_margin(egui::Margin::symmetric(8, 8))
                    .stroke(egui::Stroke::new(1.0, palette.border)),
            )
            .show(ui, |ui| self.sidebar(ui));

        let _title_bar = egui::Panel::top("toolbar")
            .exact_size(
                TITLE_BAR_CONTENT_HEIGHT + 2.0 * TITLE_BAR_VERTICAL_MARGIN as f32,
            )
            .frame(
                egui::Frame::new()
                    .fill(palette.canvas)
                    .inner_margin(egui::Margin {
                        left: 0,
                        right: if cfg!(target_os = "macos") { 10 } else { 0 },
                        top: TITLE_BAR_VERTICAL_MARGIN,
                        bottom: TITLE_BAR_VERTICAL_MARGIN,
                    }),
            )
            .show(ui, |ui| {
                self.toolbar(ui);
            });

        #[cfg(target_os = "macos")]
        {
            frame.set_traffic_lights_position(
                ui.ctx(),
                egui::Rangef::new(0.0, _title_bar.response.rect.height()),
                12.0,
            );
        }

        egui::Panel::bottom("status-bar")
            .frame(
                egui::Frame::new()
                    .fill(palette.canvas)
                    .inner_margin(egui::Margin {
                        left: 12,
                        right: 12,
                        top: 3,
                        bottom: 3,
                    }),
            )
            .show(ui, |ui| self.status_bar(ui));

        let open_repos: Vec<_> = self
            .workspace
            .tabs()
            .iter()
            .filter_map(|tab| tab.repo.clone())
            .collect();
        for window in [&mut self.coder, &mut self.reviewer, &mut self.auditor] {
            window.open_repos = open_repos.clone();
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
                    if self.workspace.tabs().is_empty() {
                        self.repo_content(ui);
                    } else {
                        self.repo_tab_dock(ui);
                    }
                } else {
                    self.page_content(ui);
                }
            });

        let viewport = ui.ctx().input(|input| input.viewport().clone());
        if !viewport.fullscreen.unwrap_or(false) && !self.dialogs.any_open() {
            paint_window_border(ui, palette.border_strong);
        }
        let custom_resize = !cfg!(target_os = "macos")
            && !viewport.maximized.unwrap_or(false)
            && !viewport.fullscreen.unwrap_or(false);
        show_resize_handles(ui.ctx(), ui.ctx().content_rect(), custom_resize);

        let actions = self.dialogs.show_all(ui.ctx(), self.ai_available);
        self.handle_dialog_actions(ui.ctx(), actions);
        self.sync_diff_view(ui.ctx());
        self.toasts.show(ui);
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
}

impl Drop for CentolaApp {
    fn drop(&mut self) {
        self.persist_workspace();
        self.cancel.cancel();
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

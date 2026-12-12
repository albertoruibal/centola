use std::collections::HashMap;
use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use eframe::egui;
use egui_dock::{AllowedSplits, DockArea, DockState, TabViewer};
use git_centola_backend::{AppPaths, Backend, RepoWatcher, Settings, Theme, run_dispatcher};
use git_centola_types::{
    Command, CommandEnvelope, CommandKind, ConflictResolution, Event, RefKind, RepoId, RequestId,
    ResetMode, ReviewChanges, SettingsPatch, StashEntry, UiSettingsPatch, WorktreeInfo,
};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::coding_agent::CodingAgentAction;
use crate::dates;
use crate::dialogs::{
    ConfirmIntent, DialogAction, Dialogs, NameMode, PromptIntent, WorktreeInputIntent,
};
use crate::host;
use crate::icons::{self, Icon};
use crate::review::{
    AgentKey, AgentSession, AgentWindowResponse, AgentWindowState, MergeRequestAction,
    PersistedAgentSession, ReviewAction, ReviewPanelTab, TABLE_SPACING, table_cell, table_row,
};
use crate::search::{branch_matches, filter_commits, tag_matches};
use crate::state::{AppState, HISTORY_PAGE_SIZE};
use crate::theme;
use crate::toasts::{ToastKind, Toasts};
use crate::widgets::commit_graph::{
    CommitGraph, GraphAction, GraphInteraction, GraphLayout, ROW_HEIGHT,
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

const REFRESH_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(100);
const ACTIVITY_POLL_SECONDS: f64 = 0.75;

/// Height of the controls inside the combined title bar / toolbar row.
const TITLE_BAR_CONTENT_HEIGHT: f32 = 30.0;
/// Vertical padding around the combined title bar / toolbar row.
const TITLE_BAR_VERTICAL_MARGIN: i8 = 5;
/// Left inset reserved by macOS for the native traffic-light buttons.
const MACOS_TRAFFIC_LIGHTS_INSET: f32 = 78.0;
/// Thickness of the invisible resize handles around an undecorated window.
const WINDOW_RESIZE_BORDER: f32 = 5.0;
/// Thickness of the visible outline around the whole window.
const WINDOW_BORDER_WIDTH: f32 = 1.0;

#[derive(Clone, Copy)]
struct ResizeBand {
    rect: egui::Rect,
    direction: egui::ResizeDirection,
    cursor: egui::CursorIcon,
}

/// Edge and corner hit regions for resizing an undecorated window.
///
/// The bands do not overlap, so a pointer near a corner only resolves to the
/// diagonal direction instead of both the edge and the corner.
fn resize_bands(rect: egui::Rect, border: f32) -> Vec<ResizeBand> {
    let mut bands = Vec::with_capacity(8);
    if rect.width() <= border * 2.0 || rect.height() <= border * 2.0 {
        return bands;
    }
    let left = rect.left();
    let right = rect.right();
    let top = rect.top();
    let bottom = rect.bottom();
    let inner_left = left + border;
    let inner_right = right - border;
    let inner_top = top + border;
    let inner_bottom = bottom - border;

    let edge_rect = |min: egui::Pos2, max: egui::Pos2| egui::Rect::from_min_max(min, max);
    bands.extend([
        ResizeBand {
            rect: edge_rect(
                egui::pos2(inner_left, top),
                egui::pos2(inner_right, inner_top),
            ),
            direction: egui::ResizeDirection::North,
            cursor: egui::CursorIcon::ResizeVertical,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(inner_left, inner_bottom),
                egui::pos2(inner_right, bottom),
            ),
            direction: egui::ResizeDirection::South,
            cursor: egui::CursorIcon::ResizeVertical,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(left, inner_top),
                egui::pos2(inner_left, inner_bottom),
            ),
            direction: egui::ResizeDirection::West,
            cursor: egui::CursorIcon::ResizeHorizontal,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(inner_right, inner_top),
                egui::pos2(right, inner_bottom),
            ),
            direction: egui::ResizeDirection::East,
            cursor: egui::CursorIcon::ResizeHorizontal,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(right - border, top),
                egui::pos2(right, top + border),
            ),
            direction: egui::ResizeDirection::NorthEast,
            cursor: egui::CursorIcon::ResizeNeSw,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(left, top),
                egui::pos2(left + border, top + border),
            ),
            direction: egui::ResizeDirection::NorthWest,
            cursor: egui::CursorIcon::ResizeNwSe,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(right - border, bottom - border),
                egui::pos2(right, bottom),
            ),
            direction: egui::ResizeDirection::SouthEast,
            cursor: egui::CursorIcon::ResizeNwSe,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(left, bottom - border),
                egui::pos2(left + border, bottom),
            ),
            direction: egui::ResizeDirection::SouthWest,
            cursor: egui::CursorIcon::ResizeNeSw,
        },
    ]);
    bands
}

/// Paint a thin outline around the whole client area.
fn paint_window_border(ui: &egui::Ui, color: egui::Color32) {
    ui.painter().rect_stroke(
        ui.ctx().content_rect(),
        egui::CornerRadius::ZERO,
        egui::Stroke::new(WINDOW_BORDER_WIDTH, color),
        egui::StrokeKind::Inside,
    );
}

/// Draw invisible resize handles over the outer few pixels of the window.
fn show_resize_handles(ctx: &egui::Context, rect: egui::Rect, enabled: bool) {
    if !enabled {
        return;
    }
    for (index, band) in resize_bands(rect, WINDOW_RESIZE_BORDER)
        .into_iter()
        .enumerate()
    {
        let area_id = egui::Id::unique(("centola-window-resize-handle", index));
        egui::Area::new(area_id)
            .order(egui::Order::Foreground)
            .fixed_pos(band.rect.min)
            .movable(false)
            .constrain(false)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_min_size(band.rect.size());
                let response = ui.interact(band.rect, area_id.with("drag"), egui::Sense::drag());
                if response.hovered() {
                    ui.ctx().set_cursor_icon(band.cursor);
                }
                if response.drag_started_by(egui::PointerButton::Primary) {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::BeginResize(band.direction));
                }
            });
    }
}

fn same_path(left: &std::path::Path, right: &std::path::Path) -> bool {
    if left == right {
        return true;
    }
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn pending_action_label(command: &Command) -> Option<String> {
    let kind = command.kind();
    if !kind.is_user_initiated() {
        return None;
    }
    Some(match command {
        Command::CheckoutBranch { name, .. } => format!("checking out {name}"),
        Command::FastForwardBranch { name, target, .. } => {
            format!("fast-forwarding {name} to {target}")
        }
        Command::Push { remote, branch, .. } => format!("pushing {branch} to {remote}"),
        Command::Pull { remote, branch, .. } => format!("pulling {branch} from {remote}"),
        Command::Fetch { .. } => "fetching remote branches".to_owned(),
        Command::Commit { .. } => "committing".to_owned(),
        Command::MergeBranch { branch, .. } => format!("merging {branch}"),
        Command::Rebase { upstream, .. } => format!("rebasing onto {upstream}"),
        Command::ExecuteRebase { onto, .. } => format!("rebasing onto {onto}"),
        Command::CherryPick { id, .. } => format!("cherry-picking {id}"),
        Command::Revert { id, .. } => format!("reverting {id}"),
        Command::Reset { target, .. } => format!("resetting to {target}"),
        Command::CreateBranch { name, .. } => format!("creating branch {name}"),
        Command::DeleteBranch { name, .. } => format!("deleting branch {name}"),
        Command::RenameBranch { name, new_name, .. } => {
            format!("renaming branch {name} to {new_name}")
        }
        Command::RenameRemoteBranch { name, new_name, .. } => {
            format!("renaming remote branch {name} to {new_name}")
        }
        Command::CreateTag { name, .. } => format!("creating tag {name}"),
        Command::DeleteTag { name, .. } => format!("deleting tag {name}"),
        Command::StashPush { .. } => "stashing changes".to_owned(),
        Command::StashApply { selector, .. } => format!("applying {selector}"),
        Command::StashPop { selector, .. } => format!("popping {selector}"),
        Command::StashDrop { selector, .. } => format!("dropping {selector}"),
        Command::UpdateSubmodule { path, .. } => match path {
            Some(path) => format!("updating submodule {path}"),
            None => "updating submodules".to_owned(),
        },
        Command::AddSubmodule { url, .. } => format!("adding submodule {url}"),
        Command::DeinitSubmodule { path, .. } => format!("deinitializing submodule {path}"),
        Command::AddWorktree { path, .. } => format!("adding worktree {}", path.display()),
        Command::RemoveWorktree { path, .. } => format!("removing worktree {}", path.display()),
        Command::MoveWorktree { path, to, .. } => {
            format!("moving worktree {} to {}", path.display(), to.display())
        }
        Command::LockWorktree { path, .. } => format!("locking worktree {}", path.display()),
        Command::UnlockWorktree { path, .. } => format!("unlocking worktree {}", path.display()),
        _ => kind.as_str().to_owned(),
    })
}

#[derive(Debug)]
enum UiAction {
    ContinueOperation,
    SkipOperation,
    AbortOperation,
    LoadConflictSides(String),
    ResolveConflictSide {
        path: String,
        side: ConflictResolution,
    },
    ProposeConflictFix(String),
    CheckoutBranch {
        name: String,
        remote: bool,
    },
    DeleteBranch {
        name: String,
        force: bool,
        remote: bool,
    },
    DeleteTag(String),
    TestRemote(String),
    UpdateSubmodule {
        path: Option<String>,
        remote: bool,
        init: bool,
    },
    SyncSubmodules,
    DeinitSubmodule {
        path: String,
        force: bool,
    },
    SubmoduleLog(String),
    OpenWorktree(PathBuf),
    LockWorktree(PathBuf),
    UnlockWorktree(PathBuf),
    RemoveWorktree {
        path: PathBuf,
        force: bool,
    },
    PruneWorktrees,
    LoadDiff {
        id: String,
        path: String,
    },
    LoadWorktreeDiff {
        path: String,
        old_path: Option<String>,
    },
    StagePaths(Vec<String>),
    UnstagePaths(Vec<String>),
    StashApply(String),
    StashPop(String),
    StashDrop(String),
    StashPush,
    MergeBranch,
    Reset,
    CherryPick(String),
    Revert(String),
    ReviewWithAi(String),
    CompareWithBranch(String),
}

#[derive(Debug, Clone)]
enum PendingTarget {
    MergeRequests {
        tab: usize,
    },
    MergeRequestStart {
        tab: usize,
        iid: u64,
    },
    AgentStart {
        repo: RepoId,
        changes: Box<ReviewChanges>,
    },
    AgentNewSession {
        repo: RepoId,
    },
    AgentWindowCoding {
        key: AgentKey,
    },
    AgentCodingSessions {
        repo: RepoId,
    },
    AgentSession {
        session_id: String,
    },
    AgentSessions {
        repo: RepoId,
    },
    AgentRestore {
        repo: RepoId,
        position: usize,
        selected_file: usize,
        panel: ReviewPanelTab,
        show_hidden_comments: bool,
        active: bool,
    },
    CodingAgent {
        tab: usize,
    },
    Push {
        remote: String,
        branch: String,
        force_with_lease: bool,
    },
    WorkspaceRepo,
    CompareDialog,
}

#[derive(Debug, Clone)]
struct PendingRequest {
    target: Option<PendingTarget>,
    repo: Option<RepoId>,
    kind: CommandKind,
    label: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum DetailView {
    #[default]
    Empty,
    Commit,
    PendingChanges,
    Conflicts,
}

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
    agent: AgentWindowState,
    toasts: Toasts,
    theme: Theme,
    ai_available: bool,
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
    agent_restore: Vec<Option<PersistedAgentSession>>,
    agent_restore_active: Option<usize>,
}

impl CentolaApp {
    pub fn new(
        creation_context: &eframe::CreationContext<'_>,
    ) -> Result<Self, Box<dyn Error + Send + Sync>> {
        let paths = AppPaths::discover()?;
        let settings = Settings::load(&paths).unwrap_or_default();
        let diff_view = settings.ui.diff_view;
        let ai_available = settings.public().ai.is_configured();
        let ui_state_path = paths.state_dir().join("ui-state.json");
        let mut workspace = Workspace::load(&ui_state_path);
        let agent_restore_state = workspace.take_agent_restore();
        let agent_restore = agent_restore_state.sessions.into_iter().map(Some).collect();
        let agent_restore_active = agent_restore_state.active;
        theme::apply(&creation_context.egui_ctx, settings.ui.theme);
        store_layout(&creation_context.egui_ctx, diff_view);
        let diff_viewer = DiffViewer::with_layout(diff_view);

        let backend = Backend::new(paths)?;
        let (commands, command_rx) = mpsc::channel(64);
        let (event_tx, event_rx) = mpsc::channel(256);
        let cancel = CancellationToken::new();
        let runtime = Runtime::new()?;
        runtime.spawn(run_dispatcher(
            backend,
            command_rx,
            event_tx.clone(),
            cancel.clone(),
        ));

        let mut app = Self {
            state: AppState::default(),
            workspace,
            commands,
            event_tx,
            event_rx,
            cancel,
            runtime: Some(runtime),
            watcher: None,
            next_request: 1,
            graph: GraphInteraction::default(),
            diff_viewer,
            diff_view,
            dialogs: Dialogs::default(),
            agent: AgentWindowState::default(),
            toasts: Toasts::default(),
            theme: settings.ui.theme,
            ai_available,
            pending_theme: None,
            ui_state_path,
            last_notice: None,
            last_error: None,
            last_activity_poll: 0.0,
            last_review_poll: 0.0,
            refresh_pending: false,
            last_refresh: None,
            reveal_detail: false,
            detail_view: DetailView::default(),
            history_layout: None,
            history_layout_revision: 0,
            pending: HashMap::new(),
            repo_dock_suspended: false,
            pending_persist: false,
            agent_restore,
            agent_restore_active,
        };

        if let Some(path) = host::initial_repository() {
            app.state.repo_path = path.display().to_string();
            app.send(Command::OpenRepo { path });
        } else if let Some(path) = app.workspace.active_path() {
            app.state.repo_path = path.display().to_string();
            app.send(Command::OpenRepo { path });
        }
        app.open_workspace_repos();
        Ok(app)
    }

    fn open_workspace_repos(&mut self) {
        let paths: Vec<PathBuf> = self
            .workspace
            .tabs()
            .iter()
            .filter(|tab| tab.repo.is_none())
            .map(|tab| tab.path.clone())
            .collect();
        for path in paths {
            self.send_with(
                Command::OpenRepo { path },
                Some(PendingTarget::WorkspaceRepo),
            );
        }
    }

    fn repo_path_for(&self, repo: RepoId) -> Option<PathBuf> {
        self.state
            .repo
            .as_ref()
            .filter(|info| info.id == repo)
            .map(|info| info.path.clone())
            .or_else(|| {
                self.workspace.tabs().iter().find_map(|tab| {
                    tab.repo
                        .as_ref()
                        .filter(|info| info.id == repo)
                        .map(|info| info.path.clone())
                })
            })
    }

    /// Reload agent sessions for a repository that just became available.
    fn restore_agent_sessions_for_repo(&mut self, repo: &git_centola_types::RepoInfo) {
        for position in 0..self.agent_restore.len() {
            let matches = self.agent_restore[position]
                .as_ref()
                .is_some_and(|entry| same_path(&entry.repo_path, &repo.path));
            if !matches {
                continue;
            }
            let Some(entry) = self.agent_restore[position].take() else {
                continue;
            };
            let active = self.agent_restore_active == Some(position);
            self.send_with(
                Command::LoadReviewSession {
                    repo: repo.id,
                    session_id: entry.session_id,
                },
                Some(PendingTarget::AgentRestore {
                    repo: repo.id,
                    position,
                    selected_file: entry.selected_file,
                    panel: entry.panel,
                    show_hidden_comments: entry.show_hidden_comments,
                    active,
                }),
            );
        }
    }

    fn send(&mut self, command: Command) {
        self.send_with(command, None);
    }

    fn push_branch(
        &mut self,
        repo: RepoId,
        remote: String,
        branch: String,
        force_with_lease: bool,
    ) {
        self.dialogs
            .sync
            .start("Pushing…", format!("{branch} → {remote}"));
        self.send_with(
            Command::Push {
                repo,
                remote: remote.clone(),
                branch: branch.clone(),
                set_upstream: false,
                force_with_lease,
            },
            Some(PendingTarget::Push {
                remote,
                branch,
                force_with_lease,
            }),
        );
    }

    fn send_with(&mut self, command: Command, target: Option<PendingTarget>) {
        let request_id = RequestId(self.next_request);
        self.next_request += 1;
        let kind = command.kind();
        let label = pending_action_label(&command);
        if matches!(command, Command::Cancel { .. }) {
            if let Err(error) = self
                .commands
                .try_send(CommandEnvelope::new(request_id, command))
            {
                self.state.error = Some(format!("backend unavailable: {error}"));
            }
            return;
        }
        if matches!(command, Command::LogPage { .. }) {
            self.state.track_log_page(request_id);
        }
        self.pending.insert(
            request_id,
            PendingRequest {
                target,
                repo: self.repo_id(),
                kind,
                label,
            },
        );
        if let Err(error) = self
            .commands
            .try_send(CommandEnvelope::new(request_id, command))
        {
            self.pending.remove(&request_id);
            self.state.error = Some(format!("backend unavailable: {error}"));
        }
    }

    /// Reload the local view immediately, then fetch every remote so all
    /// remote-tracking branches (and deletions) reach the graph.
    fn fetch_and_refresh(&mut self) {
        self.refresh();
        if let Some(repo) = self.repo_id() {
            self.send(Command::Fetch { repo });
        }
    }

    fn refresh(&mut self) {
        let now = std::time::Instant::now();
        if self
            .last_refresh
            .is_some_and(|last| now.duration_since(last) < REFRESH_DEBOUNCE)
        {
            self.refresh_pending = true;
            return;
        }
        self.last_refresh = Some(now);
        self.refresh_pending = false;
        self.send_refresh_commands();
    }

    fn send_refresh_commands(&mut self) {
        let Some(repo) = self.repo_id() else {
            return;
        };
        self.send(Command::Status { repo });
        self.send(Command::LogPage {
            repo,
            skip: 0,
            limit: HISTORY_PAGE_SIZE as u32,
        });
        self.send(Command::Refs { repo });
        self.send(Command::Stashes { repo });
        self.send(Command::Conflicts { repo });
        self.send(Command::Remotes { repo });
        self.send(Command::RemoteStatus { repo });
        self.send(Command::Submodules { repo });
        self.send(Command::Worktrees { repo });
        self.send(Command::Activity);
    }

    fn poll_activity(&mut self, ui: &egui::Ui) {
        let now = ui.input(|input| input.time);
        if now - self.last_activity_poll >= ACTIVITY_POLL_SECONDS {
            self.last_activity_poll = now;
            self.send(Command::Activity);
        }
    }

    fn drain_events(&mut self, now: f64) {
        let mut opened = None;
        while let Ok(event) = self.event_rx.try_recv() {
            if matches!(
                &event,
                Event::CommandCompleted {
                    result: git_centola_types::CommandResult::PushCompleted
                        | git_centola_types::CommandResult::PullCompleted { .. },
                    ..
                } | Event::CommandFailed { .. }
            ) {
                self.dialogs.sync.close();
            }
            let pending = match &event {
                Event::CommandCompleted { request_id, .. }
                | Event::CommandFailed { request_id, .. } => self.pending.remove(request_id),
                _ => None,
            };
            let workspace_repo = matches!(
                pending.as_ref().and_then(|request| request.target.as_ref()),
                Some(PendingTarget::WorkspaceRepo)
            );
            if let Event::CommandCompleted {
                result: git_centola_types::CommandResult::RepoOpened { repo },
                ..
            } = &event
            {
                if workspace_repo {
                    self.workspace.attach_repo(repo);
                    self.restore_agent_sessions_for_repo(repo);
                } else {
                    opened = Some(repo.clone());
                }
            }
            let stale = pending
                .as_ref()
                .and_then(|request| request.repo)
                .is_some_and(|repo| self.repo_id() != Some(repo));
            let rejected_push = match (&event, pending.as_ref()) {
                (
                    Event::CommandFailed { error, .. },
                    Some(PendingRequest {
                        target:
                            Some(PendingTarget::Push {
                                remote,
                                branch,
                                force_with_lease,
                            }),
                        ..
                    }),
                ) if error.code == "push_rejected" && !*force_with_lease => {
                    Some((remote.clone(), branch.clone()))
                }
                _ => None,
            };
            if let Event::CommandCompleted {
                result:
                    git_centola_types::CommandResult::SettingsLoaded { settings }
                    | git_centola_types::CommandResult::SettingsUpdated { settings },
                ..
            } = &event
            {
                self.set_ai_available(settings.ai.is_configured());
            }
            self.route_review_event(&event, pending);
            self.dialogs.handle_event(&event);
            if !stale && !workspace_repo {
                self.state.apply_event(event);
                if let Some((remote, branch)) = rejected_push
                    && !self.dialogs.confirm.open
                {
                    self.state.error = None;
                    self.dialogs.confirm.ask(
                        "Push rejected",
                        format!(
                            "The remote rejected the push of {branch} to {remote} because it has commits you do not have. Force-push with lease to overwrite it?"
                        ),
                        "Force-push",
                        true,
                        Some(
                            "Force-pushing replaces the remote branch. With lease, git refuses if the remote changed since your last fetch."
                                .to_owned(),
                        ),
                        ConfirmIntent::ForcePush { remote, branch },
                    );
                }
            }
        }

        let notice = self.state.notice.clone();
        if notice != self.last_notice {
            if let Some(notice) = &notice {
                self.toasts.push(notice.clone(), ToastKind::Info, now);
            }
            self.last_notice = notice;
        }
        let error = self.state.error.clone();
        if error != self.last_error {
            if let Some(error) = &error {
                self.toasts.push(error.clone(), ToastKind::Error, now);
            }
            self.last_error = error;
        }

        if let Some(repo) = opened {
            self.stash_active_history();
            let index = self.workspace.open_repo(repo.clone());
            self.restore_agent_sessions_for_repo(&repo);
            self.workspace.set_active(index);
            let selection = self.workspace.tabs()[index].selection.clone();
            self.state.clear_repo_data();
            self.reset_history_layout();
            self.restore_history(index);
            self.state.selected_commit = selection.selected_commit.clone();
            self.detail_view = if selection.selected_commit.is_some() {
                DetailView::Commit
            } else {
                DetailView::Empty
            };
            self.state.diff_path = selection.diff_path.clone();
            self.state.search = selection.search;
            self.state.branch_search = selection.branch_search;
            self.state.tag_search = selection.tag_search;
            self.graph.zoom = selection.graph_zoom;
            self.graph.pan_x = selection.graph_pan_x;
            self.state.needs_refresh = true;
            self.start_watcher(repo);
            if let Some(id) = selection.selected_commit
                && let Some(repo) = self.repo_id()
            {
                self.send(Command::CommitDetails { repo, id });
            }
            self.persist_workspace();
        }

        if self.state.needs_refresh {
            self.state.needs_refresh = false;
            self.refresh();
        }
        if self.refresh_pending
            && self
                .last_refresh
                .is_some_and(|last| last.elapsed() >= REFRESH_DEBOUNCE)
        {
            self.refresh();
        }
    }

    fn route_to_agent_session(
        &mut self,
        target: Option<&PendingTarget>,
        result: &git_centola_types::CommandResult,
    ) -> bool {
        if let Some(PendingTarget::AgentSession { session_id }) = target
            && let Some(index) = self.agent.session_index(session_id)
        {
            self.agent.sessions[index].handle_result(result);
            return true;
        }
        false
    }

    fn route_review_failure(&mut self, message: &str, pending: Option<PendingRequest>) {
        let Some(target) = pending.and_then(|pending| pending.target) else {
            return;
        };
        match target {
            PendingTarget::MergeRequests { tab } | PendingTarget::MergeRequestStart { tab, .. } => {
                if let Some(tab) = self.workspace.tabs_mut().get_mut(tab) {
                    tab.merge_requests.loading = false;
                    tab.merge_requests.sessions_loading = false;
                    tab.merge_requests.status = message.to_owned();
                }
            }
            PendingTarget::AgentStart { .. } | PendingTarget::AgentNewSession { .. } => {
                self.agent.open = true;
            }
            PendingTarget::AgentWindowCoding { key } => {
                if let Some(index) = self.agent.index_of_key(key)
                    && let Some(agent) = self.agent.sessions[index].agent.as_mut()
                {
                    agent.status = message.to_owned();
                    agent.starting = false;
                }
            }
            PendingTarget::AgentCodingSessions { .. } => {
                self.agent.saved_status = message.to_owned();
            }
            PendingTarget::AgentSession { session_id } => {
                if let Some(index) = self.agent.session_index(&session_id) {
                    self.agent.sessions[index].status = message.to_owned();
                }
            }
            PendingTarget::CodingAgent { tab } => {
                if let Some(tab) = self.workspace.tabs_mut().get_mut(tab) {
                    tab.coding_agent.status = message.to_owned();
                    tab.coding_agent.starting = false;
                }
            }
            _ => {}
        }
    }

    fn route_review_event(&mut self, event: &Event, pending: Option<PendingRequest>) {
        let Event::CommandCompleted { result, .. } = event else {
            if let Event::CommandFailed { error, .. } = event {
                self.route_review_failure(&error.message, pending);
            }
            return;
        };
        use git_centola_types::CommandResult as R;
        let target = pending.and_then(|pending| pending.target);

        if let Some(PendingTarget::CodingAgent { tab }) = target.as_ref()
            && let Some(tab) = self.workspace.tabs_mut().get_mut(*tab)
            && tab.coding_agent.apply_result(result)
        {
            return;
        }

        if let Some(PendingTarget::AgentWindowCoding { key }) = target.as_ref()
            && let Some(index) = self.agent.index_of_key(*key)
            && let Some(agent) = self.agent.sessions[index].agent.as_mut()
            && agent.apply_result(result)
        {
            return;
        }

        if let R::ReviewStatus { job } | R::ReviewResumed { job } = result {
            if let Some(index) = self.agent.session_index(&job.id) {
                self.agent.sessions[index].handle_result(result);
            }
            return;
        }

        match result {
            R::ReviewStarted { job } => {
                if let Some(PendingTarget::AgentStart { repo, changes }) = target.as_ref() {
                    let mut session = AgentSession::with_job(*repo, *changes.clone(), job.clone());
                    if let Some(path) = self.repo_path_for(*repo) {
                        session.repo_path = path;
                    }
                    self.agent.add_session(session);
                    self.persist_workspace();
                }
            }
            R::ReviewStartedWithChanges { job, changes } => {
                if let Some(PendingTarget::AgentNewSession { repo }) = target.as_ref() {
                    let mut session = AgentSession::with_job(*repo, changes.clone(), job.clone());
                    if let Some(path) = self.repo_path_for(*repo) {
                        session.repo_path = path;
                    }
                    self.agent.add_session(session);
                    self.persist_workspace();
                }
            }
            R::ReviewSessionLoaded { view } => match target.as_ref() {
                Some(PendingTarget::AgentNewSession { repo }) => {
                    let mut session = AgentSession::from_view(*repo, view.clone());
                    if let Some(path) = self.repo_path_for(*repo) {
                        session.repo_path = path;
                    }
                    if let Some(index) = self.agent.session_index(&view.session.id) {
                        let key = self.agent.sessions[index].id;
                        session.id = key;
                        self.agent.sessions[index] = session;
                        self.agent.set_active_index(index);
                        self.agent.open = true;
                    } else {
                        self.agent.add_session(session);
                    }
                    self.persist_workspace();
                }
                Some(PendingTarget::AgentRestore {
                    repo,
                    position,
                    selected_file,
                    panel,
                    show_hidden_comments,
                    active,
                }) => {
                    let mut session = AgentSession::from_view(*repo, view.clone());
                    if let Some(path) = self.repo_path_for(*repo) {
                        session.repo_path = path;
                    }
                    session.selected_file = *selected_file;
                    session.panel = *panel;
                    session.show_hidden_comments = *show_hidden_comments;
                    session.status = format!("restored session {}", view.session.id);
                    let key = self.agent.insert_session_at(*position, session);
                    if *active {
                        self.agent.set_active_key(key);
                    }
                    self.persist_workspace();
                }
                _ => {}
            },
            R::ReviewSessions { sessions } => {
                if let Some(PendingTarget::MergeRequests { tab }) = target.as_ref()
                    && let Some(tab) = self.workspace.tabs_mut().get_mut(*tab)
                {
                    tab.merge_requests.handle_result(result);
                }
                if let Some(PendingTarget::AgentSessions { repo }) = target.as_ref()
                    && self
                        .agent
                        .saved_repo
                        .is_none_or(|selected| selected == *repo)
                {
                    self.agent.saved_repo = Some(*repo);
                    self.agent.saved_sessions = sessions.clone();
                    self.agent.saved_status = format!("{} saved session(s)", sessions.len());
                }
            }
            R::AgentSessions { sessions } => {
                if let Some(PendingTarget::AgentCodingSessions { repo }) = target.as_ref()
                    && self
                        .agent
                        .saved_repo
                        .is_none_or(|selected| selected == *repo)
                {
                    self.agent.saved_repo = Some(*repo);
                    self.agent.saved_agent_sessions = sessions.clone();
                }
            }
            R::ReviewChanges { changes } => {
                if let Some(PendingTarget::MergeRequestStart { tab, iid }) = target.as_ref() {
                    let repo = self
                        .workspace
                        .tabs()
                        .get(*tab)
                        .and_then(|tab| tab.repo.as_ref())
                        .map(|repo| repo.id);
                    if let Some(repo) = repo {
                        self.state.notice = Some(format!("starting review of #{iid}"));
                        self.send_with(
                            Command::StartReview {
                                repo,
                                changes: Box::new(changes.clone()),
                                provider_id: None,
                                rule: None,
                            },
                            Some(PendingTarget::AgentStart {
                                repo,
                                changes: Box::new(changes.clone()),
                            }),
                        );
                    }
                }
            }
            R::ReviewRequests { requests } => {
                if let Some(PendingTarget::MergeRequests { tab }) = target.as_ref()
                    && let Some(tab) = self.workspace.tabs_mut().get_mut(*tab)
                {
                    tab.merge_requests.handle_result(result);
                }
                let _ = requests;
            }
            R::ReviewSessionDeleted { deleted } => {
                if let Some(PendingTarget::AgentSessions { repo }) = target.as_ref()
                    && self
                        .agent
                        .saved_repo
                        .is_none_or(|selected| selected == *repo)
                {
                    let pending = self.agent.pending_delete.take();
                    if *deleted {
                        if let Some(id) = pending {
                            self.agent.saved_sessions.retain(|session| session.id != id);
                        }
                        self.agent.saved_status = "deleted review session".to_owned();
                    } else {
                        self.agent.saved_status = "could not delete review session".to_owned();
                    }
                }
            }
            R::ReviewPaused { .. }
            | R::ReviewCancelled { .. }
            | R::ReviewSessionSaved { .. }
            | R::ReviewPosted { .. }
            | R::ReviewBranchCheckedOut { .. } => {
                if !self.route_to_agent_session(target.as_ref(), result)
                    && let Some(PendingTarget::MergeRequests { tab }) = target.as_ref()
                    && let Some(tab) = self.workspace.tabs_mut().get_mut(*tab)
                {
                    tab.merge_requests.handle_result(result);
                }
            }
            R::ReviewApproved => {
                if !self.route_to_agent_session(target.as_ref(), result)
                    && let Some(PendingTarget::MergeRequests { tab }) = target.as_ref()
                {
                    let repo = self
                        .workspace
                        .tabs()
                        .get(*tab)
                        .and_then(|tab| tab.repo.as_ref())
                        .map(|repo| repo.id);
                    if let Some(tab) = self.workspace.tabs_mut().get_mut(*tab) {
                        tab.merge_requests.handle_result(result);
                    }
                    if let Some(repo) = repo {
                        self.send_with(
                            Command::ListReviewRequests { repo },
                            Some(PendingTarget::MergeRequests { tab: *tab }),
                        );
                    }
                }
            }
            _ => {}
        }
    }

    fn poll_review_jobs(&mut self, ui: &egui::Ui) {
        let now = ui.input(|input| input.time);
        if now - self.last_review_poll < 1.0 {
            return;
        }
        self.last_review_poll = now;
        let polls: Vec<(RepoId, String)> = self
            .agent
            .sessions
            .iter()
            .filter_map(|session| {
                session
                    .running_job_id()
                    .map(|job_id| (session.repo, job_id.to_owned()))
            })
            .collect();
        for (repo, job_id) in polls {
            self.send_with(
                Command::ReviewStatus {
                    repo,
                    job_id: job_id.clone(),
                },
                Some(PendingTarget::AgentSession { session_id: job_id }),
            );
        }
    }

    fn start_watcher(&mut self, repo: git_centola_types::RepoInfo) {
        match RepoWatcher::spawn(
            repo.git_dir.clone(),
            repo.path.clone(),
            repo.id,
            self.event_tx.clone(),
        ) {
            Ok(watcher) => self.watcher = Some(watcher),
            Err(error) => self.state.error = Some(format!("file watcher failed: {error}")),
        }
    }

    fn repo_id(&self) -> Option<RepoId> {
        self.state.repo.as_ref().map(|repo| repo.id)
    }

    fn pending_files(&self) -> Vec<&git_centola_types::StatusFile> {
        if !self.state.conflicts.is_empty() {
            return Vec::new();
        }
        self.state
            .status
            .as_ref()
            .filter(|status| !status.clean)
            .map(|status| {
                status
                    .files
                    .iter()
                    .filter(|file| !file.status.is_unmerged())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn pending_changes(&self) -> usize {
        self.pending_files().len()
    }

    fn in_flight_action(&self) -> Option<String> {
        let active_repo = self.repo_id();
        self.pending
            .iter()
            .filter(|(_, request)| request.kind.is_user_initiated())
            .filter(|(_, request)| request.repo.is_none() || request.repo == active_repo)
            .filter(|(_, request)| !matches!(request.target, Some(PendingTarget::WorkspaceRepo)))
            .max_by_key(|(request_id, _)| request_id.0)
            .map(|(_, request)| {
                request
                    .label
                    .clone()
                    .unwrap_or_else(|| request.kind.as_str().to_owned())
            })
    }

    fn selected_stash(&self) -> Option<StashEntry> {
        let id = self.state.selected_commit.as_deref()?;
        self.state
            .stashes
            .iter()
            .find(|stash| stash.id == id)
            .cloned()
    }

    fn clear_commit_selection(&mut self) {
        self.state.selected_commit = None;
        self.state.commit_details = None;
        self.state.diff = None;
        self.state.diff_path = None;
    }

    fn select_stash(&mut self, selector: &str) {
        let Some(stash) = self
            .state
            .stashes
            .iter()
            .find(|stash| stash.selector == selector)
            .cloned()
        else {
            self.state.notice = Some(format!("selected {selector}"));
            return;
        };
        self.state.commit_details = None;
        self.state.diff = None;
        self.state.diff_path = None;
        self.state.selected_commit = Some(stash.id.clone());
        self.detail_view = DetailView::Commit;
        if let Some(repo) = self.repo_id() {
            self.send(Command::CommitDetails { repo, id: stash.id });
        }
        self.reveal_detail = true;
    }

    fn branch(&self) -> String {
        self.state
            .status
            .as_ref()
            .and_then(|status| status.branch.clone())
            .unwrap_or_else(|| "main".to_owned())
    }

    fn persist_active_selection(&mut self) {
        let selected_commit = self.state.selected_commit.clone();
        let diff_path = self.state.diff_path.clone();
        let search = self.state.search.clone();
        let branch_search = self.state.branch_search.clone();
        let tag_search = self.state.tag_search.clone();
        let graph = self.graph.clone();
        if let Some(tab) = self.workspace.active_tab_mut() {
            tab.selection.selected_commit = selected_commit;
            tab.selection.diff_path = diff_path;
            tab.selection.search = search;
            tab.selection.branch_search = branch_search;
            tab.selection.tag_search = tag_search;
            tab.selection.graph_zoom = graph.zoom;
            tab.selection.graph_pan_x = graph.pan_x;
            if let Some((_, panel)) = tab.dock.find_active_focused() {
                tab.selection.active_panel = *panel;
            }
        }
    }

    fn persist_workspace(&mut self) {
        if self.repo_dock_suspended {
            self.pending_persist = true;
            return;
        }
        self.persist_active_selection();
        let mut agent_state = self.agent.persisted();
        for entry in self.agent_restore.iter().flatten() {
            let already_stored = agent_state.sessions.iter().any(|session| {
                session.repo_path == entry.repo_path && session.session_id == entry.session_id
            });
            if !already_stored {
                agent_state.sessions.push(entry.clone());
            }
        }
        self.workspace.set_agent_state(agent_state);
        if let Err(error) = self.workspace.save(&self.ui_state_path) {
            self.state.error = Some(format!("could not save UI state: {error}"));
        }
    }

    fn stash_active_history(&mut self) {
        if !self.state.history_loaded {
            return;
        }
        let Some(index) = self.workspace.active_index() else {
            return;
        };
        let layout = if self.history_layout_revision == self.state.history_revision {
            self.history_layout.take()
        } else {
            None
        };
        let snapshot = HistorySnapshot {
            commits: std::mem::take(&mut self.state.commits),
            stashes: std::mem::take(&mut self.state.stashes),
            operation: self.state.history_operation.or_else(|| {
                self.state
                    .status
                    .as_ref()
                    .and_then(|status| status.operation)
            }),
            status: self.state.status.clone(),
            exhausted: self.state.history_exhausted,
            layout,
        };
        if let Some(tab) = self.workspace.tabs_mut().get_mut(index) {
            tab.history = Some(snapshot);
        }
    }

    fn restore_history(&mut self, index: usize) {
        let snapshot = self
            .workspace
            .tabs_mut()
            .get_mut(index)
            .and_then(|tab| tab.history.take());
        if let Some(snapshot) = snapshot {
            self.state.commits = snapshot.commits;
            self.state.stashes = snapshot.stashes;
            self.state.status = snapshot.status;
            self.state.history_exhausted = snapshot.exhausted;
            self.state.history_loaded = true;
            self.state.history_operation = snapshot.operation;
            self.history_layout = snapshot.layout;
        } else {
            self.history_layout = None;
        }
        self.history_layout_revision = self.state.history_revision;
    }

    fn reset_history_layout(&mut self) {
        self.history_layout = None;
        self.history_layout_revision = self.state.history_revision;
    }

    #[cfg(test)]
    fn activate_tab(&mut self, index: usize) {
        if self.activate_tab_inner(index) {
            self.persist_workspace();
        }
    }

    fn activate_tab_inner(&mut self, index: usize) -> bool {
        if self.workspace.active_index() == Some(index) {
            return false;
        }
        self.persist_active_selection();
        self.stash_active_history();
        self.workspace.set_active(index);
        let Some(tab) = self.workspace.tabs().get(index) else {
            return false;
        };
        let repo = tab.repo.clone();
        let path = tab.path.clone();
        let selection = tab.selection.clone();
        self.state.repo = repo.clone();
        self.state.repo_path = path.display().to_string();
        self.state.search = selection.search;
        self.state.branch_search = selection.branch_search;
        self.state.tag_search = selection.tag_search;
        self.state.selected_commit = selection.selected_commit.clone();
        self.state.diff_path = selection.diff_path.clone();
        self.state.commit_details = None;
        self.state.diff = None;
        self.state.clear_repo_data();
        self.reset_history_layout();
        self.restore_history(index);
        self.state.selected_commit = selection.selected_commit.clone();
        self.detail_view = if selection.selected_commit.is_some() {
            DetailView::Commit
        } else {
            DetailView::Empty
        };
        self.state.diff_path = selection.diff_path;
        self.graph.zoom = selection.graph_zoom;
        self.graph.pan_x = selection.graph_pan_x;
        if let Some(repo) = repo {
            self.start_watcher(repo);
            self.state.needs_refresh = true;
            if let Some(id) = self.state.selected_commit.clone()
                && let Some(repo) = self.repo_id()
            {
                self.send(Command::CommitDetails { repo, id });
            }
            if let (Some(id), Some(path)) = (
                self.state.selected_commit.clone(),
                self.state.diff_path.clone(),
            ) && let Some(repo) = self.repo_id()
            {
                self.send(Command::Diff { repo, id, path });
            }
        } else {
            self.send(Command::OpenRepo { path });
        }
        true
    }

    fn close_tab(&mut self, index: usize, display_position: Option<usize>) {
        let active_before = self.workspace.active_path();
        let closing_active = self.workspace.active_index() == Some(index);
        let closing_repo = self
            .workspace
            .tabs()
            .get(index)
            .and_then(|tab| tab.repo.as_ref().map(|repo| repo.id));
        if closing_active {
            self.persist_active_selection();
        }
        self.workspace.close_at(index, display_position);
        if let Some(repo) = closing_repo {
            self.send(Command::CloseRepo { repo });
        }
        let Some(active) = self.workspace.active_index() else {
            self.state = AppState::default();
            self.detail_view = DetailView::Empty;
            self.reset_history_layout();
            self.persist_workspace();
            return;
        };
        if !closing_active && self.workspace.active_path() == active_before {
            self.persist_workspace();
            return;
        }
        let Some(tab) = self.workspace.tabs().get(active) else {
            return;
        };
        let repo = tab.repo.clone();
        let path = tab.path.clone();
        let selection = tab.selection.clone();
        self.state = AppState::default();
        self.reset_history_layout();
        self.state.repo = repo.clone();
        self.state.repo_path = path.display().to_string();
        self.state.search = selection.search;
        self.state.branch_search = selection.branch_search;
        self.state.tag_search = selection.tag_search;
        self.state.selected_commit = selection.selected_commit;
        self.detail_view = if self.state.selected_commit.is_some() {
            DetailView::Commit
        } else {
            DetailView::Empty
        };
        self.state.diff_path = selection.diff_path;
        self.graph.zoom = selection.graph_zoom;
        self.graph.pan_x = selection.graph_pan_x;
        self.restore_history(active);
        if let Some(repo) = repo {
            self.start_watcher(repo);
            self.state.needs_refresh = true;
        } else {
            self.send(Command::OpenRepo { path });
        }
        self.persist_workspace();
    }

    fn toggle_agent(&mut self) {
        if self.ai_available {
            self.agent.open = !self.agent.open;
        }
    }

    fn set_ai_available(&mut self, available: bool) {
        self.ai_available = available;
        if !available {
            self.agent.open = false;
            self.dialogs.ai_conflict.open = false;
        }
    }

    fn start_terminal(&mut self) {
        let Some(index) = self.workspace.active_index() else {
            return;
        };
        let Some((path, common_dir)) = self
            .workspace
            .tabs()
            .get(index)
            .and_then(|tab| tab.repo.as_ref())
            .map(|repo| (repo.path.clone(), repo.git_dir.clone()))
        else {
            return;
        };
        self.workspace.reveal_terminal(index);
        let mut error = None;
        {
            let tab = &mut self.workspace.tabs_mut()[index];
            if !tab.terminals.contains_key(&path) {
                match TerminalSession::spawn_for_repo(&path, &common_dir, 24, 80) {
                    Ok(session) => {
                        tab.terminals.insert(path.clone(), session);
                    }
                    Err(message) => error = Some(format!("terminal failed: {message}")),
                }
            }
            tab.active_terminal = Some(path);
        }
        if let Some(error) = error {
            self.state.error = Some(error);
        }
        self.persist_workspace();
    }

    fn terminal_open_at(&self, index: usize) -> bool {
        self.workspace.tabs().get(index).is_some_and(|tab| {
            tab.dock
                .main_surface()
                .find_tab(&PanelKind::Terminal)
                .is_some()
        })
    }

    fn terminal_open(&self) -> bool {
        self.workspace
            .active_index()
            .is_some_and(|index| self.terminal_open_at(index))
    }

    fn close_terminal_at(&mut self, index: usize) {
        {
            let Some(tab) = self.workspace.tabs_mut().get_mut(index) else {
                return;
            };
            let Some((node, tab_index)) = tab.dock.main_surface().find_tab(&PanelKind::Terminal)
            else {
                return;
            };
            let _ = tab.dock.main_surface_mut().remove_tab((node, tab_index));
            tab.terminals.clear();
            tab.terminal_failed.clear();
            tab.active_terminal = None;
        }
        self.persist_workspace();
    }

    fn open_commit(&mut self) {
        let files = self
            .state
            .status
            .as_ref()
            .map(|status| status.files.clone())
            .unwrap_or_default();
        self.dialogs.commit.open(files.clone());
        if let Some(repo) = self.repo_id() {
            for file in files {
                self.send(Command::WorktreeDiff {
                    repo,
                    path: file.path,
                    old_path: file.old_path,
                });
            }
        }
    }

    fn compare_with_branch(&mut self, branch: String) {
        let Some(repo) = self.repo_id() else {
            return;
        };
        let base = self
            .state
            .status
            .as_ref()
            .and_then(|status| status.branch.clone())
            .unwrap_or_else(|| "HEAD".to_owned());
        let head = branch;
        self.dialogs.compare.start(base.clone(), head.clone());
        self.send_with(
            Command::CompareChanges { repo, base, head },
            Some(PendingTarget::CompareDialog),
        );
    }

    fn open_rebase(&mut self, onto: String) {
        self.dialogs.rebase.start(onto);
    }

    fn rebase_onto(&mut self, upstream: String) {
        if let Some(repo) = self.repo_id() {
            self.send(Command::Rebase { repo, upstream });
        }
    }

    fn open_reset(&mut self, target: String) {
        self.dialogs.reset.start(target);
    }

    fn open_stash(&mut self) {
        self.dialogs.stash.start();
    }

    fn open_worktree(&mut self, start_point: String) {
        self.dialogs.worktree.start(start_point, self.branch());
    }

    fn open_new_worktree(&mut self) {
        let start_point = if self.selected_stash().is_some() {
            "HEAD".to_owned()
        } else {
            self.state
                .selected_commit
                .clone()
                .unwrap_or_else(|| "HEAD".to_owned())
        };
        self.dialogs.worktree.start(start_point, String::new());
    }

    fn open_name(&mut self, mode: NameMode, reference: String) {
        self.dialogs.name.start(mode, reference);
    }

    fn open_cherry_pick(&mut self, id: String) {
        let parents = self
            .state
            .commits
            .iter()
            .find(|commit| commit.id == id)
            .map(|commit| commit.parents.clone())
            .unwrap_or_default();
        self.dialogs.cherry_pick.start(id, self.branch(), parents);
    }

    fn tag_menu(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        target: &str,
        actions: &mut Vec<UiAction>,
    ) {
        theme::menu_title(ui, format!("Tag {name}"));
        if ui.button("Checkout").clicked() {
            actions.push(UiAction::CheckoutBranch {
                name: name.to_owned(),
                remote: false,
            });
            ui.close();
        }
        if ui.button("Create branch here…").clicked() {
            self.open_name(NameMode::Branch, target.to_owned());
            ui.close();
        }
        if ui.button("Create tag here…").clicked() {
            self.open_name(NameMode::Tag, target.to_owned());
            ui.close();
        }
        if ui.button("Cherry-pick…").clicked() {
            self.open_cherry_pick(target.to_owned());
            ui.close();
        }
        if ui.button("Rebase onto this tag").clicked() {
            self.rebase_onto(target.to_owned());
            ui.close();
        }
        if ui.button("Interactive rebase…").clicked() {
            self.open_rebase(target.to_owned());
            ui.close();
        }
        if ui.button("Reset…").clicked() {
            self.open_reset(target.to_owned());
            ui.close();
        }
        if ui.button("Create worktree here…").clicked() {
            self.open_worktree(target.to_owned());
            ui.close();
        }
        ui.add_space(8.0);
        if ui.button("Copy tag name").clicked() {
            ui.ctx().copy_text(name.to_owned());
            ui.close();
        }
        if ui.button("Delete tag").clicked() {
            actions.push(UiAction::DeleteTag(name.to_owned()));
            ui.close();
        }
    }

    fn branch_menu(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        remote: bool,
        actions: &mut Vec<UiAction>,
    ) {
        theme::menu_title(ui, format!("Branch {name}"));
        if ui.button("Checkout").clicked() {
            actions.push(UiAction::CheckoutBranch {
                name: name.to_owned(),
                remote,
            });
            ui.close();
        }
        if ui.button("Copy branch name").clicked() {
            ui.ctx().copy_text(name.to_owned());
            ui.close();
        }
        if ui.button("Compare with this branch").clicked() {
            actions.push(UiAction::CompareWithBranch(name.to_owned()));
            ui.close();
        }
        if ui.button("Rebase onto this branch").clicked() {
            self.rebase_onto(name.to_owned());
            ui.close();
        }
        if ui.button("Interactive rebase…").clicked() {
            self.open_rebase(name.to_owned());
            ui.close();
        }
        ui.add_space(8.0);
        if remote {
            let (remote_name, branch) = name
                .split_once('/')
                .map(|(remote, branch)| (remote.to_owned(), branch.to_owned()))
                .unwrap_or_else(|| ("origin".to_owned(), name.to_owned()));
            if ui.button("Rename remote branch…").clicked() {
                self.dialogs.prompt.start(
                    format!("Rename {name}"),
                    "New name",
                    branch,
                    PromptIntent::RenameRemoteBranch {
                        remote: remote_name,
                        name: name.to_owned(),
                    },
                );
                ui.close();
            }
        } else if ui.button("Rename branch…").clicked() {
            self.dialogs.prompt.start(
                "Rename branch",
                "New name",
                name.to_owned(),
                PromptIntent::RenameBranch {
                    name: name.to_owned(),
                },
            );
            ui.close();
        }
        let delete_label = if remote {
            "Delete remote branch"
        } else {
            "Delete branch"
        };
        if ui.button(delete_label).clicked() {
            actions.push(UiAction::DeleteBranch {
                name: name.to_owned(),
                force: false,
                remote,
            });
            ui.close();
        }
    }

    fn submodule_menu(&mut self, ui: &mut egui::Ui, path: &str, actions: &mut Vec<UiAction>) {
        theme::menu_title(ui, format!("Submodule {path}"));
        if ui.button("Update").clicked() {
            actions.push(UiAction::UpdateSubmodule {
                path: Some(path.to_owned()),
                remote: false,
                init: true,
            });
            ui.close();
        }
        if ui.button("Log").clicked() {
            actions.push(UiAction::SubmoduleLog(path.to_owned()));
            ui.close();
        }
        if ui.button("Deinit").clicked() {
            actions.push(UiAction::DeinitSubmodule {
                path: path.to_owned(),
                force: false,
            });
            ui.close();
        }
    }

    fn worktree_menu(
        &mut self,
        ui: &mut egui::Ui,
        worktree: &WorktreeInfo,
        actions: &mut Vec<UiAction>,
    ) {
        let path = &worktree.path;
        let current = self
            .state
            .repo
            .as_ref()
            .is_some_and(|repo| repo.path.as_path() == path.as_path());
        theme::menu_title(ui, format!("Worktree {}", path.display()));
        if !current && !worktree.bare && worktree.prunable.is_none() && ui.button("Open").clicked()
        {
            actions.push(UiAction::OpenWorktree(path.clone()));
            ui.close();
        }
        if ui.button("Copy path").clicked() {
            ui.ctx().copy_text(path.display().to_string());
            ui.close();
        }
        ui.separator();
        if worktree.locked.is_some() {
            if ui.button("Unlock").clicked() {
                actions.push(UiAction::UnlockWorktree(path.clone()));
                ui.close();
            }
        } else if ui.button("Lock…").clicked() {
            actions.push(UiAction::LockWorktree(path.clone()));
            ui.close();
        }
        if ui.button("Move…").clicked() {
            self.dialogs.worktree_input.start(
                WorktreeInputIntent::Move { path: path.clone() },
                "Move worktree",
                "New path",
                path.display().to_string(),
            );
            ui.close();
        }
        if !current {
            ui.separator();
            if ui.button("Remove").clicked() {
                actions.push(UiAction::RemoveWorktree {
                    path: path.clone(),
                    force: false,
                });
                ui.close();
            }
            if ui.button("Force remove").clicked() {
                actions.push(UiAction::RemoveWorktree {
                    path: path.clone(),
                    force: true,
                });
                ui.close();
            }
        }
    }

    fn conflict_menu(&mut self, ui: &mut egui::Ui, path: &str, actions: &mut Vec<UiAction>) {
        theme::menu_title(ui, format!("Conflict {path}"));
        if ui.button("Open resolver…").clicked() {
            actions.push(UiAction::LoadConflictSides(path.to_owned()));
            ui.close();
        }
        if ui.button("Use current file").clicked() {
            actions.push(UiAction::ResolveConflictSide {
                path: path.to_owned(),
                side: ConflictResolution::Ours,
            });
            ui.close();
        }
        if ui.button("Use incoming file").clicked() {
            actions.push(UiAction::ResolveConflictSide {
                path: path.to_owned(),
                side: ConflictResolution::Theirs,
            });
            ui.close();
        }
        if self.ai_available && ui.button("Fix with AI…").clicked() {
            actions.push(UiAction::ProposeConflictFix(path.to_owned()));
            ui.close();
        }
        ui.add_space(8.0);
        if ui.button("Copy path").clicked() {
            ui.ctx().copy_text(path.to_owned());
            ui.close();
        }
    }

    fn open_settings(&mut self) {
        self.dialogs.settings.start(self.theme);
        self.send(Command::GetSettings);
    }

    fn open_conflict(&mut self, path: String) {
        self.dialogs.conflict.operation = self
            .state
            .status
            .as_ref()
            .and_then(|status| status.operation);
        self.dialogs.conflict.start(path.clone());
        if let Some(repo) = self.repo_id() {
            self.send(Command::ConflictSides { repo, path });
        }
    }

    fn open_submodule_log(&mut self, path: String) {
        self.dialogs.submodule_log.start(path.clone());
        if let Some(repo) = self.repo_id() {
            self.send(Command::SubmoduleLog {
                repo,
                path,
                limit: 100,
            });
        }
    }

    fn open_diff_loading(&mut self, path: String, subtitle: String) {
        self.dialogs.diff.start_loading(path, subtitle);
    }

    fn apply_diff_view(&mut self, ctx: &egui::Context, layout: DiffView) {
        self.diff_view = layout;
        self.diff_viewer.layout = layout;
        self.dialogs.diff.viewer.layout = layout;
        self.dialogs.commit.viewer.layout = layout;
        store_layout(ctx, layout);
    }

    fn sync_diff_view(&mut self, ctx: &egui::Context) {
        let Some(layout) = shared_layout(ctx) else {
            return;
        };
        if layout == self.diff_view {
            return;
        }
        self.apply_diff_view(ctx, layout);
        self.send(Command::UpdateSettings {
            patch: Box::new(SettingsPatch {
                ui: Some(UiSettingsPatch {
                    diff_view: Some(layout),
                    ..UiSettingsPatch::default()
                }),
                ..SettingsPatch::default()
            }),
        });
    }

    fn handle_dialog_actions(&mut self, ctx: &egui::Context, actions: Vec<DialogAction>) {
        let repo = self.repo_id();
        for action in actions {
            match action {
                DialogAction::Commit { message, paths } => {
                    if let Some(repo) = repo {
                        let total = self
                            .state
                            .status
                            .as_ref()
                            .map(|status| status.files.len())
                            .unwrap_or(paths.len());
                        let all = total == paths.len();
                        if !all && !paths.is_empty() {
                            self.send(Command::StagePaths {
                                repo,
                                paths: paths.clone(),
                            });
                        }
                        self.send(Command::Commit { repo, message, all });
                    }
                }
                DialogAction::GenerateCommitMessage { paths } => {
                    if !self.ai_available {
                        continue;
                    }
                    if let Some(repo) = repo {
                        self.send(Command::GenerateCommitMessage {
                            repo,
                            paths,
                            provider_id: None,
                        });
                    }
                }
                DialogAction::LoadRebasePlan { onto } => {
                    if let Some(repo) = repo {
                        self.send(Command::RebasePlan { repo, onto });
                    }
                }
                DialogAction::ExecuteRebase { onto, items } => {
                    if let Some(repo) = repo {
                        self.send(Command::ExecuteRebase { repo, onto, items });
                    }
                }
                DialogAction::Reset { target, mode } => {
                    if let Some(repo) = repo {
                        self.send(Command::Reset { repo, target, mode });
                    }
                }
                DialogAction::Stash {
                    message,
                    include_untracked,
                } => {
                    if let Some(repo) = repo {
                        self.send(Command::StashPush {
                            repo,
                            message,
                            include_untracked,
                        });
                    }
                }
                DialogAction::AddWorktree {
                    path,
                    branch,
                    start_point,
                } => {
                    if let Some(repo) = repo {
                        let create_branch = start_point.is_none();
                        if let Some(start_point) = start_point {
                            self.send(Command::CreateBranch {
                                repo,
                                name: branch.clone(),
                                start_point: Some(start_point),
                            });
                        }
                        self.send(Command::AddWorktree {
                            repo,
                            path,
                            branch,
                            create_branch,
                        });
                    }
                }
                DialogAction::CreateBranch { name, start_point } => {
                    if let Some(repo) = repo {
                        self.send(Command::CreateBranch {
                            repo,
                            name,
                            start_point,
                        });
                    }
                }
                DialogAction::CreateTag { name, target } => {
                    if let Some(repo) = repo {
                        self.send(Command::CreateTag { repo, name, target });
                    }
                }
                DialogAction::CherryPick {
                    id,
                    mainline,
                    record,
                } => {
                    if let Some(repo) = repo {
                        self.send(Command::CherryPick {
                            repo,
                            id,
                            mainline,
                            record,
                        });
                    }
                }
                DialogAction::UpdateSettings { patch } => {
                    if let Some(layout) = patch.ui.as_ref().and_then(|ui| ui.diff_view) {
                        self.apply_diff_view(ctx, layout);
                    }
                    self.send(Command::UpdateSettings { patch });
                }
                DialogAction::LoadAiModels { provider_id } => {
                    self.send(Command::ListAiModels { provider_id });
                }
                DialogAction::TestAi { provider_id } => {
                    self.send(Command::TestAi { provider_id });
                }
                DialogAction::TestForge { forge } => {
                    self.send(Command::ForgeTest { forge: Some(forge) });
                }
                DialogAction::LoadContents {
                    hash,
                    path,
                    old_path,
                } => {
                    self.dialogs.code.start(path.clone(), hash.clone());
                    if let Some(repo) = repo {
                        self.send(Command::FileContents {
                            repo,
                            hash,
                            path,
                            old_path,
                        });
                    }
                }
                DialogAction::ResolveConflict { path, content } => {
                    if let Some(repo) = repo {
                        self.send(Command::ResolveConflict {
                            repo,
                            path,
                            content,
                        });
                    }
                }
                DialogAction::ResolveSide { path, side } => {
                    if let Some(repo) = repo {
                        self.send(Command::ResolveConflictSide { repo, path, side });
                    }
                }
                DialogAction::ProposeConflictFix { path, provider_id } => {
                    if !self.ai_available {
                        continue;
                    }
                    self.dialogs.ai_conflict.start(path.clone());
                    if let Some(repo) = repo {
                        self.send(Command::ProposeConflictFix {
                            repo,
                            path,
                            provider_id,
                        });
                    }
                }
                DialogAction::ApplyConflictFix {
                    path,
                    kind,
                    content,
                } => {
                    if let Some(repo) = repo {
                        self.send(Command::ApplyConflictFix {
                            repo,
                            path,
                            kind,
                            content,
                        });
                    }
                }
                DialogAction::SubmoduleLog { path } => {
                    if let Some(repo) = repo {
                        self.send(Command::SubmoduleLog {
                            repo,
                            path,
                            limit: 100,
                        });
                    }
                }
                DialogAction::ReviewLog { job_id, index } => {
                    let repo = self.dialogs.review_log.repo().or(repo);
                    if let Some(repo) = repo {
                        self.send(Command::ReviewLog {
                            repo,
                            job_id,
                            index: index as u32,
                        });
                    }
                }
                DialogAction::ExportReviewLog {
                    job_id,
                    suggested_name,
                } => {
                    let repo = self.dialogs.review_log.repo().or(repo);
                    if let Some(repo) = repo
                        && let Some(path) = host::save_model_log(&suggested_name)
                    {
                        self.send(Command::ExportReviewLog { repo, job_id, path });
                    }
                }
                DialogAction::ResumeReviewAtStep { job_id, index } => {
                    if let Some(repo) = repo {
                        self.send(Command::ResumeReviewAtStep {
                            repo,
                            job_id,
                            index: index as u32,
                        });
                    }
                }
                DialogAction::CheckoutReview { iid, kind, branch } => {
                    if let Some(repo) = repo {
                        self.send(Command::CheckoutReviewBranch {
                            repo,
                            iid,
                            kind,
                            branch,
                        });
                    }
                }
                DialogAction::ApproveReview { iid, forge } => {
                    if let Some(repo) = repo {
                        self.send(Command::ApproveReview { repo, iid, forge });
                    }
                }
                DialogAction::StartCompareReview { base, head } => {
                    if !self.ai_available {
                        continue;
                    }
                    if let Some(repo) = repo {
                        self.dialogs.compare.open = false;
                        self.agent.open = true;
                        self.send_with(
                            Command::StartCompareReview {
                                repo,
                                base,
                                head,
                                provider_id: None,
                                rule: None,
                            },
                            Some(PendingTarget::AgentNewSession { repo }),
                        );
                    }
                }
                DialogAction::Confirm(intent) => {
                    let Some(repo) = repo else {
                        continue;
                    };
                    match intent {
                        ConfirmIntent::DeleteBranch {
                            name,
                            force,
                            remote,
                        } => {
                            self.send(Command::DeleteBranch {
                                repo,
                                name,
                                force,
                                remote,
                            });
                        }
                        ConfirmIntent::DeleteTag { name } => {
                            self.send(Command::DeleteTag { repo, name });
                        }
                        ConfirmIntent::DeleteStash { selector } => {
                            self.send(Command::StashDrop { repo, selector });
                        }
                        ConfirmIntent::RemoveWorktree { path, force } => {
                            self.send(Command::RemoveWorktree { repo, path, force });
                        }
                        ConfirmIntent::HardReset { target } => {
                            self.send(Command::Reset {
                                repo,
                                target,
                                mode: ResetMode::Hard,
                            });
                        }
                        ConfirmIntent::ForcePush { remote, branch } => {
                            self.dialogs.sync.start(
                                "Force-pushing…",
                                format!("{branch} → {remote} (with lease)"),
                            );
                            self.send(Command::Push {
                                repo,
                                remote,
                                branch,
                                set_upstream: false,
                                force_with_lease: true,
                            });
                        }
                        ConfirmIntent::MergeAgent { tab, job_id } => {
                            if let Some(repo) = self
                                .workspace
                                .tabs()
                                .get(tab)
                                .and_then(|tab| tab.repo.as_ref())
                                .map(|repo| repo.id)
                            {
                                self.send_with(
                                    Command::MergeAgentResult { repo, job_id },
                                    Some(PendingTarget::CodingAgent { tab }),
                                );
                            }
                        }
                        ConfirmIntent::MergeAgentSession { key, job_id } => {
                            if let Some(index) = self.agent.index_of_key(key) {
                                let repo = self.agent.sessions[index].repo;
                                self.send_with(
                                    Command::MergeAgentResult { repo, job_id },
                                    Some(PendingTarget::AgentWindowCoding { key }),
                                );
                            }
                        }
                        ConfirmIntent::Generic => {}
                    }
                }
                DialogAction::Prompt { intent, value } => {
                    let Some(repo) = repo else {
                        continue;
                    };
                    match intent {
                        PromptIntent::RenameBranch { name } => {
                            self.send(Command::RenameBranch {
                                repo,
                                name,
                                new_name: value,
                            });
                        }
                        PromptIntent::RenameRemoteBranch { remote, name } => {
                            self.send(Command::RenameRemoteBranch {
                                repo,
                                remote,
                                name,
                                new_name: value,
                            });
                        }
                        PromptIntent::MoveWorktree { path } => {
                            self.send(Command::MoveWorktree {
                                repo,
                                path,
                                to: value.into(),
                            });
                        }
                        PromptIntent::LockWorktree { path } => {
                            self.send(Command::LockWorktree {
                                repo,
                                path,
                                reason: Some(value),
                            });
                        }
                    }
                }
                DialogAction::SetTheme(theme) => {
                    self.theme = theme;
                    self.pending_theme = Some(theme);
                    self.send(Command::UpdateSettings {
                        patch: Box::new(SettingsPatch {
                            ui: Some(UiSettingsPatch {
                                theme: Some(theme),
                                ..UiSettingsPatch::default()
                            }),
                            theme: Some(theme),
                            ..SettingsPatch::default()
                        }),
                    });
                }
                DialogAction::CloseAll => {}
            }
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let mut refresh = false;
        let mut push = false;
        let mut pull = false;
        let has_repo = self.repo_id().is_some();
        let palette = theme::active_palette(ui);
        let active_index = self.workspace.active_index();
        let terminal_open = self.terminal_open();
        let dismiss_terminal = terminal_open
            && ui.input(|input| {
                input.pointer.any_click()
                    && input
                        .pointer
                        .interact_pos()
                        .is_some_and(|pos| ui.max_rect().contains(pos))
            });

        let viewport = ui.ctx().input(|input| input.viewport().clone());
        let maximized = viewport.maximized.unwrap_or(false);
        let fullscreen = viewport.fullscreen.unwrap_or(false);
        let drag_response = ui.interact(
            ui.max_rect(),
            egui::Id::unique("centola-title-bar-drag"),
            egui::Sense::click_and_drag(),
        );

        ui.horizontal(|ui| {
            ui.set_min_height(TITLE_BAR_CONTENT_HEIGHT);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !cfg!(target_os = "macos") {
                    let button_spacing = ui.spacing().item_spacing.x;
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if controls::window_control(ui, Icon::Close, "Close", true).clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    let (maximize_icon, maximize_tooltip) = if maximized {
                        (Icon::WindowRestore, "Restore")
                    } else {
                        (Icon::WindowMaximize, "Maximize")
                    };
                    if controls::window_control(ui, maximize_icon, maximize_tooltip, false)
                        .clicked()
                    {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                    }
                    if controls::window_control(ui, Icon::WindowMinimize, "Minimize", false)
                        .clicked()
                    {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                    ui.spacing_mut().item_spacing.x = button_spacing;
                    ui.add_space(6.0);
                }

                if icons::button(ui, Icon::Settings, "Settings", true).clicked() {
                    self.open_settings();
                }
                ui.add_space(4.0);
                if has_repo && controls::primary_button(ui, "Commit").clicked() {
                    self.open_commit();
                }
                ui.add_space(4.0);
                if controls::toolbar_button(ui, Icon::Terminal, "Terminal", "Terminal", has_repo)
                    .clicked()
                    && !terminal_open
                {
                    self.start_terminal();
                }
                if controls::toolbar_button(ui, Icon::Stash, "Stash", "Stash changes", has_repo)
                    .clicked()
                {
                    self.open_stash();
                }
                if let Some(status) = &self.state.status {
                    if status.behind > 0 {
                        controls::chip(ui, &format!("↓{}", status.behind), palette.warning);
                    }
                    if status.ahead > 0 {
                        controls::chip(ui, &format!("↑{}", status.ahead), palette.success);
                    }
                }
                if controls::toolbar_button(ui, Icon::Push, "Push", "Push", has_repo).clicked() {
                    push = true;
                }
                if controls::toolbar_button(ui, Icon::Pull, "Pull", "Pull", has_repo).clicked() {
                    pull = true;
                }
                if controls::toolbar_button(ui, Icon::Refresh, "Refresh", "Refresh", has_repo)
                    .clicked()
                {
                    refresh = true;
                }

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
                            if !self.state.search.is_empty()
                                && icons::small_button(ui, Icon::Close, "Clear search", true)
                                    .clicked()
                            {
                                self.state.search.clear();
                            }
                            ui.add(
                                egui::TextEdit::singleline(&mut self.state.search)
                                    .frame(egui::Frame::NONE)
                                    .align(egui::Align2::LEFT_CENTER)
                                    .font(theme::control_font())
                                    .hint_text("Search commits")
                                    .desired_width(160.0),
                            );
                            let (icon_rect, _) = ui
                                .allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                            icons::paint(ui.painter(), icon_rect, Icon::Search, palette.text_faint);
                        });
                    });

                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let inset = if cfg!(target_os = "macos") {
                        MACOS_TRAFFIC_LIGHTS_INSET
                    } else {
                        8.0
                    };
                    ui.add_space(inset);
                    if icons::logo_button(ui, "About Centola").clicked() {
                        self.dialogs.about.start();
                    }
                    ui.add_space(8.0);
                    if self.ai_available {
                        let review_running = self.agent.has_running_review();
                        let agent_tooltip = if review_running {
                            "Axente Centola · review in progress"
                        } else {
                            "Axente Centola"
                        };
                        if icons::agent_button(ui, review_running, agent_tooltip).clicked() {
                            self.toggle_agent();
                        }
                        ui.add_space(8.0);
                    }
                });
            });
        });

        if !fullscreen {
            if drag_response.drag_started_by(egui::PointerButton::Primary) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if drag_response.double_clicked_by(egui::PointerButton::Primary)
                && !drag_response.dragged()
            {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            }
        }

        if refresh {
            self.fetch_and_refresh();
        }
        if push && let Some(repo) = self.repo_id() {
            self.push_branch(repo, "origin".to_owned(), self.branch(), false);
        }
        if pull && let Some(repo) = self.repo_id() {
            self.send(Command::Pull {
                repo,
                remote: "origin".to_owned(),
                branch: self.branch(),
            });
        }
        if dismiss_terminal && let Some(index) = active_index {
            self.close_terminal_at(index);
        }
    }

    fn repo_tab_dock(&mut self, ui: &mut egui::Ui) {
        let mut dock = self.workspace.take_repo_dock();
        let reserve = repo_wants_arrows(
            ui,
            &dock,
            &self.workspace,
            crate::workspace::REPO_TAB_SPACING,
            crate::workspace::SIDEBAR_TAB_GUTTER as f32,
        )
        .unwrap_or(false);
        let order_before: Vec<RepoKey> = dock.main_surface().tabs().copied().collect();
        self.repo_dock_suspended = true;
        let mut viewer = RepoTabViewer {
            app: self,
            activated: false,
            open_requested: false,
        };
        DockArea::new(&mut dock)
            .id(egui::Id::unique("repo-tab-dock"))
            .style(repo_dock_style(ui, reserve))
            .allowed_splits(AllowedSplits::None)
            .show_add_buttons(true)
            .show_add_popup(false)
            .show_close_buttons(true)
            .show_leaf_close_all_buttons(false)
            .show_leaf_collapse_buttons(false)
            .hidable_tab_bars(false)
            .tab_context_menus(false)
            .show_inside(ui, &mut viewer);
        let activated = std::mem::take(&mut viewer.activated);
        let open_requested = std::mem::take(&mut viewer.open_requested);
        self.repo_dock_suspended = false;
        Self::repo_tab_arrows(ui, &mut dock, &self.workspace, reserve);
        self.workspace.put_repo_dock(dock);
        let order_after = self.workspace.repo_order();
        let removed: Vec<RepoKey> = order_before
            .iter()
            .copied()
            .filter(|key| !order_after.contains(key))
            .collect();
        let reordered = removed.is_empty() && order_before != order_after;
        for key in removed {
            if let Some(index) = self.workspace.index_of_key(key) {
                let position = order_before.iter().position(|candidate| *candidate == key);
                self.close_tab(index, position);
            }
        }
        if open_requested && let Some(path) = host::pick_repository_folder() {
            self.state.repo_path = path.display().to_string();
            self.send(Command::OpenRepo {
                path: self.state.repo_path.clone().into(),
            });
        }
        if activated || reordered || self.pending_persist {
            self.pending_persist = false;
            self.persist_workspace();
        }
    }

    fn reveal_detail_panel(&mut self, dock: &mut DockState<PanelKind>) {
        if std::mem::take(&mut self.reveal_detail)
            && let Some((node, tab)) = dock.main_surface().find_tab(&PanelKind::Commit)
        {
            let _ = dock.main_surface_mut().set_active_tab(node, tab);
        }
    }

    fn repo_content(&mut self, ui: &mut egui::Ui) {
        let Some(index) = self.workspace.active_index() else {
            if controls::empty_state(
                ui,
                "No repository open",
                "Open a local repository to browse history, review changes, and commit.",
                Some("Open repository"),
            ) && let Some(path) = host::pick_repository_folder()
            {
                self.state.repo_path = path.display().to_string();
                self.send(Command::OpenRepo {
                    path: self.state.repo_path.clone().into(),
                });
            }
            return;
        };
        self.repo_content_at(index, ui);
    }

    fn repo_content_at(&mut self, index: usize, ui: &mut egui::Ui) {
        let Some(key) = self.workspace.key_at(index) else {
            return;
        };
        let mut dock =
            std::mem::replace(&mut self.workspace.tabs_mut()[index].dock, default_dock());
        let had_terminal = dock.main_surface().find_tab(&PanelKind::Terminal).is_some();
        let reserve_tab_arrows = sidebar_wants_arrows(
            ui,
            &dock,
            crate::workspace::SIDEBAR_TAB_SPACING,
            crate::workspace::SIDEBAR_TAB_GUTTER as f32,
        )
        .unwrap_or(false);
        let palette = *theme::active_palette(ui);
        let close_terminal = {
            let mut viewer = RepoDockViewer {
                app: self,
                tab_index: index,
                palette,
                close_terminal: false,
            };
            DockArea::new(&mut dock)
                .id(egui::Id::unique(("panel-dock", key.0)))
                .style(crate::workspace::dock_style(ui, reserve_tab_arrows))
                .hidable_tab_bars(true)
                .show_add_buttons(false)
                .show_add_popup(false)
                .show_leaf_close_all_buttons(false)
                .show_leaf_collapse_buttons(false)
                .show_inside(ui, &mut viewer);
            viewer.close_terminal
        };
        Self::sidebar_tab_arrows(ui, &mut dock, reserve_tab_arrows);
        if close_terminal
            && let Some((node, tab)) = dock.main_surface().find_tab(&PanelKind::Terminal)
        {
            let _ = dock.main_surface_mut().remove_tab((node, tab));
        }
        self.reveal_detail_panel(&mut dock);
        let has_terminal = dock.main_surface().find_tab(&PanelKind::Terminal).is_some();
        self.workspace.tabs_mut()[index].dock = dock;
        if had_terminal && !has_terminal {
            let tab = &mut self.workspace.tabs_mut()[index];
            tab.terminals.clear();
            tab.terminal_failed.clear();
            tab.active_terminal = None;
            self.persist_workspace();
        }
    }

    fn sidebar_tab_arrows(ui: &mut egui::Ui, dock: &mut DockState<PanelKind>, reserve: bool) {
        let style = crate::workspace::dock_style(ui, reserve);
        let margin = style.tab_bar.inner_margin.left as f32;
        let spacing = style.tab.spacing;
        let bar_height = (style.tab_bar.height
            - style.tab_bar.inner_margin.top as f32
            - style.tab_bar.inner_margin.bottom as f32)
            .max(0.0);
        let bar_top = style.tab_bar.inner_margin.top as f32;
        let gutter = crate::workspace::SIDEBAR_TAB_GUTTER as f32;
        let mut any_wants = false;

        for (position, node) in dock.main_surface_mut().iter_mut().enumerate() {
            let egui_dock::Node::Leaf(leaf) = node else {
                continue;
            };
            if leaf.tab_bar_hidden
                || leaf.rect.width() <= 0.0
                || !leaf
                    .tabs
                    .iter()
                    .any(|tab| PanelKind::SIDEBAR_PANELS.contains(tab))
            {
                continue;
            }

            let content_width = sidebar_content_width(ui, &leaf.tabs, spacing);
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

            let (inner, left_rect, right_rect) = sidebar_arrow_rects(
                leaf.rect,
                margin,
                controls::TAB_SCROLL_ARROW_WIDTH,
                leaf.rect.min.y + bar_top,
                bar_height,
            );
            let available = inner.width().max(1.0);
            let overflow = (content_width - available).max(0.0);
            leaf.scroll = leaf.scroll.clamp(-overflow, 0.0);

            let arrow = controls::TAB_SCROLL_ARROW_WIDTH;
            let step = (available * 0.8).max(arrow);
            let id = egui::Id::unique(("sidebar-tabs", position));
            if controls::tab_scroll_arrow(
                ui,
                id.with("left"),
                left_rect,
                Icon::ChevronLeft,
                "Scroll sidebar tabs left",
                leaf.scroll < -0.5,
            )
            .clicked()
            {
                leaf.scroll = (leaf.scroll + step).min(0.0);
            }
            if controls::tab_scroll_arrow(
                ui,
                id.with("right"),
                right_rect,
                Icon::ChevronRight,
                "Scroll sidebar tabs right",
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

    fn repo_tab_arrows(
        ui: &mut egui::Ui,
        dock: &mut DockState<RepoKey>,
        workspace: &Workspace,
        reserve: bool,
    ) {
        let style = repo_dock_style(ui, reserve);
        let margin = style.tab_bar.inner_margin.left as f32;
        let spacing = style.tab.spacing;
        let bar_height = (style.tab_bar.height
            - style.tab_bar.inner_margin.top as f32
            - style.tab_bar.inner_margin.bottom as f32)
            .max(0.0);
        let bar_top = style.tab_bar.inner_margin.top as f32;
        let gutter = crate::workspace::SIDEBAR_TAB_GUTTER as f32;
        let mut any_wants = false;

        for (position, node) in dock.main_surface_mut().iter_mut().enumerate() {
            let egui_dock::Node::Leaf(leaf) = node else {
                continue;
            };
            if leaf.tab_bar_hidden || leaf.rect.width() <= 0.0 {
                continue;
            }

            let content_width = repo_content_width(ui, workspace, &leaf.tabs, spacing);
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

            let (inner, left_rect, right_rect) = sidebar_arrow_rects(
                leaf.rect,
                margin,
                controls::TAB_SCROLL_ARROW_WIDTH,
                leaf.rect.min.y + bar_top,
                bar_height,
            );
            let available = inner.width().max(1.0);
            let overflow = (content_width - available).max(0.0);
            leaf.scroll = leaf.scroll.clamp(-overflow, 0.0);

            let arrow = controls::TAB_SCROLL_ARROW_WIDTH;
            let step = (available * 0.8).max(arrow);
            let id = egui::Id::unique(("repo-tabs", position));
            if controls::tab_scroll_arrow(
                ui,
                id.with("left"),
                left_rect,
                Icon::ChevronLeft,
                "Scroll repo tabs left",
                leaf.scroll < -0.5,
            )
            .clicked()
            {
                leaf.scroll = (leaf.scroll + step).min(0.0);
            }
            if controls::tab_scroll_arrow(
                ui,
                id.with("right"),
                right_rect,
                Icon::ChevronRight,
                "Scroll repo tabs right",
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

    fn history_panel(&mut self, ui: &mut egui::Ui) {
        if self.repo_id().is_none() {
            ui.label("Open a repository to view history.");
            return;
        }
        let commits = filter_commits(&self.state.commits, &self.state.search);
        let pending_changes = self.pending_changes();
        let conflict_count = self.state.conflicts.len();
        if commits.is_empty() && pending_changes == 0 && conflict_count == 0 {
            ui.label(if self.state.search.is_empty() {
                "No commits."
            } else {
                "No commits match the search."
            });
            return;
        }
        let operation = self.state.history_operation.or_else(|| {
            self.state
                .status
                .as_ref()
                .and_then(|status| status.operation)
        });
        let head_anchor = self
            .state
            .commits
            .iter()
            .find(|commit| {
                commit
                    .refs
                    .iter()
                    .any(|reference| reference == "HEAD" || reference.starts_with("HEAD -> "))
            })
            .map(|commit| commit.id.clone());
        let repo_id = self.repo_id();
        let mut cached = self.history_layout.take();
        let cache_valid = self.history_layout_revision == self.state.history_revision
            && cached
                .as_ref()
                .is_some_and(|cache| cache.search == self.state.search);
        if !cache_valid {
            cached = Some(CachedHistoryLayout {
                search: self.state.search.clone(),
                layout: GraphLayout::from_view(
                    commits.as_ref(),
                    operation,
                    &self.state.stashes,
                    conflict_count,
                    head_anchor.as_deref(),
                    pending_changes,
                ),
            });
        }
        let layout = &cached.as_ref().expect("history layout").layout;
        let total_rows = layout.rows.len();

        let selected = match self.detail_view {
            DetailView::PendingChanges => Some("pending-changes".to_owned()),
            DetailView::Conflicts => Some("conflict".to_owned()),
            DetailView::Commit | DetailView::Empty => self.state.selected_commit.clone(),
        };
        let selected_stash = self.selected_stash().map(|stash| stash.selector);
        let loading = self.state.history_loading;
        ui.spacing_mut().item_spacing.y = 0.0;
        if loading {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(12.0));
                ui.weak("Loading more history…");
            });
            ui.add_space(4.0);
        }
        let mut last_visible_row = 0;
        let response = egui::ScrollArea::vertical()
            .id_salt(("history", repo_id))
            .auto_shrink([false, false])
            .show_rows(ui, ROW_HEIGHT, total_rows, |ui, rows| {
                last_visible_row = rows.end;
                CommitGraph::show_rows(
                    ui,
                    layout,
                    commits.as_ref(),
                    selected.as_deref(),
                    selected_stash.as_deref(),
                    rows,
                    &mut self.graph,
                )
            })
            .inner;
        self.history_layout = cached;
        self.history_layout_revision = self.state.history_revision;
        let context = ui.ctx().clone();

        if let Some(id) = response.selected_commit {
            if let Some(repo) = self.repo_id() {
                self.send(Command::CommitDetails {
                    repo,
                    id: id.clone(),
                });
            }
            self.state.selected_commit = Some(id);
            self.detail_view = DetailView::Commit;
            self.reveal_detail = true;
        }
        if response.action.is_none()
            && let Some(reference) = response.ref_clicked
        {
            self.state.notice = Some(format!("selected ref {reference}"));
        }
        if let Some(selector) = response.stash_clicked {
            self.select_stash(&selector);
        }
        if let Some(action) = response.action {
            self.handle_graph_action(action, &context);
        }

        let was_loading = self.state.history_loading;
        self.maybe_load_more_history(last_visible_row, total_rows);
        if !was_loading && self.state.history_loading {
            context.request_repaint();
        }
    }

    fn maybe_load_more_history(&mut self, last_visible_row: usize, total_rows: usize) {
        const PREFETCH_ROWS: usize = 20;

        if !self.state.search.is_empty()
            || self.state.history_loading
            || self.state.history_exhausted
            || last_visible_row + PREFETCH_ROWS < total_rows
        {
            return;
        }
        let Some(repo) = self.repo_id() else {
            return;
        };
        let skip = self.state.commits.len();
        if skip == 0 {
            return;
        }
        self.state.history_loading = true;
        self.send(Command::LogPage {
            repo,
            skip: skip as u32,
            limit: HISTORY_PAGE_SIZE as u32,
        });
    }

    fn review_commit(&mut self, repo: RepoId, id: String) {
        if !self.ai_available {
            return;
        }
        self.state.selected_commit = Some(id.clone());
        self.detail_view = DetailView::Commit;
        self.agent.open = true;
        self.send_with(
            Command::StartCommitReview {
                repo,
                hash: id,
                provider_id: None,
                rule: None,
            },
            Some(PendingTarget::AgentNewSession { repo }),
        );
    }

    fn handle_graph_action(&mut self, action: GraphAction, context: &egui::Context) {
        let Some(repo) = self.repo_id() else {
            return;
        };
        match action {
            GraphAction::ReviewWithAi(id) => {
                self.review_commit(repo, id);
            }
            GraphAction::CompareWithBranch(name) => {
                self.compare_with_branch(name);
            }
            GraphAction::Checkout(name) => {
                let remote = self
                    .state
                    .refs
                    .iter()
                    .find(|reference| reference.name == name)
                    .map(|reference| reference.kind == RefKind::RemoteBranch)
                    .unwrap_or_else(|| name.contains('/'));
                self.send(Command::CheckoutBranch {
                    repo,
                    name,
                    remote,
                    update: false,
                });
            }
            GraphAction::CheckoutRemoteBranch { remote, branch } => {
                self.send(Command::CheckoutBranch {
                    repo,
                    name: format!("{remote}/{branch}"),
                    remote: true,
                    update: true,
                });
            }
            GraphAction::SyncRemoteBranch { remote, branch } => {
                self.send(Command::FastForwardBranch {
                    repo,
                    name: branch.clone(),
                    target: format!("{remote}/{branch}"),
                });
            }
            GraphAction::CherryPick(id) => {
                self.open_cherry_pick(id);
            }
            GraphAction::CreateBranch(target) => {
                self.open_name(NameMode::Branch, target);
            }
            GraphAction::CreateTag(target) => {
                self.open_name(NameMode::Tag, target);
            }
            GraphAction::CreateWorktree(target) => {
                self.open_worktree(target);
            }
            GraphAction::RebaseNonInteractive(target) => {
                self.rebase_onto(target);
            }
            GraphAction::RebaseInteractive(target) => {
                self.open_rebase(target);
            }
            GraphAction::Reset(target) => {
                self.open_reset(target);
            }
            GraphAction::Revert(id) => {
                self.send(Command::Revert {
                    repo,
                    id,
                    mainline: None,
                });
            }
            GraphAction::ResetHard(target) => {
                self.send(Command::Reset {
                    repo,
                    target,
                    mode: ResetMode::Hard,
                });
            }
            GraphAction::CopyHash(id) => {
                context.copy_text(id.clone());
                self.state.notice = Some(format!("copied {id}"));
            }
            GraphAction::CopyName(name) => {
                context.copy_text(name.clone());
                self.state.notice = Some(format!("copied {name}"));
            }
            GraphAction::DeleteTag(name) => {
                self.dialogs.confirm.ask(
                    "Delete tag?",
                    format!("Delete tag {name}?"),
                    "Delete",
                    true,
                    None,
                    ConfirmIntent::DeleteTag { name },
                );
            }
            GraphAction::DeleteBranch { name, remote } => {
                let noun = if remote {
                    format!("remote branch {name}")
                } else {
                    format!("branch {name}")
                };
                self.dialogs.confirm.ask(
                    "Delete branch?",
                    format!("Delete {noun}?"),
                    "Delete",
                    true,
                    None,
                    ConfirmIntent::DeleteBranch {
                        name,
                        force: false,
                        remote,
                    },
                );
            }
            GraphAction::RenameBranch { name, remote } => {
                if remote {
                    let (remote_name, branch) = name
                        .split_once('/')
                        .map(|(remote, branch)| (remote.to_owned(), branch.to_owned()))
                        .unwrap_or_else(|| ("origin".to_owned(), name.clone()));
                    self.dialogs.prompt.start(
                        format!("Rename {name}"),
                        "New name",
                        branch,
                        PromptIntent::RenameRemoteBranch {
                            remote: remote_name,
                            name,
                        },
                    );
                } else {
                    self.dialogs.prompt.start(
                        "Rename branch",
                        "New name",
                        name.clone(),
                        PromptIntent::RenameBranch { name },
                    );
                }
            }
            GraphAction::MergeBranch(name) => {
                self.send(Command::MergeBranch {
                    repo,
                    branch: name,
                    no_ff: true,
                });
            }
            GraphAction::OpenConflicts => {
                self.detail_view = DetailView::Conflicts;
                self.clear_commit_selection();
                self.reveal_detail = true;
            }
            GraphAction::OpenPendingChanges => {
                self.detail_view = DetailView::PendingChanges;
                self.clear_commit_selection();
                self.reveal_detail = true;
            }
            GraphAction::ContinueOperation => {
                self.send(Command::ContinueOperation { repo });
            }
            GraphAction::SkipOperation => {
                self.send(Command::SkipOperation { repo });
            }
            GraphAction::AbortOperation => {
                self.send(Command::AbortOperation { repo });
            }
            GraphAction::StashApply(selector) => {
                self.send(Command::StashApply { repo, selector });
            }
            GraphAction::StashPop(selector) => {
                self.send(Command::StashPop { repo, selector });
            }
            GraphAction::StashDelete(selector) => {
                self.dialogs.confirm.ask(
                    "Delete stash?",
                    format!("Delete {selector}?"),
                    "Delete",
                    true,
                    None,
                    ConfirmIntent::DeleteStash { selector },
                );
            }
        }
    }

    fn status_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let Some(status) = self.state.status.clone() else {
            ui.label("No status yet.");
            return;
        };
        ui.horizontal(|ui| {
            ui.label(format!(
                "Branch: {}",
                status.branch.as_deref().unwrap_or("detached")
            ));
            if let Some(upstream) = &status.upstream {
                ui.label(format!("upstream: {upstream}"));
            }
            if status.ahead > 0 || status.behind > 0 {
                ui.label(format!("ahead {} / behind {}", status.ahead, status.behind));
            }
            if status.clean {
                ui.colored_label(theme::active_palette(ui).success, "clean");
            } else {
                ui.colored_label(
                    theme::active_palette(ui).warning,
                    format!("{} changed", status.files.len()),
                );
            }
            if let Some(operation) = status.operation {
                ui.colored_label(
                    theme::active_palette(ui).warning,
                    format!("{operation:?} in progress"),
                );
            }
        });
        if status.files.is_empty() {
            return;
        }
        for file in &status.files {
            egui::Sides::new().shrink_left().truncate().show(
                ui,
                |ui| {
                    ui.monospace(format!("{}{}", file.status.index, file.status.worktree));
                    let font = egui::FontId::new(
                        egui::TextStyle::Body.resolve(ui.style()).size,
                        egui::FontFamily::Proportional,
                    );
                    let char_width = ui
                        .ctx()
                        .fonts_mut(|fonts| fonts.glyph_width(&font, '0'))
                        .max(1.0);
                    let padding = ui.spacing().button_padding.x * 2.0 + 4.0;
                    let cols =
                        ((ui.available_width() - padding).max(0.0) / char_width).floor() as usize;
                    ui.label(ellipsize_left(&file.path, cols));
                },
                |ui| {
                    if ui.small_button("stage").clicked() {
                        actions.push(UiAction::StagePaths(vec![file.path.clone()]));
                    }
                    if ui.small_button("unstage").clicked() {
                        actions.push(UiAction::UnstagePaths(vec![file.path.clone()]));
                    }
                    if ui.small_button("diff").clicked() {
                        actions.push(UiAction::LoadWorktreeDiff {
                            path: file.path.clone(),
                            old_path: file.old_path.clone(),
                        });
                    }
                },
            );
        }
        self.apply_actions(actions, None);
    }

    fn detail_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let operation = self
            .state
            .status
            .as_ref()
            .and_then(|status| status.operation);
        let conflicts = self.state.conflicts.clone();
        let pending_files = self
            .pending_files()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        let details = self.state.commit_details.clone();
        let stash = self.selected_stash();
        let diff_path = self.state.diff_path.clone();
        let show_pending = self.detail_view == DetailView::PendingChanges;
        let show_conflicts = self.detail_view == DetailView::Conflicts;
        let show_details = self.detail_view == DetailView::Commit;

        if let Some(operation) = operation {
            egui::Frame::new()
                .fill(theme::active_palette(ui).warning.gamma_multiply(0.12))
                .inner_margin(8)
                .corner_radius(4.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(
                            theme::active_palette(ui).warning,
                            format!("{operation:?} in progress"),
                        );
                        if ui.small_button("Continue").clicked() {
                            actions.push(UiAction::ContinueOperation);
                        }
                        if ui.small_button("Skip").clicked() {
                            actions.push(UiAction::SkipOperation);
                        }
                        if ui.small_button("Abort").clicked() {
                            actions.push(UiAction::AbortOperation);
                        }
                    });
                });
        }

        if show_pending && !pending_files.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("Pending changes ({})", pending_files.len()))
                        .strong(),
                )
                .selectable(false),
            );
            let counts: Vec<ChangeCounts> = pending_files
                .iter()
                .map(|file| ChangeCounts {
                    additions: file.additions,
                    deletions: file.deletions,
                    binary: file.binary,
                })
                .collect();
            let widths = change_count_widths(&counts);
            let font = egui::FontId::new(
                egui::TextStyle::Body.resolve(ui.style()).size,
                egui::FontFamily::Monospace,
            );
            let palette = theme::active_palette(ui);
            let base = ui.visuals().text_color();
            for (file, counts) in pending_files.iter().zip(counts.iter().copied()) {
                let selected = diff_path.as_deref() == Some(file.path.as_str());
                let prefix = format!("{}{}  ", file.status.index, file.status.worktree);
                let job = change_count_job_fitted(
                    ui,
                    &file.path,
                    &prefix,
                    counts,
                    widths,
                    &font,
                    base,
                    palette.success,
                    palette.danger,
                );
                if ui
                    .add(egui::Button::selectable(selected, job).truncate())
                    .on_hover_text("Open the working tree diff")
                    .clicked()
                {
                    actions.push(UiAction::LoadWorktreeDiff {
                        path: file.path.clone(),
                        old_path: file.old_path.clone(),
                    });
                }
            }
        }

        if show_conflicts && !conflicts.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("Conflicts ({})", conflicts.len())).strong(),
                )
                .selectable(false),
            );
            let font = egui::FontId::new(
                egui::TextStyle::Body.resolve(ui.style()).size,
                egui::FontFamily::Monospace,
            );
            let base = ui.visuals().text_color();
            for conflict in &conflicts {
                let mut open_from_file = false;
                let mut open_from_button = false;
                let (file_response, _) = egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| {
                        let prefix =
                            format!("{}{}  ", conflict.status.index, conflict.status.worktree);
                        let job = file_path_job_fitted(ui, &conflict.path, &prefix, &font, base);
                        let response = ui
                            .add(egui::Button::selectable(false, job).truncate())
                            .on_hover_text("Resolve this conflict in the merge conflict dialog");
                        if response.clicked() {
                            open_from_file = true;
                        }
                        response
                    },
                    |ui| {
                        if ui
                            .button("Resolve…")
                            .on_hover_text("Resolve this conflict in the merge conflict dialog")
                            .clicked()
                        {
                            open_from_button = true;
                        }
                    },
                );
                theme::context_menu(&file_response, |ui| {
                    self.conflict_menu(ui, &conflict.path, &mut actions);
                });
                if open_from_file || open_from_button {
                    actions.push(UiAction::LoadConflictSides(conflict.path.clone()));
                }
            }
        }

        if show_details && let Some(details) = &details {
            if let Some(stash) = &stash {
                let selector = ui.monospace(&stash.selector).on_hover_text(&stash.id);
                theme::context_menu(&selector, |ui| {
                    theme::menu_title(ui, format!("Stash {}", stash.selector));
                    if ui.button("Copy selector").clicked() {
                        ui.ctx().copy_text(stash.selector.clone());
                        ui.close();
                    }
                    if ui.button("Copy hash").clicked() {
                        ui.ctx().copy_text(stash.id.clone());
                        ui.close();
                    }
                    if ui.button("Copy comment").clicked() {
                        ui.ctx().copy_text(stash.message.clone());
                        ui.close();
                    }
                });
                let comment = ui.label(&stash.message);
                theme::context_menu(&comment, |ui| {
                    theme::menu_title(ui, format!("Stash {}", stash.selector));
                    if ui.button("Copy comment").clicked() {
                        ui.ctx().copy_text(stash.message.clone());
                        ui.close();
                    }
                });
                if !stash.base.is_empty() {
                    ui.weak(format!("from {}", crate::dialogs::short(&stash.base, 8)));
                }
                ui.horizontal(|ui| {
                    if ui.button("Apply").clicked() {
                        actions.push(UiAction::StashApply(stash.selector.clone()));
                    }
                    if ui.button("Pop").clicked() {
                        actions.push(UiAction::StashPop(stash.selector.clone()));
                    }
                    if ui.button("Drop").clicked() {
                        actions.push(UiAction::StashDrop(stash.selector.clone()));
                    }
                });
            } else {
                let comment = ui.add(
                    egui::Label::new(
                        egui::RichText::new(&details.commit.summary)
                            .strong()
                            .size(15.0),
                    )
                    .wrap(),
                );
                theme::context_menu(&comment, |ui| {
                    theme::menu_title(ui, format!("Commit {}", details.commit.short_id));
                    if ui.button("Copy comment").clicked() {
                        ui.ctx().copy_text(details.commit.summary.clone());
                        ui.close();
                    }
                });

                ui.horizontal(|ui| {
                    let (avatar, _) =
                        ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    let center = avatar.center();
                    let color = icons::avatar_color(&details.commit.author_name);
                    ui.painter()
                        .circle_filled(center, 9.0, color.gamma_multiply(0.85));
                    ui.painter().text(
                        center,
                        egui::Align2::CENTER_CENTER,
                        icons::initials(&details.commit.author_name),
                        egui::FontId::proportional(9.0),
                        egui::Color32::from_rgb(16, 18, 22),
                    );
                    ui.label(&details.commit.author_name);
                    ui.weak(format!("<{}>", details.commit.author_email));
                    ui.weak("·");
                    let relative =
                        dates::relative_authored_at(&details.commit.authored_at, dates::now_unix());
                    ui.weak(relative).on_hover_text(&details.commit.authored_at);
                });

                ui.horizontal(|ui| {
                    let hash = ui
                        .monospace(&details.commit.short_id)
                        .on_hover_text(&details.commit.id);
                    theme::context_menu(&hash, |ui| {
                        theme::menu_title(ui, format!("Commit {}", details.commit.short_id));
                        if ui.button("Copy short hash").clicked() {
                            ui.ctx().copy_text(details.commit.short_id.clone());
                            ui.close();
                        }
                        if ui.button("Copy full hash").clicked() {
                            ui.ctx().copy_text(details.commit.id.clone());
                            ui.close();
                        }
                        if ui.button("Copy comment").clicked() {
                            ui.ctx().copy_text(details.commit.summary.clone());
                            ui.close();
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.ai_available
                            && ui
                                .add(
                                    egui::Button::new((icons::agent_icon(16.0), "Review with AI"))
                                        .gap(6.0),
                                )
                                .clicked()
                        {
                            actions.push(UiAction::ReviewWithAi(details.commit.id.clone()));
                        }
                    });
                });
            }
            if details.files.is_empty() {
                ui.label("No changed files.");
            }
            let counts: Vec<ChangeCounts> = details
                .files
                .iter()
                .map(|file| ChangeCounts {
                    additions: file.additions,
                    deletions: file.deletions,
                    binary: file.binary,
                })
                .collect();
            let widths = change_count_widths(&counts);
            let font = egui::FontId::new(
                egui::TextStyle::Body.resolve(ui.style()).size,
                egui::FontFamily::Monospace,
            );
            let palette = theme::active_palette(ui);
            for (file, counts) in details.files.iter().zip(counts.iter().copied()) {
                let selected = diff_path.as_deref() == Some(file.path.as_str());
                let base = ui.visuals().text_color();
                let job = change_count_job_fitted(
                    ui,
                    &file.path,
                    "",
                    counts,
                    widths,
                    &font,
                    base,
                    palette.success,
                    palette.danger,
                );
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::selectable(selected, job).truncate())
                        .clicked()
                    {
                        actions.push(UiAction::LoadDiff {
                            id: details.commit.id.clone(),
                            path: file.path.clone(),
                        });
                    }
                });
            }
        }

        match self.detail_view {
            DetailView::PendingChanges => {
                if pending_files.is_empty() {
                    ui.weak("No pending changes.");
                }
            }
            DetailView::Conflicts => {
                if conflicts.is_empty() {
                    ui.weak("No merge conflicts.");
                }
            }
            DetailView::Commit | DetailView::Empty => {
                if details.is_none() && operation.is_none() {
                    ui.weak("Select a commit or stash to see its details.");
                }
            }
        }

        self.apply_actions(actions, None);
    }

    fn branches_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let palette = theme::active_palette(ui);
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
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                    icons::paint(ui.painter(), icon_rect, Icon::Search, palette.text_faint);
                    let width = (ui.available_width() - 32.0).max(40.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.state.branch_search)
                            .id_salt("branch-search")
                            .frame(egui::Frame::NONE)
                            .align(egui::Align2::LEFT_CENTER)
                            .font(theme::control_font())
                            .hint_text("Search branches")
                            .desired_width(width),
                    );
                    if !self.state.branch_search.is_empty()
                        && icons::small_button(ui, Icon::Close, "Clear branch search", true)
                            .clicked()
                    {
                        self.state.branch_search.clear();
                    }
                });
            });
        ui.add_space(4.0);

        let refs = self.state.refs.clone();
        let query = self.state.branch_search.trim().to_owned();
        let current = self
            .state
            .status
            .as_ref()
            .and_then(|status| status.branch.clone());

        for reference in refs
            .iter()
            .filter(|item| item.kind == RefKind::Branch && branch_matches(&item.name, &query))
        {
            let is_current = current.as_deref() == Some(reference.name.as_str());
            let response = ref_row(ui, reference.kind, &reference.name, is_current);
            theme::context_menu(&response, |ui| {
                self.branch_menu(ui, &reference.name, false, &mut actions);
            });
        }
        for reference in refs
            .iter()
            .filter(|item| item.kind == RefKind::RemoteBranch && branch_matches(&item.name, &query))
        {
            let response = ref_row(ui, reference.kind, &reference.name, false);
            theme::context_menu(&response, |ui| {
                self.branch_menu(ui, &reference.name, true, &mut actions);
            });
        }
        let has_branches = refs
            .iter()
            .any(|item| matches!(item.kind, RefKind::Branch | RefKind::RemoteBranch));
        let has_visible = refs.iter().any(|item| {
            matches!(item.kind, RefKind::Branch | RefKind::RemoteBranch)
                && branch_matches(&item.name, &query)
        });
        if !has_branches {
            ui.label("No branches.");
        } else if !has_visible {
            ui.label("No branches match the search.");
        }
        self.apply_actions(actions, None);
    }

    fn tags_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let palette = theme::active_palette(ui);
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
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                    icons::paint(ui.painter(), icon_rect, Icon::Search, palette.text_faint);
                    let width = (ui.available_width() - 32.0).max(40.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.state.tag_search)
                            .id_salt("tag-search")
                            .frame(egui::Frame::NONE)
                            .align(egui::Align2::LEFT_CENTER)
                            .font(theme::control_font())
                            .hint_text("Search tags")
                            .desired_width(width),
                    );
                    if !self.state.tag_search.is_empty()
                        && icons::small_button(ui, Icon::Close, "Clear tag search", true).clicked()
                    {
                        self.state.tag_search.clear();
                    }
                });
            });
        ui.add_space(4.0);

        let refs = self.state.refs.clone();
        let query = self.state.tag_search.trim().to_owned();

        for reference in refs
            .iter()
            .filter(|item| item.kind == RefKind::Tag && tag_matches(&item.name, &query))
        {
            let response = ref_row(ui, reference.kind, &reference.name, false);
            theme::context_menu(&response, |ui| {
                self.tag_menu(ui, &reference.name, &reference.target, &mut actions);
            });
        }
        let has_tags = refs.iter().any(|item| item.kind == RefKind::Tag);
        let has_visible = refs
            .iter()
            .any(|item| item.kind == RefKind::Tag && tag_matches(&item.name, &query));
        if !has_tags {
            ui.label("No tags.");
        } else if !has_visible {
            ui.label("No tags match the search.");
        }
        self.apply_actions(actions, None);
    }

    fn remotes_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let remotes = self.state.remotes.clone();
        let remote_status = self.state.remote_status.clone();
        if let Some(status) = remote_status {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "upstream: {}",
                    status.upstream.as_deref().unwrap_or("none")
                ));
                ui.label(format!("ahead {} / behind {}", status.ahead, status.behind));
            });
            if let Some(helper) = &status.credential_helper {
                ui.weak(format!("credential helper: {helper}"));
            }
        }
        if !remotes
            .iter()
            .any(|remote| remote.name == self.state.selected_remote)
        {
            self.state.selected_remote = remotes
                .first()
                .map(|remote| remote.name.clone())
                .unwrap_or_default();
        }
        for remote in &remotes {
            ui.horizontal(|ui| {
                ui.radio_value(
                    &mut self.state.selected_remote,
                    remote.name.clone(),
                    &remote.name,
                );
                ui.weak(&remote.fetch_url);
                if ui.small_button("Test").clicked() {
                    actions.push(UiAction::TestRemote(remote.name.clone()));
                }
            });
        }
        if remotes.is_empty() {
            ui.label("No remotes configured.");
        }
        self.apply_actions(actions, None);
    }

    fn submodules_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let submodules = self.state.submodules.clone();
        ui.horizontal(|ui| {
            if ui.small_button("Update all").clicked() {
                actions.push(UiAction::UpdateSubmodule {
                    path: None,
                    remote: false,
                    init: true,
                });
            }
            if ui.small_button("Sync URLs").clicked() {
                actions.push(UiAction::SyncSubmodules);
            }
        });
        ui.weak("Update fetches the recorded commit; Sync rewrites URLs from .gitmodules.");
        if submodules.is_empty() {
            ui.label("No submodules.");
        } else {
            egui::ScrollArea::vertical()
                .id_salt("submodules-list")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let columns = SubmoduleColumns::for_width(ui.available_width());
                    let row_height = ui.spacing().interact_size.y.max(28.0);
                    submodules_header(ui, &columns, row_height);
                    let palette = theme::active_palette(ui);
                    for (index, submodule) in submodules.iter().enumerate() {
                        let response = table_row(
                            ui,
                            row_height,
                            index % 2 == 1,
                            false,
                            egui::Sense::click(),
                            |row| {
                                table_cell(
                                    row,
                                    columns.path,
                                    row_height,
                                    egui::RichText::new(submodule.path.as_str()).monospace(),
                                )
                                .on_hover_text(&submodule.path);
                                let commit = submodule.id.chars().take(8).collect::<String>();
                                table_cell(
                                    row,
                                    columns.commit,
                                    row_height,
                                    egui::RichText::new(commit).monospace(),
                                );
                                table_cell(
                                    row,
                                    columns.state,
                                    row_height,
                                    submodule_state_text(submodule, palette),
                                );
                                let describe = match submodule.describe.as_deref() {
                                    Some(describe) => egui::RichText::new(describe),
                                    None => egui::RichText::new("—").weak(),
                                };
                                table_cell(row, columns.describe, row_height, describe);
                            },
                        );
                        theme::context_menu(&response, |ui| {
                            self.submodule_menu(ui, &submodule.path, &mut actions);
                        });
                    }
                });
        }
        if let Some((path, commits)) = &self.state.submodule_log {
            ui.add_space(8.0);
            ui.label(format!("{path}: {} commits", commits.len()));
            for commit in commits.iter().take(10) {
                ui.monospace(format!("{}  {}", commit.short_id, commit.summary));
            }
        }
        self.apply_actions(actions, None);
    }

    fn worktrees_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let worktrees = self.state.worktrees.clone();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.repo_id().is_some(), egui::Button::new("New worktree…"))
                .clicked()
            {
                self.open_new_worktree();
            }
            if ui.small_button("Prune").clicked() {
                actions.push(UiAction::PruneWorktrees);
            }
        });
        if worktrees.is_empty() {
            ui.label("No worktrees.");
        } else {
            egui::ScrollArea::vertical()
                .id_salt("worktrees-list")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let columns = WorktreeColumns::for_width(ui.available_width());
                    let row_height = ui.spacing().interact_size.y.max(28.0);
                    worktrees_header(ui, &columns, row_height);
                    let palette = theme::active_palette(ui);
                    for (index, worktree) in worktrees.iter().enumerate() {
                        let response = table_row(
                            ui,
                            row_height,
                            index % 2 == 1,
                            false,
                            egui::Sense::click(),
                            |row| {
                                let path = worktree.path.display().to_string();
                                table_cell(
                                    row,
                                    columns.path,
                                    row_height,
                                    egui::RichText::new(path.clone()).monospace(),
                                )
                                .on_hover_text(path);
                                let branch = match &worktree.branch {
                                    Some(branch) => {
                                        egui::RichText::new(branch.as_str()).color(palette.accent)
                                    }
                                    None if worktree.detached => {
                                        egui::RichText::new("detached").color(palette.warning)
                                    }
                                    None => egui::RichText::new("—").weak(),
                                };
                                table_cell(row, columns.branch, row_height, branch);
                                let head = worktree
                                    .head
                                    .as_deref()
                                    .map(|head| head.chars().take(8).collect::<String>())
                                    .unwrap_or_else(|| "—".to_owned());
                                table_cell(
                                    row,
                                    columns.head,
                                    row_height,
                                    egui::RichText::new(head).monospace(),
                                );
                                table_cell(
                                    row,
                                    columns.state,
                                    row_height,
                                    worktree_state_text(worktree, palette),
                                );
                            },
                        );
                        theme::context_menu(&response, |ui| {
                            self.worktree_menu(ui, worktree, &mut actions);
                        });
                    }
                });
        }
        self.apply_actions(actions, None);
    }

    fn stashes_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let mut selected_selector = None;
        let selected_stash = self.selected_stash().map(|stash| stash.selector);
        let stashes = self.state.stashes.clone();
        for stash in &stashes {
            let selected = selected_stash.as_deref() == Some(stash.selector.as_str());
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(selected, format!("{}  {}", stash.selector, stash.message))
                    .clicked()
                {
                    selected_selector = Some(stash.selector.clone());
                }
                if ui.small_button("Apply").clicked() {
                    actions.push(UiAction::StashApply(stash.selector.clone()));
                }
                if ui.small_button("Pop").clicked() {
                    actions.push(UiAction::StashPop(stash.selector.clone()));
                }
                if ui.small_button("Drop").clicked() {
                    actions.push(UiAction::StashDrop(stash.selector.clone()));
                }
            });
        }
        if let Some(selector) = selected_selector {
            self.select_stash(&selector);
        }
        if stashes.is_empty() {
            ui.label("No stashes.");
        }
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.state.stash_message);
            ui.checkbox(&mut self.state.stash_include_untracked, "include untracked");
            if ui.button("Stash changes").clicked() {
                actions.push(UiAction::StashPush);
            }
        });
        self.apply_actions(actions, None);
    }

    fn operations_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        ui.horizontal(|ui| {
            ui.label("Merge");
            ui.text_edit_singleline(&mut self.state.merge_branch);
            let enabled = self.repo_id().is_some() && !self.state.merge_branch.trim().is_empty();
            if ui
                .add_enabled(enabled, egui::Button::new("Merge"))
                .clicked()
            {
                actions.push(UiAction::MergeBranch);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Reset");
            ui.text_edit_singleline(&mut self.state.reset_target);
            ui.selectable_value(&mut self.state.reset_mode, ResetMode::Soft, "soft");
            ui.selectable_value(&mut self.state.reset_mode, ResetMode::Mixed, "mixed");
            ui.selectable_value(&mut self.state.reset_mode, ResetMode::Hard, "hard");
            let enabled = self.repo_id().is_some() && !self.state.reset_target.trim().is_empty();
            if ui
                .add_enabled(enabled, egui::Button::new("Reset"))
                .clicked()
            {
                actions.push(UiAction::Reset);
            }
        });
        if self.selected_stash().is_none()
            && let Some(id) = &self.state.selected_commit
        {
            ui.horizontal(|ui| {
                ui.monospace(id);
                if ui.button("Cherry-pick").clicked() {
                    actions.push(UiAction::CherryPick(id.clone()));
                }
                if ui.button("Revert").clicked() {
                    actions.push(UiAction::Revert(id.clone()));
                }
            });
        }
        let operation = self
            .state
            .status
            .as_ref()
            .and_then(|status| status.operation);
        ui.horizontal(|ui| {
            match operation {
                Some(operation) => {
                    ui.colored_label(
                        theme::active_palette(ui).warning,
                        format!("{operation:?} in progress"),
                    );
                }
                None => {
                    ui.weak("No operation in progress");
                }
            }
            if ui
                .add_enabled(operation.is_some(), egui::Button::new("Abort operation"))
                .clicked()
            {
                actions.push(UiAction::AbortOperation);
            }
        });
        self.apply_actions(actions, None);
    }

    fn merge_requests_panel(&mut self, ui: &mut egui::Ui, tab_index: usize) {
        let repo = self
            .workspace
            .tabs()
            .get(tab_index)
            .and_then(|tab| tab.repo.as_ref())
            .map(|repo| repo.id);
        let mut state = std::mem::take(&mut self.workspace.tabs_mut()[tab_index].merge_requests);
        let needs_load = repo.is_some() && !state.loaded && !state.loading;
        if needs_load {
            state.loading = true;
        }
        let needs_sessions = self.ai_available
            && repo.is_some()
            && !state.sessions_loaded
            && !state.sessions_loading;
        if needs_sessions {
            state.sessions_loading = true;
        }
        let actions = state.show(ui, self.ai_available);
        self.workspace.tabs_mut()[tab_index].merge_requests = state;
        if needs_load && let Some(repo) = repo {
            self.send_with(
                Command::ListReviewRequests { repo },
                Some(PendingTarget::MergeRequests { tab: tab_index }),
            );
        }
        if needs_sessions && let Some(repo) = repo {
            self.send_with(
                Command::ListReviewSessions { repo },
                Some(PendingTarget::MergeRequests { tab: tab_index }),
            );
        }

        for action in actions {
            if let MergeRequestAction::OpenUrl(url) = action {
                host::open_external(ui.ctx(), &url);
                continue;
            }
            let Some(repo) = repo else {
                if let Some(tab) = self.workspace.tabs_mut().get_mut(tab_index) {
                    tab.merge_requests.status = "Open the repository first".to_owned();
                }
                continue;
            };
            match action {
                MergeRequestAction::Refresh => {
                    self.send_with(
                        Command::ListReviewRequests { repo },
                        Some(PendingTarget::MergeRequests { tab: tab_index }),
                    );
                    if self.ai_available {
                        self.send_with(
                            Command::ListReviewSessions { repo },
                            Some(PendingTarget::MergeRequests { tab: tab_index }),
                        );
                    }
                }
                MergeRequestAction::Review(iid) => {
                    if !self.ai_available {
                        continue;
                    }
                    self.send_with(
                        Command::GetReviewChanges { repo, iid },
                        Some(PendingTarget::MergeRequestStart {
                            tab: tab_index,
                            iid,
                        }),
                    );
                }
                MergeRequestAction::Approve { iid, forge } => {
                    self.send_with(
                        Command::ApproveReview { repo, iid, forge },
                        Some(PendingTarget::MergeRequests { tab: tab_index }),
                    );
                }
                MergeRequestAction::Checkout { iid, kind, branch } => {
                    self.send_with(
                        Command::CheckoutReviewBranch {
                            repo,
                            iid,
                            kind,
                            branch,
                        },
                        Some(PendingTarget::MergeRequests { tab: tab_index }),
                    );
                }
                MergeRequestAction::OpenUrl(_) => {}
            }
        }
    }

    fn agent_panel(&mut self, ui: &mut egui::Ui, tab_index: usize) {
        let repo = self
            .workspace
            .tabs()
            .get(tab_index)
            .and_then(|tab| tab.repo.as_ref())
            .map(|repo| repo.id);
        let mut state = std::mem::take(&mut self.workspace.tabs_mut()[tab_index].coding_agent);
        let actions = state.show(ui, self.ai_available);
        let needs_load = repo.is_some() && self.ai_available && !state.loaded;
        if needs_load {
            state.loaded = true;
        }
        self.workspace.tabs_mut()[tab_index].coding_agent = state;
        let Some(repo) = repo else {
            if let Some(tab) = self.workspace.tabs_mut().get_mut(tab_index) {
                tab.coding_agent.status = "Open the repository first".to_owned();
            }
            return;
        };
        if needs_load {
            self.send_with(
                Command::ListAgentSessions { repo },
                Some(PendingTarget::CodingAgent { tab: tab_index }),
            );
        }
        for action in actions {
            let command = match action {
                CodingAgentAction::Start { mode, task } => Command::StartAgentJob {
                    repo,
                    mode,
                    task,
                    base_ref: None,
                    provider_id: None,
                    network_allowed: None,
                    mount_git: None,
                    test_command: None,
                },
                CodingAgentAction::Load => Command::ListAgentSessions { repo },
                CodingAgentAction::Poll(job_id) => Command::AgentStatus { repo, job_id },
                CodingAgentAction::LoadLog { job_id, index } => Command::AgentLog {
                    repo,
                    job_id,
                    index,
                },
                CodingAgentAction::LoadDiff(job_id) => Command::AgentDiff { repo, job_id },
                CodingAgentAction::Pause(job_id) => Command::PauseAgent { repo, job_id },
                CodingAgentAction::Resume(job_id) => Command::ResumeAgent { repo, job_id },
                CodingAgentAction::Cancel(job_id) => Command::CancelAgent { repo, job_id },
                CodingAgentAction::Discard(job_id) => Command::DiscardAgent { repo, job_id },
                CodingAgentAction::Merge(job_id) => {
                    self.dialogs.confirm.ask(
                        "Merge agent result",
                        format!(
                            "Fast-forward the current branch to the agent branch for {job_id}?"
                        ),
                        "Merge",
                        false,
                        Some(
                            "The agent worktree and scratch branch are removed after a successful \
                             ff-only merge."
                                .to_owned(),
                        ),
                        ConfirmIntent::MergeAgent {
                            tab: tab_index,
                            job_id,
                        },
                    );
                    continue;
                }
                CodingAgentAction::Answer {
                    job_id,
                    question_id,
                    answer,
                } => Command::AnswerAgentQuestion {
                    repo,
                    job_id,
                    question_id,
                    answer,
                },
            };
            self.send_with(command, Some(PendingTarget::CodingAgent { tab: tab_index }));
        }
    }

    fn handle_agent_response(&mut self, ctx: &egui::Context, response: AgentWindowResponse) {
        let active_repo = self.repo_id();
        let sessions_repo = response.sessions_repo.or(active_repo);
        if response.refresh_sessions
            && let Some(repo) = sessions_repo
        {
            self.send_with(
                Command::ListReviewSessions { repo },
                Some(PendingTarget::AgentSessions { repo }),
            );
            self.send_with(
                Command::ListAgentSessions { repo },
                Some(PendingTarget::AgentCodingSessions { repo }),
            );
        }
        if let Some(session_id) = response.load_session
            && let Some(repo) = sessions_repo
        {
            self.send_with(
                Command::LoadReviewSession { repo, session_id },
                Some(PendingTarget::AgentNewSession { repo }),
            );
        }
        if let Some(session_id) = response.delete_session
            && let Some(repo) = sessions_repo
        {
            self.send_with(
                Command::DeleteReviewSession { repo, session_id },
                Some(PendingTarget::AgentSessions { repo }),
            );
        }
        let changed = response.changed;
        for (index, action) in response.session_actions {
            self.handle_agent_action(ctx, index, action);
        }
        for (key, action) in response.coding_actions {
            let Some(index) = self.agent.index_of_key(key) else {
                continue;
            };
            let repo = self.agent.sessions[index].repo;
            let command = match action {
                CodingAgentAction::Start { mode, task } => Command::StartAgentJob {
                    repo,
                    mode,
                    task,
                    base_ref: None,
                    provider_id: None,
                    network_allowed: None,
                    mount_git: None,
                    test_command: None,
                },
                CodingAgentAction::Load => Command::ListAgentSessions { repo },
                CodingAgentAction::Poll(job_id) => Command::AgentStatus { repo, job_id },
                CodingAgentAction::LoadLog { job_id, index } => Command::AgentLog {
                    repo,
                    job_id,
                    index,
                },
                CodingAgentAction::LoadDiff(job_id) => Command::AgentDiff { repo, job_id },
                CodingAgentAction::Pause(job_id) => Command::PauseAgent { repo, job_id },
                CodingAgentAction::Resume(job_id) => Command::ResumeAgent { repo, job_id },
                CodingAgentAction::Cancel(job_id) => Command::CancelAgent { repo, job_id },
                CodingAgentAction::Discard(job_id) => Command::DiscardAgent { repo, job_id },
                CodingAgentAction::Merge(job_id) => {
                    self.dialogs.confirm.ask(
                        "Merge agent result",
                        format!(
                            "Fast-forward the current branch to the agent branch for {job_id}?"
                        ),
                        "Merge",
                        false,
                        Some(
                            "The agent worktree and scratch branch are removed after a successful \
                             ff-only merge."
                                .to_owned(),
                        ),
                        ConfirmIntent::MergeAgentSession { key, job_id },
                    );
                    continue;
                }
                CodingAgentAction::Answer {
                    job_id,
                    question_id,
                    answer,
                } => Command::AnswerAgentQuestion {
                    repo,
                    job_id,
                    question_id,
                    answer,
                },
            };
            self.send_with(command, Some(PendingTarget::AgentWindowCoding { key }));
        }
        for key in response.close_sessions {
            if let Some(index) = self.agent.index_of_key(key) {
                self.close_agent_session(index);
            }
        }
        if changed {
            self.persist_workspace();
        }
    }

    fn handle_agent_action(&mut self, ctx: &egui::Context, index: usize, action: ReviewAction) {
        let Some(session) = self.agent.sessions.get(index) else {
            return;
        };
        let repo = session.repo;
        let job_id = session.job_id().map(str::to_owned);
        let resume_step = session.job.as_ref().and_then(|job| {
            matches!(job.state, git_centola_types::ReviewJobState::Cancelled)
                .then(|| job.prompts.len().checked_sub(1))
                .flatten()
        });
        let target = job_id
            .clone()
            .map(|session_id| PendingTarget::AgentSession { session_id });
        match action {
            ReviewAction::OpenLog(job) => {
                self.dialogs.review_log.start_for_repo(repo, Some(*job));
            }
            ReviewAction::OpenUrl(url) => {
                host::open_external(ctx, &url);
            }
            ReviewAction::Pause(job_id) => {
                self.send_with(Command::PauseReview { repo, job_id }, target);
            }
            ReviewAction::Resume(job_id) => {
                if let Some(step) = resume_step {
                    self.send_with(
                        Command::ResumeReviewAtStep {
                            repo,
                            job_id,
                            index: step as u32,
                        },
                        target,
                    );
                } else {
                    self.send_with(Command::ResumeReview { repo, job_id }, target);
                }
            }
            ReviewAction::SaveComments {
                session_id,
                comments,
            } => {
                self.send_with(
                    Command::SaveReviewSessionComments {
                        repo,
                        session_id,
                        comments,
                    },
                    target,
                );
            }
            ReviewAction::PostComments {
                iid,
                comments,
                diff_refs,
                forge,
            } => {
                self.send_with(
                    Command::PostReviewComments {
                        repo,
                        iid,
                        comments,
                        diff_refs,
                        forge,
                    },
                    target,
                );
            }
            ReviewAction::Approve { iid, forge } => {
                self.send_with(Command::ApproveReview { repo, iid, forge }, target);
            }
            ReviewAction::Checkout { iid, kind, branch } => {
                self.send_with(
                    Command::CheckoutReviewBranch {
                        repo,
                        iid,
                        kind,
                        branch,
                    },
                    target,
                );
            }
        }
    }

    fn close_agent_session(&mut self, index: usize) {
        let Some(session) = self.agent.sessions.get(index) else {
            return;
        };
        let repo = session.repo;
        let key = session.id;
        let review_job = session.running_job_id().map(str::to_owned);
        let coding_job = session
            .agent
            .as_ref()
            .and_then(|agent| agent.running_job_id().map(str::to_owned));
        if let Some(job_id) = review_job {
            self.send_with(
                Command::PauseReview {
                    repo,
                    job_id: job_id.clone(),
                },
                Some(PendingTarget::AgentSession { session_id: job_id }),
            );
        }
        if let Some(job_id) = coding_job {
            self.send_with(
                Command::PauseAgent {
                    repo,
                    job_id: job_id.clone(),
                },
                Some(PendingTarget::AgentWindowCoding { key }),
            );
        }
        self.agent.remove_session(index);
        self.persist_workspace();
    }

    fn terminal_panel(&mut self, ui: &mut egui::Ui, tab_index: usize) {
        let repo = self
            .workspace
            .tabs()
            .get(tab_index)
            .and_then(|tab| tab.repo.as_ref())
            .map(|repo| (repo.path.clone(), repo.git_dir.clone()));
        let mut terminals = std::mem::take(&mut self.workspace.tabs_mut()[tab_index].terminals);
        let mut terminal_failed =
            std::mem::take(&mut self.workspace.tabs_mut()[tab_index].terminal_failed);
        let active = repo.as_ref().map(|(path, _)| path.clone());
        if let Some(path) = &active {
            terminals.retain(|key, _| key == path);
            terminal_failed.retain(|key| key == path);
        } else {
            terminals.clear();
            terminal_failed.clear();
        }

        let mut error = None;
        if let (Some(path), Some((_, common_dir))) = (active.as_ref(), repo.as_ref())
            && !terminals.contains_key(path)
            && !terminal_failed.contains(path)
        {
            match TerminalSession::spawn_for_repo(path, common_dir, 24, 80) {
                Ok(session) => {
                    terminal_failed.remove(path);
                    terminals.insert(path.clone(), session);
                }
                Err(message) => {
                    terminal_failed.insert(path.clone());
                    error = Some(format!("terminal failed: {message}"));
                }
            }
        }
        if let Some(path) = &active
            && let Some(terminal) = terminals.get_mut(path)
        {
            ui.allocate_ui(
                egui::vec2(ui.available_width(), ui.available_height()),
                |ui| {
                    terminal.show(ui);
                },
            );
        } else if repo.is_none() {
            ui.weak("Open a repository to use the terminal.");
        } else {
            ui.weak("Unable to start a terminal for this repository.");
        }

        if let Some(error) = error {
            self.state.error = Some(error);
        }
        if let Some(tab) = self.workspace.tabs_mut().get_mut(tab_index) {
            tab.terminals = terminals;
            tab.terminal_failed = terminal_failed;
            tab.active_terminal = active;
        }
    }

    fn apply_actions(&mut self, actions: Vec<UiAction>, context: Option<&egui::Context>) {
        let Some(repo) = self.repo_id() else {
            return;
        };
        for action in actions {
            match action {
                UiAction::ContinueOperation => {
                    self.send(Command::ContinueOperation { repo });
                }
                UiAction::SkipOperation => {
                    self.send(Command::SkipOperation { repo });
                }
                UiAction::AbortOperation => {
                    self.send(Command::AbortOperation { repo });
                }
                UiAction::LoadConflictSides(path) => {
                    self.open_conflict(path);
                }
                UiAction::ResolveConflictSide { path, side } => {
                    self.send(Command::ResolveConflictSide { repo, path, side });
                }
                UiAction::ProposeConflictFix(path) => {
                    if self.ai_available {
                        self.dialogs.ai_conflict.start(path.clone());
                        self.send(Command::ProposeConflictFix {
                            repo,
                            path,
                            provider_id: None,
                        });
                    }
                }
                UiAction::CheckoutBranch { name, remote } => {
                    self.send(Command::CheckoutBranch {
                        repo,
                        name,
                        remote,
                        update: false,
                    });
                }
                UiAction::DeleteBranch {
                    name,
                    force,
                    remote,
                } => {
                    self.dialogs.confirm.ask(
                        "Delete branch?",
                        format!("Delete branch {name}?"),
                        "Delete",
                        true,
                        None,
                        ConfirmIntent::DeleteBranch {
                            name,
                            force,
                            remote,
                        },
                    );
                }
                UiAction::DeleteTag(name) => {
                    self.dialogs.confirm.ask(
                        "Delete tag?",
                        format!("Delete tag {name}?"),
                        "Delete",
                        true,
                        None,
                        ConfirmIntent::DeleteTag { name },
                    );
                }
                UiAction::TestRemote(remote) => {
                    self.send(Command::TestRemote { repo, remote });
                }
                UiAction::UpdateSubmodule { path, remote, init } => {
                    self.send(Command::UpdateSubmodule {
                        repo,
                        path,
                        remote,
                        init,
                    });
                }
                UiAction::SyncSubmodules => {
                    self.send(Command::SyncSubmodules { repo });
                }
                UiAction::DeinitSubmodule { path, force } => {
                    self.send(Command::DeinitSubmodule { repo, path, force });
                }
                UiAction::SubmoduleLog(path) => {
                    self.open_submodule_log(path);
                }
                UiAction::OpenWorktree(path) => {
                    self.send(Command::OpenRepo { path });
                }
                UiAction::LockWorktree(path) => {
                    self.dialogs.worktree_input.start(
                        WorktreeInputIntent::Lock { path },
                        "Lock worktree",
                        "Reason (optional)",
                        "",
                    );
                }
                UiAction::UnlockWorktree(path) => {
                    self.send(Command::UnlockWorktree { repo, path });
                }
                UiAction::RemoveWorktree { path, force } => {
                    self.dialogs.confirm.ask(
                        "Remove worktree?",
                        format!("Remove worktree {}?", path.display()),
                        "Remove",
                        true,
                        None,
                        ConfirmIntent::RemoveWorktree { path, force },
                    );
                }
                UiAction::PruneWorktrees => {
                    self.send(Command::PruneWorktrees { repo });
                }
                UiAction::LoadDiff { id, path } => {
                    let subtitle = self
                        .state
                        .stashes
                        .iter()
                        .find(|stash| stash.id == id)
                        .map(|stash| format!("Stash {}", stash.selector))
                        .unwrap_or_else(|| format!("Commit {}", crate::dialogs::short(&id, 8)));
                    self.open_diff_loading(path.clone(), subtitle);
                    self.send(Command::Diff { repo, id, path });
                }
                UiAction::LoadWorktreeDiff { path, old_path } => {
                    self.open_diff_loading(path.clone(), "Working tree".to_owned());
                    self.send(Command::WorktreeDiff {
                        repo,
                        path,
                        old_path,
                    });
                }
                UiAction::StagePaths(paths) => {
                    self.send(Command::StagePaths { repo, paths });
                }
                UiAction::UnstagePaths(paths) => {
                    self.send(Command::UnstagePaths { repo, paths });
                }
                UiAction::StashApply(selector) => {
                    self.send(Command::StashApply { repo, selector });
                }
                UiAction::StashPop(selector) => {
                    self.send(Command::StashPop { repo, selector });
                }
                UiAction::StashDrop(selector) => {
                    self.send(Command::StashDrop { repo, selector });
                }
                UiAction::StashPush => {
                    self.send(Command::StashPush {
                        repo,
                        message: self.state.stash_message.clone(),
                        include_untracked: self.state.stash_include_untracked,
                    });
                }
                UiAction::MergeBranch => {
                    self.send(Command::MergeBranch {
                        repo,
                        branch: self.state.merge_branch.trim().to_owned(),
                        no_ff: true,
                    });
                }
                UiAction::Reset => {
                    let target = self.state.reset_target.trim().to_owned();
                    let mode = self.state.reset_mode;
                    if mode == ResetMode::Hard {
                        self.dialogs.confirm.ask(
                            "Hard reset?",
                            format!("Reset to {target} with --hard?"),
                            "Reset --hard",
                            true,
                            Some("All uncommitted changes will be discarded.".to_owned()),
                            ConfirmIntent::HardReset { target },
                        );
                    } else {
                        self.send(Command::Reset { repo, target, mode });
                    }
                }
                UiAction::CherryPick(id) => {
                    self.send(Command::CherryPick {
                        repo,
                        id,
                        mainline: None,
                        record: false,
                    });
                }
                UiAction::Revert(id) => {
                    self.send(Command::Revert {
                        repo,
                        id,
                        mainline: None,
                    });
                }
                UiAction::ReviewWithAi(id) => {
                    self.review_commit(repo, id);
                }
                UiAction::CompareWithBranch(branch) => {
                    self.compare_with_branch(branch);
                }
            }
        }
        if let Some(context) = context {
            context.request_repaint();
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let palette = theme::active_palette(ui);
        let small = |text: String, color: egui::Color32| {
            egui::RichText::new(text)
                .font(egui::FontId::new(
                    theme::STATUS_FONT_SIZE,
                    theme::monospace_family(),
                ))
                .color(color)
        };
        let in_flight = self.in_flight_action();
        ui.horizontal(|ui| {
            if let Some(status) = &self.state.status {
                let branch = status.branch.as_deref().unwrap_or("detached");
                controls::chip_sized(ui, branch, palette.text_muted, theme::STATUS_FONT_SIZE);
            }
            if let Some(action) = in_flight {
                ui.add(egui::Spinner::new().size(theme::STATUS_FONT_SIZE));
                ui.label(small(action, palette.text_muted));
                if ui
                    .small_button(egui::RichText::new("cancel").size(theme::STATUS_FONT_SIZE))
                    .clicked()
                {
                    self.send(Command::Cancel {
                        request_id: RequestId(0),
                    });
                }
            } else {
                let running = self
                    .state
                    .activity
                    .as_ref()
                    .and_then(|activity| activity.running.as_ref())
                    .map(|running| running.command.clone());
                if let Some(command) = running {
                    ui.add(egui::Spinner::new().size(theme::STATUS_FONT_SIZE));
                    ui.label(small(format!("running {command}"), palette.text_muted));
                    if ui
                        .small_button(egui::RichText::new("cancel").size(theme::STATUS_FONT_SIZE))
                        .clicked()
                    {
                        self.send(Command::Cancel {
                            request_id: RequestId(0),
                        });
                    }
                } else if let Some(activity) = &self.state.activity
                    && let Some(last) = &activity.last
                {
                    let ok = last.success == Some(true);
                    let color = if ok { palette.success } else { palette.danger };
                    controls::chip_sized(
                        ui,
                        if ok { "ok" } else { "failed" },
                        color,
                        theme::STATUS_FONT_SIZE,
                    );
                    ui.label(small(last.command.clone(), palette.text_faint));
                }
            }
            if let Some(status) = &self.state.status {
                let (label, color) = if status.clean {
                    ("clean".to_owned(), palette.success)
                } else {
                    (format!("{} changed", status.files.len()), palette.warning)
                };
                controls::chip_sized(ui, &label, color, theme::STATUS_FONT_SIZE);
            }
            if let Some(notice) = &self.state.notice {
                ui.label(small(notice.clone(), palette.text_faint));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(repo) = &self.state.repo {
                    ui.label(small(repo.path.display().to_string(), palette.text_faint));
                }
            });
        });
    }
}

/// Whether any sidebar leaf overflows and can fit the reserved arrow gutters.
/// Returns `None` until a sidebar leaf has been laid out at least once.
fn sidebar_wants_arrows(
    ui: &egui::Ui,
    dock: &DockState<PanelKind>,
    spacing: f32,
    gutter: f32,
) -> Option<bool> {
    let mut seen = false;
    let mut wants = false;
    for node in dock.main_surface().iter() {
        let egui_dock::Node::Leaf(leaf) = node else {
            continue;
        };
        if leaf.tab_bar_hidden
            || leaf.rect.width() <= 0.0
            || !leaf
                .tabs
                .iter()
                .any(|tab| PanelKind::SIDEBAR_PANELS.contains(tab))
        {
            continue;
        }
        seen = true;
        let content_width = sidebar_content_width(ui, &leaf.tabs, spacing);
        let full_width = leaf.rect.width() - 12.0;
        let usable = leaf.rect.width() - 2.0 * gutter;
        wants |= content_width > full_width + 0.5 && usable > 40.0;
    }
    seen.then_some(wants)
}

fn sidebar_content_width(ui: &egui::Ui, tabs: &[PanelKind], spacing: f32) -> f32 {
    let mut width = 0.0;
    for (index, tab) in tabs.iter().enumerate() {
        if index > 0 {
            width += spacing;
        }
        let galley = egui::WidgetText::from(tab.title()).into_galley(
            ui,
            None,
            f32::INFINITY,
            egui::TextStyle::Button,
        );
        width += galley.size().x + 16.0;
    }
    width
}

/// Whether the repository tab bar overflows and can fit the reserved arrow
/// gutters. Returns `None` until the dock has been laid out at least once.
fn repo_wants_arrows(
    ui: &egui::Ui,
    dock: &DockState<RepoKey>,
    workspace: &Workspace,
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
        let content_width = repo_content_width(ui, workspace, &leaf.tabs, spacing);
        let full_width = leaf.rect.width() - 12.0;
        let usable = leaf.rect.width() - 2.0 * gutter;
        wants |= content_width > full_width + 0.5 && usable > 40.0;
    }
    seen.then_some(wants)
}

fn repo_content_width(ui: &egui::Ui, workspace: &Workspace, tabs: &[RepoKey], spacing: f32) -> f32 {
    let mut width = 0.0;
    for (index, key) in tabs.iter().enumerate() {
        if index > 0 {
            width += spacing;
        }
        let title = workspace.title_of_key(*key).unwrap_or_default();
        let label = format!("{} {title}", icon_label(Icon::Folder));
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

/// Inner tab-bar rect plus the two arrow rects, which sit in the reserved
/// gutters outside the inner rect so they never cover a tab.
fn sidebar_arrow_rects(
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

struct RepoDockViewer<'a> {
    app: &'a mut CentolaApp,
    tab_index: usize,
    palette: theme::Palette,
    close_terminal: bool,
}

impl TabViewer for RepoDockViewer<'_> {
    type Tab = PanelKind;

    fn id(&mut self, tab: &mut Self::Tab) -> egui::Id {
        egui::Id::unique(("centola-panel", *tab))
    }

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        if matches!(*tab, PanelKind::History) {
            return egui::WidgetText::default();
        }
        if PanelKind::SIDEBAR_PANELS.contains(tab) {
            return egui::WidgetText::from(tab.title());
        }
        let icon = tab.icon();
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &format!("{} ", icon_label(icon)),
            0.0,
            egui::TextFormat {
                color: self.app.theme_color(),
                ..Default::default()
            },
        );
        job.append(tab.title(), 0.0, egui::TextFormat::default());
        job.into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        match *tab {
            PanelKind::History => self.app.history_panel(ui),
            PanelKind::Commit => self.app.detail_panel(ui),
            PanelKind::Status => self.app.status_panel(ui),
            PanelKind::Branches => self.app.branches_panel(ui),
            PanelKind::Tags => self.app.tags_panel(ui),
            PanelKind::Remotes => self.app.remotes_panel(ui),
            PanelKind::Submodules => self.app.submodules_panel(ui),
            PanelKind::Worktrees => self.app.worktrees_panel(ui),
            PanelKind::Stashes => self.app.stashes_panel(ui),
            PanelKind::Operations => self.app.operations_panel(ui),
            PanelKind::Terminal => self.app.terminal_panel(ui, self.tab_index),
            PanelKind::Agent => self.app.agent_panel(ui, self.tab_index),
            PanelKind::MergeRequests => self.app.merge_requests_panel(ui, self.tab_index),
        }
    }

    fn tab_style_override(
        &self,
        tab: &Self::Tab,
        global_style: &egui_dock::TabStyle,
    ) -> Option<egui_dock::TabStyle> {
        if !PanelKind::SIDEBAR_PANELS.contains(tab) {
            return None;
        }
        let mut style = global_style.clone();
        style.tab_body.bg_fill = self.palette.elevated;
        Some(style)
    }

    fn is_closeable(&self, tab: &Self::Tab) -> bool {
        matches!(tab, PanelKind::Terminal)
    }

    fn on_tab_button(&mut self, tab: &mut Self::Tab, response: &egui::Response) {
        if matches!(*tab, PanelKind::Terminal) && response.clicked() {
            self.close_terminal = true;
        }
    }

    fn allowed_in_windows(&self, _tab: &mut Self::Tab) -> bool {
        false
    }
}

struct RepoTabViewer<'a> {
    app: &'a mut CentolaApp,
    activated: bool,
    open_requested: bool,
}

impl TabViewer for RepoTabViewer<'_> {
    type Tab = RepoKey;

    fn id(&mut self, tab: &mut Self::Tab) -> egui::Id {
        egui::Id::unique(("repo-tab", tab.0))
    }

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        let title = self
            .app
            .workspace
            .title_of_key(*tab)
            .unwrap_or("Repository");
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &format!("{} ", icon_label(Icon::Folder)),
            0.0,
            egui::TextFormat {
                color: self.app.theme_color(),
                ..Default::default()
            },
        );
        job.append(title, 0.0, egui::TextFormat::default());
        job.into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        let Some(index) = self.app.workspace.index_of_key(*tab) else {
            return;
        };
        if self.app.workspace.active_index() != Some(index) && self.app.activate_tab_inner(index) {
            self.activated = true;
        }
        self.app.repo_content_at(index, ui);
    }

    fn is_closeable(&self, _tab: &Self::Tab) -> bool {
        true
    }

    fn on_add(&mut self, _path: egui_dock::NodePath) {
        self.open_requested = true;
    }

    fn allowed_in_windows(&self, _tab: &mut Self::Tab) -> bool {
        false
    }

    fn scroll_bars(&self, _tab: &Self::Tab) -> [bool; 2] {
        [false, false]
    }
}

impl CentolaApp {
    fn theme_color(&self) -> egui::Color32 {
        theme::accent_for(self.theme)
    }
}

fn paint_ref_kind_icon(ui: &mut egui::Ui, kind: RefKind) {
    let Some(icon) = icons::RefIcon::from_ref_kind(kind) else {
        return;
    };
    let palette = theme::active_palette(ui);
    let color = match icon {
        icons::RefIcon::Local => palette.accent,
        icons::RefIcon::Remote => palette.success,
        icons::RefIcon::Tag => palette.warning,
        icons::RefIcon::Stash => palette.danger,
    };
    icons::ref_icon_widget(ui, icon, 12.0, color);
}

/// Branch and tag row shared by the sidebar lists.
///
/// The row owns the click target so the whole width opens the context menu and
/// the hover highlight covers the row instead of only the label.
fn ref_row(ui: &mut egui::Ui, kind: RefKind, name: &str, selected: bool) -> egui::Response {
    let height = ui.spacing().interact_size.y.max(22.0);
    let text_color = if selected {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().text_color()
    };
    table_row(ui, height, false, selected, egui::Sense::click(), |row| {
        row.spacing_mut().item_spacing.x = 6.0;
        paint_ref_kind_icon(row, kind);
        row.add(
            egui::Label::new(egui::RichText::new(name).monospace().color(text_color))
                .selectable(false),
        );
    })
}

fn icon_label(icon: Icon) -> &'static str {
    match icon {
        Icon::History => "📜",
        Icon::Detail => "📋",
        Icon::Document => "📄",
        Icon::Review => "✅",
        Icon::Compare => "🔀",
        Icon::Commit => "⚫",
        Icon::Branch => "🌿",
        Icon::Push => "⬆",
        Icon::Folder => "📁",
        Icon::Open => "📂",
        Icon::Stash => "📥",
        Icon::Refresh => "🔄",
        Icon::Terminal => "💻",
        Icon::Tag => "🔖",
        Icon::Pull => "⬇",
        Icon::Close => "✖",
        Icon::Search => "🔍",
        Icon::Settings => "⚙",
        Icon::ChevronDown => "v",
        Icon::ChevronLeft => "<",
        Icon::ChevronRight => ">",
        Icon::Plus => "➕",
        Icon::Play => "▶",
        Icon::Pause => "⏸",
        Icon::WindowMinimize => "−",
        Icon::WindowMaximize => "□",
        Icon::WindowRestore => "❐",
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
        self.drain_events(now);
        self.poll_activity(ui);
        self.poll_review_jobs(ui);
        self.graph.ai_available = self.ai_available;

        let palette = theme::active_palette(ui);
        let _title_bar = egui::Panel::top("toolbar")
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

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(palette.canvas))
            .show(ui, |ui| {
                if self.workspace.tabs().is_empty() {
                    self.repo_content(ui);
                } else {
                    self.repo_tab_dock(ui);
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

        let ctx = ui.ctx().clone();
        let agent_repo = self.repo_id();
        self.agent.open_repos = self
            .workspace
            .tabs()
            .iter()
            .filter_map(|tab| tab.repo.clone())
            .collect();
        if let Some(repo) = &self.state.repo
            && !self.agent.open_repos.iter().any(|open| open.id == repo.id)
        {
            self.agent.open_repos.push(repo.clone());
        }
        if self.ai_available {
            let agent_response = self.agent.show(&ctx, &mut self.diff_viewer, agent_repo);
            self.handle_agent_response(&ctx, agent_response);
        }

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

struct SubmoduleColumns {
    path: f32,
    commit: f32,
    state: f32,
    describe: f32,
}

impl SubmoduleColumns {
    fn for_width(width: f32) -> Self {
        let spacing = TABLE_SPACING * 3.0;
        let usable = (width - spacing).max(0.0);
        let commit = 90.0_f32.min(usable * 0.15);
        let state = 100.0_f32.min(usable * 0.18);
        let describe = 140.0_f32.min(usable * 0.24);
        let path = (usable - commit - state - describe).max(0.0);
        Self {
            path,
            commit,
            state,
            describe,
        }
    }
}

fn submodules_header(ui: &mut egui::Ui, columns: &SubmoduleColumns, height: f32) {
    let response = table_row(ui, height, false, false, egui::Sense::hover(), |row| {
        for (label, width) in [
            ("Path", columns.path),
            ("Commit", columns.commit),
            ("State", columns.state),
            ("Describe", columns.describe),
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

fn submodule_state_text(
    submodule: &git_centola_types::SubmoduleInfo,
    palette: &theme::Palette,
) -> egui::RichText {
    use git_centola_types::SubmoduleState;
    let color = match submodule.state {
        SubmoduleState::Current => palette.success,
        SubmoduleState::Modified => palette.warning,
        SubmoduleState::Conflict => palette.danger,
        SubmoduleState::Uninitialized | SubmoduleState::Unknown => palette.text_muted,
    };
    egui::RichText::new(format!("{:?}", submodule.state)).color(color)
}

struct WorktreeColumns {
    path: f32,
    branch: f32,
    head: f32,
    state: f32,
}

impl WorktreeColumns {
    fn for_width(width: f32) -> Self {
        let spacing = TABLE_SPACING * 3.0;
        let usable = (width - spacing).max(0.0);
        let branch = 140.0_f32.min(usable * 0.22);
        let head = 90.0_f32.min(usable * 0.14);
        let state = 110.0_f32.min(usable * 0.18);
        let path = (usable - branch - head - state).max(0.0);
        Self {
            path,
            branch,
            head,
            state,
        }
    }
}

fn worktrees_header(ui: &mut egui::Ui, columns: &WorktreeColumns, height: f32) {
    let response = table_row(ui, height, false, false, egui::Sense::hover(), |row| {
        for (label, width) in [
            ("Path", columns.path),
            ("Branch", columns.branch),
            ("HEAD", columns.head),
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

fn worktree_state_text(worktree: &WorktreeInfo, palette: &theme::Palette) -> egui::RichText {
    let mut parts = Vec::new();
    if worktree.bare {
        parts.push("bare");
    }
    if worktree.detached {
        parts.push("detached");
    }
    if worktree.locked.is_some() {
        parts.push("locked");
    }
    if worktree.prunable.is_some() {
        parts.push("prunable");
    }
    if parts.is_empty() {
        return egui::RichText::new("—").weak();
    }
    let text = parts.join(", ");
    let color = if worktree.prunable.is_some() {
        palette.danger
    } else if worktree.locked.is_some() || worktree.detached {
        palette.warning
    } else {
        palette.text_muted
    };
    egui::RichText::new(text).color(color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::diff::change_count_job;

    #[test]
    fn resize_bands_cover_each_edge_and_corner() {
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(800.0, 600.0));
        let bands = resize_bands(rect, 5.0);

        let direction_at = |pos| {
            bands
                .iter()
                .find(|band| band.rect.contains(pos))
                .map(|band| band.direction)
        };

        assert_eq!(
            direction_at(egui::pos2(400.0, 22.0)),
            Some(egui::ResizeDirection::North)
        );
        assert_eq!(
            direction_at(egui::pos2(400.0, 618.0)),
            Some(egui::ResizeDirection::South)
        );
        assert_eq!(
            direction_at(egui::pos2(12.0, 300.0)),
            Some(egui::ResizeDirection::West)
        );
        assert_eq!(
            direction_at(egui::pos2(808.0, 300.0)),
            Some(egui::ResizeDirection::East)
        );
        assert_eq!(
            direction_at(egui::pos2(12.0, 22.0)),
            Some(egui::ResizeDirection::NorthWest)
        );
        assert_eq!(
            direction_at(egui::pos2(808.0, 22.0)),
            Some(egui::ResizeDirection::NorthEast)
        );
        assert_eq!(
            direction_at(egui::pos2(12.0, 618.0)),
            Some(egui::ResizeDirection::SouthWest)
        );
        assert_eq!(
            direction_at(egui::pos2(808.0, 618.0)),
            Some(egui::ResizeDirection::SouthEast)
        );
        assert_eq!(direction_at(egui::pos2(400.0, 300.0)), None);
    }

    fn app_with_workspace(workspace: Workspace) -> (CentolaApp, mpsc::Receiver<CommandEnvelope>) {
        let (commands, command_rx) = mpsc::channel(64);
        let (event_tx, event_rx) = mpsc::channel(8);
        let state_dir = tempfile::tempdir().expect("state dir");
        let app = CentolaApp {
            state: AppState::default(),
            workspace,
            commands,
            event_tx,
            event_rx,
            cancel: CancellationToken::new(),
            runtime: Some(Runtime::new().expect("runtime")),
            watcher: None,
            next_request: 1,
            graph: GraphInteraction::default(),
            diff_viewer: DiffViewer::default(),
            diff_view: DiffView::default(),
            dialogs: Dialogs::default(),
            agent: AgentWindowState::default(),
            toasts: Toasts::default(),
            theme: Theme::default(),
            ai_available: true,
            pending_theme: None,
            ui_state_path: state_dir.path().join("ui-state.json"),
            last_notice: None,
            last_error: None,
            last_activity_poll: 0.0,
            last_review_poll: 0.0,
            refresh_pending: false,
            last_refresh: None,
            reveal_detail: false,
            detail_view: DetailView::default(),
            history_layout: None,
            history_layout_revision: 0,
            pending: HashMap::new(),
            repo_dock_suspended: false,
            pending_persist: false,
            agent_restore: Vec::new(),
            agent_restore_active: None,
        };
        (app, command_rx)
    }

    fn sample_changes(iid: u64) -> git_centola_types::ReviewChanges {
        use git_centola_types as T;
        T::ReviewChanges {
            forge: T::ForgeKind::GitLab,
            mr: T::ReviewRequest {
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
            },
            files: Vec::new(),
            diff_refs: T::DiffRefs {
                base_sha: "a".repeat(40),
                head_sha: "b".repeat(40),
                start_sha: "a".repeat(40),
            },
            commit: None,
            compare: None,
        }
    }

    fn sample_job(id: &str) -> git_centola_types::ReviewJob {
        git_centola_types::ReviewJob {
            id: id.to_owned(),
            state: git_centola_types::ReviewJobState::Running,
            batch_index: 0,
            batch_total: 1,
            batch_step: 0,
            trace: Vec::new(),
            prompts: Vec::new(),
            llm_duration_ms: 0,
            comments: Vec::new(),
            error: None,
            stalled_batch: None,
        }
    }

    fn sample_agent_job(
        id: &str,
        state: git_centola_types::AgentJobState,
    ) -> git_centola_types::AgentJob {
        git_centola_types::AgentJob {
            id: id.to_owned(),
            mode: git_centola_types::AgentTaskMode::Feature,
            state,
            todos: Vec::new(),
            commits: Vec::new(),
            resumable: false,
            prompt_count: 0,
            summary: None,
            diff_bytes: 0,
            diff_preview: String::new(),
            error: None,
        }
    }

    #[test]
    fn activating_a_restored_tab_opens_its_repository() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/one"));
        workspace.open_path(PathBuf::from("/tmp/two"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);

        app.activate_tab(1);

        let envelope = commands.try_recv().expect("open repo command");
        assert_eq!(
            envelope.command,
            Command::OpenRepo {
                path: PathBuf::from("/tmp/two")
            }
        );
    }

    fn repo(path: &str, id: u64) -> git_centola_types::RepoInfo {
        git_centola_types::RepoInfo {
            id: RepoId(id),
            path: PathBuf::from(path),
            git_dir: PathBuf::from(path).join(".git"),
            name: path.to_owned(),
        }
    }

    fn commit(id: &str) -> git_centola_types::Commit {
        git_centola_types::Commit {
            id: id.to_owned(),
            short_id: id.chars().take(7).collect(),
            summary: format!("commit {id}"),
            author_name: "Ada".to_owned(),
            author_email: "ada@example.com".to_owned(),
            authored_at: "2026-01-01T00:00:00+00:00".to_owned(),
            parents: Vec::new(),
            refs: Vec::new(),
        }
    }

    #[test]
    fn switching_back_restores_the_tabs_history() {
        let mut workspace = Workspace::default();
        let one = repo("/tmp/one", 1);
        let two = repo("/tmp/two", 2);
        workspace.open_repo(one.clone());
        workspace.open_repo(two);
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(one);
        app.state.commits = vec![commit("aaaaaaa")];
        app.state.history_loaded = true;
        app.state.history_exhausted = true;

        app.activate_tab(1);
        assert!(app.state.commits.is_empty());

        app.activate_tab(0);
        assert_eq!(app.state.commits, vec![commit("aaaaaaa")]);
        assert!(app.state.history_loaded);
        assert!(app.state.history_exhausted);
    }

    fn pending_status() -> git_centola_types::RepoStatus {
        git_centola_types::RepoStatus {
            clean: false,
            files: vec![git_centola_types::StatusFile {
                path: "src/a.rs".to_owned(),
                old_path: None,
                status: git_centola_types::StatusEntry {
                    index: ' ',
                    worktree: 'M',
                },
                additions: 1,
                deletions: 0,
                binary: false,
            }],
            ..git_centola_types::RepoStatus::default()
        }
    }

    #[test]
    fn history_panel_marks_the_layout_cache_current() {
        use crate::widgets::commit_graph::GraphNodeKind;
        use egui_kittest::Harness;

        let mut workspace = Workspace::default();
        workspace.open_repo(repo("/tmp/one", 1));
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/one", 1));
        app.state.commits = vec![commit("aaaaaaa")];
        app.state.history_loaded = true;
        app.state.history_exhausted = true;
        app.state.status = Some(pending_status());
        app.state.history_revision = app.state.history_revision.wrapping_add(1);

        let mut harness = Harness::builder()
            .with_size([420.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.history_panel(ui), app);
        harness.run();

        let app = harness.state();
        assert_eq!(app.history_layout_revision, app.state.history_revision);
        let layout = app.history_layout.as_ref().expect("history layout");
        assert!(
            layout
                .layout
                .rows
                .iter()
                .any(|row| row.kind == GraphNodeKind::PendingChanges)
        );
    }

    #[test]
    fn conflicted_files_are_not_counted_as_pending_changes() {
        use crate::widgets::commit_graph::GraphNodeKind;
        use egui_kittest::Harness;

        let mut workspace = Workspace::default();
        workspace.open_repo(repo("/tmp/one", 1));
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/one", 1));
        app.state.commits = vec![commit("aaaaaaa")];
        app.state.history_loaded = true;
        app.state.history_exhausted = true;
        app.state.conflicts = vec![git_centola_types::ConflictEntry {
            path: "src/a.rs".to_owned(),
            status: git_centola_types::StatusEntry {
                index: 'U',
                worktree: 'U',
            },
        }];
        app.state.status = Some(git_centola_types::RepoStatus {
            clean: false,
            files: vec![
                git_centola_types::StatusFile {
                    path: "src/a.rs".to_owned(),
                    old_path: None,
                    status: git_centola_types::StatusEntry {
                        index: 'U',
                        worktree: 'U',
                    },
                    additions: 0,
                    deletions: 0,
                    binary: false,
                },
                git_centola_types::StatusFile {
                    path: "src/b.rs".to_owned(),
                    old_path: None,
                    status: git_centola_types::StatusEntry {
                        index: 'A',
                        worktree: ' ',
                    },
                    additions: 1,
                    deletions: 0,
                    binary: false,
                },
            ],
            ..git_centola_types::RepoStatus::default()
        });
        app.state.history_revision = app.state.history_revision.wrapping_add(1);

        let mut harness = Harness::builder()
            .with_size([420.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.history_panel(ui), app);
        harness.run();

        let rows = &harness
            .state()
            .history_layout
            .as_ref()
            .expect("history layout")
            .layout
            .rows;
        assert!(rows.iter().any(|row| row.kind == GraphNodeKind::Conflict));
        assert!(
            !rows
                .iter()
                .any(|row| row.kind == GraphNodeKind::PendingChanges),
            "pending changes are part of the merge conflict being resolved"
        );

        harness.state_mut().state.status = Some(git_centola_types::RepoStatus {
            clean: false,
            files: vec![git_centola_types::StatusFile {
                path: "src/b.rs".to_owned(),
                old_path: None,
                status: git_centola_types::StatusEntry {
                    index: 'A',
                    worktree: ' ',
                },
                additions: 1,
                deletions: 0,
                binary: false,
            }],
            ..git_centola_types::RepoStatus::default()
        });
        harness.state_mut().state.conflicts.clear();
        harness.state_mut().state.history_revision =
            harness.state().state.history_revision.wrapping_add(1);
        harness.run();

        let rows = &harness
            .state()
            .history_layout
            .as_ref()
            .expect("history layout")
            .layout
            .rows;
        assert!(!rows.iter().any(|row| row.kind == GraphNodeKind::Conflict));
        let pending = rows
            .iter()
            .find(|row| row.kind == GraphNodeKind::PendingChanges)
            .expect("pending changes return once the conflict is resolved");
        assert_eq!(pending.label, "1 pending change");
    }

    #[test]
    fn switching_tabs_restores_pending_changes_without_waiting_for_status() {
        use crate::widgets::commit_graph::GraphNodeKind;
        use egui_kittest::Harness;

        let mut workspace = Workspace::default();
        let one = repo("/tmp/one", 1);
        let two = repo("/tmp/two", 2);
        workspace.open_repo(one.clone());
        workspace.open_repo(two);
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(one);
        app.state.commits = vec![commit("aaaaaaa")];
        app.state.history_loaded = true;
        app.state.history_exhausted = true;
        app.state.status = Some(pending_status());
        app.state.history_revision = app.state.history_revision.wrapping_add(1);

        let mut harness = Harness::builder()
            .with_size([420.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.history_panel(ui), app);
        harness.run();
        assert!(
            harness
                .state()
                .history_layout
                .as_ref()
                .expect("history layout")
                .layout
                .rows
                .iter()
                .any(|row| row.kind == GraphNodeKind::PendingChanges)
        );

        harness.state_mut().activate_tab(1);
        harness.state_mut().activate_tab(0);
        assert!(
            harness.state().state.status.is_some(),
            "tab status is restored immediately"
        );
        harness.run();

        let app = harness.state();
        let layout = app
            .history_layout
            .as_ref()
            .expect("restored history layout");
        assert!(
            layout
                .layout
                .rows
                .iter()
                .any(|row| row.kind == GraphNodeKind::PendingChanges)
        );
    }

    #[test]
    fn ignores_stale_results_from_an_inactive_repository() {
        let mut workspace = Workspace::default();
        let one = repo("/tmp/one", 1);
        let two = repo("/tmp/two", 2);
        workspace.open_repo(one.clone());
        workspace.open_repo(two.clone());
        workspace.set_active(1);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(two);

        let request_id = RequestId(7);
        app.pending.insert(
            request_id,
            PendingRequest {
                target: None,
                repo: Some(one.id),
                kind: CommandKind::LogPage,
                label: None,
            },
        );
        app.event_tx
            .try_send(Event::CommandCompleted {
                request_id,
                result: git_centola_types::CommandResult::LogPage {
                    commits: vec![commit("aaaaaaa")],
                    skip: 0,
                    done: true,
                },
            })
            .expect("queue stale event");
        app.drain_events(0.0);

        assert!(app.state.commits.is_empty());
    }

    #[test]
    fn background_repo_open_attaches_without_switching_the_active_repository() {
        let mut workspace = Workspace::default();
        let one = repo("/tmp/one", 1);
        let two = repo("/tmp/two", 2);
        workspace.open_path(one.path.clone());
        workspace.open_path(two.path.clone());
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(one.clone());

        let request_id = RequestId(7);
        app.pending.insert(
            request_id,
            PendingRequest {
                target: Some(PendingTarget::WorkspaceRepo),
                repo: Some(one.id),
                kind: CommandKind::OpenRepo,
                label: None,
            },
        );
        app.event_tx
            .try_send(Event::CommandCompleted {
                request_id,
                result: git_centola_types::CommandResult::RepoOpened { repo: two.clone() },
            })
            .expect("queue repo opened event");
        app.drain_events(0.0);

        assert_eq!(app.workspace.active_index(), Some(0));
        assert_eq!(app.state.repo.as_ref().map(|repo| repo.id), Some(one.id));
        assert_eq!(
            app.workspace.tabs()[1].repo.as_ref().map(|repo| repo.id),
            Some(two.id)
        );
    }

    #[test]
    fn review_with_ai_opens_the_agent_and_starts_commit_review() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        let repo = git_centola_types::RepoInfo {
            id: RepoId(7),
            path: PathBuf::from("/tmp/repo"),
            git_dir: PathBuf::from("/tmp/repo/.git"),
            name: "repo".to_owned(),
        };
        app.state.repo = Some(repo.clone());

        app.handle_graph_action(
            GraphAction::ReviewWithAi("abc123".to_owned()),
            &egui::Context::default(),
        );

        assert_eq!(app.state.selected_commit.as_deref(), Some("abc123"));
        assert!(app.agent.open);
        assert_eq!(
            commands.try_recv().expect("review command").command,
            Command::StartCommitReview {
                repo: repo.id,
                hash: "abc123".to_owned(),
                provider_id: None,
                rule: None,
            }
        );
    }

    #[test]
    fn agent_toggle_opens_and_closes_the_agent_window() {
        let (mut app, _commands) = app_with_workspace(Workspace::default());

        assert!(!app.agent.open);
        app.toggle_agent();
        assert!(app.agent.open);
        app.toggle_agent();
        assert!(!app.agent.open);
    }

    #[test]
    fn agent_toggle_does_nothing_when_ai_is_disabled() {
        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.ai_available = false;

        app.toggle_agent();

        assert!(!app.agent.open);
    }

    #[test]
    fn review_with_ai_is_ignored_when_ai_is_disabled() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));
        app.ai_available = false;

        app.handle_graph_action(
            GraphAction::ReviewWithAi("abc123".to_owned()),
            &egui::Context::default(),
        );

        assert!(!app.agent.open);
        assert!(app.state.selected_commit.is_none());
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn disabling_ai_closes_the_agent_and_applies_to_the_app() {
        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.agent.open = true;
        app.dialogs.ai_conflict.open = true;
        let mut settings = Settings::default();
        settings.ai.enabled = false;
        let request_id = RequestId(7);

        app.event_tx
            .try_send(Event::CommandCompleted {
                request_id,
                result: git_centola_types::CommandResult::SettingsUpdated {
                    settings: settings.public(),
                },
            })
            .expect("queue settings event");
        app.drain_events(0.0);

        assert!(!app.ai_available);
        assert!(!app.agent.open);
        assert!(!app.dialogs.ai_conflict.open);
    }

    #[test]
    fn enabling_ai_without_a_configured_model_keeps_ai_actions_hidden() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));
        app.agent.open = true;
        let settings = Settings::default();

        app.event_tx
            .try_send(Event::CommandCompleted {
                request_id: RequestId(7),
                result: git_centola_types::CommandResult::SettingsUpdated {
                    settings: settings.public(),
                },
            })
            .expect("queue settings event");
        app.drain_events(0.0);

        assert!(!app.ai_available);
        assert!(!app.agent.open);

        app.handle_graph_action(
            GraphAction::ReviewWithAi("abc123".to_owned()),
            &egui::Context::default(),
        );

        assert!(app.state.selected_commit.is_none());
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn the_conflict_graph_status_reveals_the_detail_panel() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));

        app.handle_graph_action(GraphAction::OpenConflicts, &egui::Context::default());

        assert_eq!(app.detail_view, DetailView::Conflicts);
        assert!(app.reveal_detail);
    }

    #[test]
    fn the_pending_changes_graph_status_reveals_the_detail_panel() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));

        app.handle_graph_action(GraphAction::OpenPendingChanges, &egui::Context::default());

        assert_eq!(app.detail_view, DetailView::PendingChanges);
        assert!(app.reveal_detail);
    }

    #[test]
    fn the_detail_panel_lists_pending_changes_and_opens_their_diff() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));
        app.state.status = Some(git_centola_types::RepoStatus {
            clean: false,
            files: vec![git_centola_types::StatusFile {
                path: "src/a.rs".to_owned(),
                old_path: None,
                status: git_centola_types::StatusEntry {
                    index: ' ',
                    worktree: 'M',
                },
                additions: 3,
                deletions: 1,
                binary: false,
            }],
            ..git_centola_types::RepoStatus::default()
        });

        let mut harness = Harness::builder()
            .with_size([420.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.detail_panel(ui), app);
        harness.run();

        assert!(harness.query_by_label("Pending changes (1)").is_none());
        harness
            .state_mut()
            .handle_graph_action(GraphAction::OpenPendingChanges, &egui::Context::default());
        harness.run();

        assert!(harness.query_by_label("Pending changes (1)").is_some());
        assert!(harness.query_by_label("Diff").is_none());
        harness.get_by_label("+3 -1  M  src/a.rs").click();
        harness.run();

        assert_eq!(
            commands.try_recv().expect("worktree diff command").command,
            Command::WorktreeDiff {
                repo: RepoId(7),
                path: "src/a.rs".to_owned(),
                old_path: None,
            }
        );
    }

    #[test]
    fn the_detail_panel_shows_conflicts_instead_of_the_commit_detail() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));
        let commit = git_centola_types::Commit {
            id: "abc123".to_owned(),
            short_id: "abc123".to_owned(),
            summary: "Selected commit summary".to_owned(),
            author_name: "Ada".to_owned(),
            author_email: "ada@example.com".to_owned(),
            authored_at: "2024-01-01".to_owned(),
            parents: Vec::new(),
            refs: Vec::new(),
        };
        app.state.selected_commit = Some(commit.id.clone());
        app.state.commit_details = Some(git_centola_types::CommitDetails {
            commit,
            files: Vec::new(),
        });
        app.state.conflicts = vec![git_centola_types::ConflictEntry {
            path: "src/a.rs".to_owned(),
            status: git_centola_types::StatusEntry {
                index: 'U',
                worktree: 'U',
            },
        }];
        app.detail_view = DetailView::Commit;

        let mut harness = Harness::builder()
            .with_size([420.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.detail_panel(ui), app);
        harness.run();

        assert!(harness.query_by_label("Selected commit summary").is_some());
        assert!(harness.query_by_label("Conflicts (1)").is_none());

        harness
            .state_mut()
            .handle_graph_action(GraphAction::OpenConflicts, &egui::Context::default());
        harness.run();

        assert!(harness.query_by_label("Selected commit summary").is_none());
        assert!(harness.query_by_label("Conflicts (1)").is_some());
        assert!(harness.state().state.selected_commit.is_none());
        assert!(harness.state().state.commit_details.is_none());
    }

    #[test]
    fn the_detail_panel_renders_commit_metadata() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));
        let commit = git_centola_types::Commit {
            id: "0123456789abcdef".to_owned(),
            short_id: "0123456".to_owned(),
            summary: "Selected commit summary".to_owned(),
            author_name: "Ada Lovelace".to_owned(),
            author_email: "ada@example.com".to_owned(),
            authored_at: "2026-12-08T08:57:15Z".to_owned(),
            parents: Vec::new(),
            refs: Vec::new(),
        };
        app.state.selected_commit = Some(commit.id.clone());
        app.state.commit_details = Some(git_centola_types::CommitDetails {
            commit,
            files: Vec::new(),
        });
        app.detail_view = DetailView::Commit;

        let mut harness = Harness::builder()
            .with_size([420.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.detail_panel(ui), app);
        harness.run();

        assert!(harness.query_by_label("Selected commit summary").is_some());
        assert!(harness.query_by_label("Ada Lovelace").is_some());
        assert!(harness.query_by_label("<ada@example.com>").is_some());
        assert!(harness.query_by_label("0123456").is_some());
        assert!(harness.query_by_label("No changed files.").is_some());
    }

    #[test]
    fn the_detail_panel_conflict_button_opens_the_resolver() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));

        app.apply_actions(
            vec![UiAction::LoadConflictSides("src/a.rs".to_owned())],
            None,
        );

        assert!(app.dialogs.conflict.open);
        assert_eq!(app.dialogs.conflict.resolver.path, "src/a.rs");
        assert_eq!(
            commands.try_recv().expect("conflict sides command").command,
            Command::ConflictSides {
                repo: RepoId(7),
                path: "src/a.rs".to_owned(),
            }
        );
    }

    #[test]
    fn the_conflict_file_row_opens_the_resolver() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));
        app.state.conflicts = vec![git_centola_types::ConflictEntry {
            path: "src/a.rs".to_owned(),
            status: git_centola_types::StatusEntry {
                index: 'U',
                worktree: 'U',
            },
        }];
        app.detail_view = DetailView::Conflicts;

        let mut harness = Harness::builder()
            .with_size([420.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.detail_panel(ui), app);
        harness.run();

        harness.get_by_label("UU  src/a.rs").click();
        harness.run();

        assert!(harness.state().dialogs.conflict.open);
        assert_eq!(harness.state().dialogs.conflict.resolver.path, "src/a.rs");
    }

    #[test]
    fn the_conflict_file_row_opens_a_context_menu() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));
        app.state.conflicts = vec![git_centola_types::ConflictEntry {
            path: "src/a.rs".to_owned(),
            status: git_centola_types::StatusEntry {
                index: 'U',
                worktree: 'U',
            },
        }];
        app.detail_view = DetailView::Conflicts;

        let mut harness = Harness::builder()
            .with_size([420.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.detail_panel(ui), app);
        harness.run();

        harness.get_by_label("UU  src/a.rs").click_secondary();
        harness.run();

        assert!(harness.query_by_label("Open resolver…").is_some());
        assert!(harness.query_by_label("Use current file").is_some());
        assert!(harness.query_by_label("Use incoming file").is_some());
        assert!(harness.query_by_label("Copy path").is_some());

        harness.get_by_label("Use incoming file").click();
        harness.run();

        assert_eq!(
            commands.try_recv().expect("resolve side command").command,
            Command::ResolveConflictSide {
                repo: RepoId(7),
                path: "src/a.rs".to_owned(),
                side: ConflictResolution::Theirs,
            }
        );
    }

    #[test]
    fn revealing_the_detail_panel_activates_the_commit_tab() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        let mut dock = default_dock();
        app.reveal_detail = true;

        app.reveal_detail_panel(&mut dock);

        assert!(!app.reveal_detail);
        let (node, _) = dock
            .main_surface()
            .find_tab(&PanelKind::Commit)
            .expect("commit tab");
        let leaf = match &dock.main_surface()[node] {
            egui_dock::Node::Leaf(leaf) => leaf,
            _ => panic!("commit tab lives in a leaf"),
        };
        assert_eq!(leaf.tabs.get(leaf.active.0), Some(&PanelKind::Commit));
    }

    #[test]
    fn syncing_a_remote_branch_sends_fast_forward() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        let repo = git_centola_types::RepoInfo {
            id: RepoId(7),
            path: PathBuf::from("/tmp/repo"),
            git_dir: PathBuf::from("/tmp/repo/.git"),
            name: "repo".to_owned(),
        };
        app.state.repo = Some(repo.clone());

        app.handle_graph_action(
            GraphAction::SyncRemoteBranch {
                remote: "origin".to_owned(),
                branch: "feature".to_owned(),
            },
            &egui::Context::default(),
        );

        assert_eq!(
            commands.try_recv().expect("fast-forward command").command,
            Command::FastForwardBranch {
                repo: repo.id,
                name: "feature".to_owned(),
                target: "origin/feature".to_owned(),
            }
        );
    }

    #[test]
    fn double_clicking_a_remote_branch_checks_out_and_updates_it() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        let repo = git_centola_types::RepoInfo {
            id: RepoId(7),
            path: PathBuf::from("/tmp/repo"),
            git_dir: PathBuf::from("/tmp/repo/.git"),
            name: "repo".to_owned(),
        };
        app.state.repo = Some(repo.clone());

        app.handle_graph_action(
            GraphAction::CheckoutRemoteBranch {
                remote: "origin".to_owned(),
                branch: "feature".to_owned(),
            },
            &egui::Context::default(),
        );

        assert_eq!(
            commands.try_recv().expect("checkout command").command,
            Command::CheckoutBranch {
                repo: repo.id,
                name: "origin/feature".to_owned(),
                remote: true,
                update: true,
            }
        );
    }

    #[test]
    fn selecting_a_stash_loads_its_details_in_the_detail_panel() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        let info = repo("/tmp/repo", 7);
        app.state.repo = Some(info.clone());
        app.state.stashes = vec![StashEntry {
            selector: "stash@{0}".to_owned(),
            id: "abc1234".to_owned(),
            base: "def5678".to_owned(),
            message: "WIP fixture".to_owned(),
        }];

        app.select_stash("stash@{0}");

        assert_eq!(app.state.selected_commit.as_deref(), Some("abc1234"));
        assert!(app.state.commit_details.is_none());
        assert!(app.reveal_detail);
        assert_eq!(
            commands.try_recv().expect("stash details command").command,
            Command::CommitDetails {
                repo: info.id,
                id: "abc1234".to_owned(),
            }
        );
        assert_eq!(
            app.selected_stash().map(|stash| stash.selector),
            Some("stash@{0}".to_owned())
        );
    }

    #[test]
    fn compare_with_branch_opens_the_diff_dialog_and_requests_changes() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        let repo = git_centola_types::RepoInfo {
            id: RepoId(7),
            path: PathBuf::from("/tmp/repo"),
            git_dir: PathBuf::from("/tmp/repo/.git"),
            name: "repo".to_owned(),
        };
        app.state.repo = Some(repo.clone());
        app.state.status = Some(git_centola_types::RepoStatus {
            branch: Some("main".to_owned()),
            upstream: None,
            ahead: 0,
            behind: 0,
            detached: false,
            clean: true,
            operation: None,
            files: Vec::new(),
        });

        app.compare_with_branch("feature".to_owned());

        assert!(app.dialogs.compare.open);
        assert_eq!(app.dialogs.compare.base, "main");
        assert_eq!(app.dialogs.compare.head, "feature");
        assert_eq!(
            commands.try_recv().expect("compare command").command,
            Command::CompareChanges {
                repo: repo.id,
                base: "main".to_owned(),
                head: "feature".to_owned(),
            }
        );
    }

    #[test]
    fn merge_request_changes_start_a_review_and_add_an_agent_session() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        let repo = git_centola_types::RepoInfo {
            id: RepoId(7),
            path: PathBuf::from("/tmp/repo"),
            git_dir: PathBuf::from("/tmp/repo/.git"),
            name: "repo".to_owned(),
        };
        app.state.repo = Some(repo.clone());
        app.workspace.tabs_mut()[0].repo = Some(repo.clone());

        let request_id = RequestId(41);
        app.pending.insert(
            request_id,
            PendingRequest {
                target: Some(PendingTarget::MergeRequestStart { tab: 0, iid: 7 }),
                repo: Some(repo.id),
                kind: CommandKind::GetReviewChanges,
                label: None,
            },
        );
        let changes = sample_changes(7);
        let pending = app.pending.remove(&request_id);
        app.route_review_event(
            &Event::CommandCompleted {
                request_id,
                result: git_centola_types::CommandResult::ReviewChanges {
                    changes: changes.clone(),
                },
            },
            pending,
        );

        assert_eq!(app.state.notice.as_deref(), Some("starting review of #7"));
        assert!(
            !app.workspace.tabs()[0]
                .merge_requests
                .status
                .contains("starting review")
        );

        let envelope = commands.try_recv().expect("start review command");
        assert_eq!(
            envelope.command,
            Command::StartReview {
                repo: repo.id,
                changes: Box::new(changes),
                provider_id: None,
                rule: None,
            }
        );

        let pending = app.pending.remove(&envelope.request_id);
        app.route_review_event(
            &Event::CommandCompleted {
                request_id: envelope.request_id,
                result: git_centola_types::CommandResult::ReviewStarted {
                    job: sample_job("rev-1"),
                },
            },
            pending,
        );
        assert!(app.agent.open);
        assert_eq!(app.agent.sessions.len(), 1);
        assert_eq!(app.agent.sessions[0].repo, repo.id);
        assert_eq!(app.agent.sessions[0].job_id(), Some("rev-1"));
    }

    #[test]
    fn closing_a_running_agent_tab_pauses_its_review() {
        let (mut app, mut commands) = app_with_workspace(Workspace::default());
        let repo = RepoId(7);
        app.agent.add_session(AgentSession::with_job(
            repo,
            sample_changes(7),
            sample_job("rev-1"),
        ));

        app.close_agent_session(0);

        assert_eq!(
            commands.try_recv().expect("pause command").command,
            Command::PauseReview {
                repo,
                job_id: "rev-1".to_owned(),
            }
        );
        assert!(app.agent.sessions.is_empty());
    }

    #[test]
    fn implementation_session_start_sends_start_agent_job() {
        let (mut app, mut commands) = app_with_workspace(Workspace::default());
        let repo = RepoId(7);
        app.agent.add_agent_session(repo, None);
        let key = app.agent.sessions[0].id;

        app.handle_agent_response(
            &egui::Context::default(),
            AgentWindowResponse {
                coding_actions: vec![(
                    key,
                    CodingAgentAction::Start {
                        mode: git_centola_types::AgentTaskMode::Feature,
                        task: "build it".to_owned(),
                    },
                )],
                ..Default::default()
            },
        );

        assert_eq!(
            commands.try_recv().expect("start command").command,
            Command::StartAgentJob {
                repo,
                mode: git_centola_types::AgentTaskMode::Feature,
                task: "build it".to_owned(),
                base_ref: None,
                provider_id: None,
                network_allowed: None,
                mount_git: None,
                test_command: None,
            }
        );
    }

    #[test]
    fn agent_results_route_to_axente_implementation_sessions() {
        let (mut app, _commands) = app_with_workspace(Workspace::default());
        let repo = RepoId(7);
        app.agent.add_agent_session(repo, None);
        let key = app.agent.sessions[0].id;
        let job = sample_agent_job("agent-1", git_centola_types::AgentJobState::Running);

        app.route_review_event(
            &Event::CommandCompleted {
                request_id: RequestId(1),
                result: git_centola_types::CommandResult::AgentStarted { job: job.clone() },
            },
            Some(PendingRequest {
                target: Some(PendingTarget::AgentWindowCoding { key }),
                repo: Some(repo),
                kind: CommandKind::StartAgentJob,
                label: None,
            }),
        );

        let agent = app.agent.sessions[0].agent.as_ref().expect("agent state");
        assert_eq!(agent.selected.as_deref(), Some("agent-1"));
        assert_eq!(agent.jobs, vec![job]);
    }

    #[test]
    fn closing_a_running_implementation_tab_pauses_its_job() {
        let (mut app, mut commands) = app_with_workspace(Workspace::default());
        let repo = RepoId(7);
        app.agent.add_agent_session(repo, None);
        let job = sample_agent_job("agent-1", git_centola_types::AgentJobState::Running);
        if let Some(agent) = app.agent.sessions[0].agent.as_mut() {
            agent.jobs = vec![job];
            agent.selected = Some("agent-1".to_owned());
        }

        app.close_agent_session(0);

        assert_eq!(
            commands.try_recv().expect("pause command").command,
            Command::PauseAgent {
                repo,
                job_id: "agent-1".to_owned(),
            }
        );
        assert!(app.agent.sessions.is_empty());
    }

    #[test]
    fn restoring_sessions_requests_review_and_agent_lists() {
        let (mut app, mut commands) = app_with_workspace(Workspace::default());
        let repo = RepoId(7);

        app.handle_agent_response(
            &egui::Context::default(),
            AgentWindowResponse {
                refresh_sessions: true,
                sessions_repo: Some(repo),
                ..Default::default()
            },
        );

        assert_eq!(
            commands.try_recv().expect("review list command").command,
            Command::ListReviewSessions { repo }
        );
        assert_eq!(
            commands.try_recv().expect("agent list command").command,
            Command::ListAgentSessions { repo }
        );
    }

    #[test]
    fn agent_session_list_fills_the_restore_dialog() {
        let (mut app, _commands) = app_with_workspace(Workspace::default());
        let repo = RepoId(7);
        app.agent.saved_repo = Some(repo);
        let job = sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Done {
                summary: "implemented".to_owned(),
                commits: Vec::new(),
            },
        );

        app.route_review_event(
            &Event::CommandCompleted {
                request_id: RequestId(1),
                result: git_centola_types::CommandResult::AgentSessions {
                    sessions: vec![job.clone()],
                },
            },
            Some(PendingRequest {
                target: Some(PendingTarget::AgentCodingSessions { repo }),
                repo: Some(repo),
                kind: CommandKind::ListAgentSessions,
                label: None,
            }),
        );

        assert_eq!(app.agent.saved_agent_sessions, vec![job]);
    }

    #[test]
    fn restored_agent_sessions_keep_their_order_and_do_not_open_the_window() {
        use git_centola_types as T;

        let mut workspace = Workspace::default();
        let repo = repo("/tmp/repo", 7);
        let index = workspace.open_repo(repo.clone());
        workspace.set_active(index);
        let (mut app, _commands) = app_with_workspace(workspace);

        let view = |id: &str| T::ReviewSessionView {
            session: T::ReviewSession {
                id: id.to_owned(),
                iid: 7,
                title: "Fix the thing".to_owned(),
                state: T::ReviewJobState::Paused,
                updated_at: 1,
                provider_id: None,
                comment_count: 0,
                batch_index: 0,
                batch_total: 1,
                llm_duration_ms: 0,
                forge: T::ForgeKind::GitLab,
                commit: None,
                compare: None,
            },
            changes: sample_changes(7),
            job: sample_job(id),
        };
        let restore_target = |position: usize, active: bool| PendingRequest {
            target: Some(PendingTarget::AgentRestore {
                repo: repo.id,
                position,
                selected_file: 0,
                panel: ReviewPanelTab::Diff,
                show_hidden_comments: false,
                active,
            }),
            repo: Some(repo.id),
            kind: CommandKind::LoadReviewSession,
            label: None,
        };
        app.agent_restore = vec![
            Some(PersistedAgentSession {
                repo_path: repo.path.clone(),
                session_id: "second".to_owned(),
                selected_file: 0,
                panel: ReviewPanelTab::Diff,
                show_hidden_comments: false,
            }),
            Some(PersistedAgentSession {
                repo_path: repo.path.clone(),
                session_id: "first".to_owned(),
                selected_file: 0,
                panel: ReviewPanelTab::Diff,
                show_hidden_comments: false,
            }),
        ];
        app.agent_restore_active = Some(1);

        for (id, position, active) in [("second", 1, false), ("first", 0, true)] {
            app.route_review_event(
                &Event::CommandCompleted {
                    request_id: RequestId(1),
                    result: T::CommandResult::ReviewSessionLoaded { view: view(id) },
                },
                Some(restore_target(position, active)),
            );
        }

        let ids: Vec<_> = app
            .agent
            .sessions
            .iter()
            .map(|session| session.job_id().expect("job id"))
            .collect();
        assert_eq!(ids, ["first", "second"]);
        assert_eq!(
            app.agent
                .active
                .and_then(|index| app.agent.sessions.get(index))
                .and_then(|session| session.job_id()),
            Some("first")
        );
        assert!(!app.agent.open);
        assert_eq!(app.agent.sessions[0].repo_path, PathBuf::from("/tmp/repo"));
    }

    #[test]
    fn branch_row_opens_a_context_menu_on_right_click() {
        use egui_kittest::{Harness, kittest::Queryable};

        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.state.refs = vec![
            ref_info("main", "refs/heads/main", RefKind::Branch),
            ref_info("feature", "refs/heads/feature", RefKind::Branch),
        ];

        let mut harness = Harness::builder()
            .with_size([320.0, 240.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.branches_panel(ui), app);
        harness.run();

        harness.get_by_label("main").click_secondary();
        harness.run();

        assert!(harness.query_by_label("Copy branch name").is_some());
        assert!(harness.query_by_label("Rebase onto this branch").is_some());
        assert!(harness.query_by_label("Interactive rebase…").is_some());
    }

    #[test]
    fn branch_rows_highlight_on_hover() {
        use egui_kittest::{Harness, kittest::Queryable};

        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.state.refs = vec![ref_info("main", "refs/heads/main", RefKind::Branch)];

        let mut harness = Harness::builder()
            .with_size([320.0, 240.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.branches_panel(ui), app);
        harness.run();

        let center = harness.get_by_label("main").rect().center();
        assert!(!has_hover_highlight(&harness, center));
        harness.hover_at(center);
        harness.run();

        assert!(
            has_hover_highlight(&harness, center),
            "hovered branch row did not paint its highlight"
        );
    }

    #[test]
    fn branches_search_filters_rows_by_name() {
        use egui_kittest::{Harness, kittest::Queryable};

        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.state.refs = vec![
            ref_info("main", "refs/heads/main", RefKind::Branch),
            ref_info("feature/login", "refs/heads/feature/login", RefKind::Branch),
            ref_info(
                "origin/main",
                "refs/remotes/origin/main",
                RefKind::RemoteBranch,
            ),
        ];
        app.state.branch_search = "FEATURE".to_owned();

        let mut harness = Harness::builder()
            .with_size([320.0, 240.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.branches_panel(ui), app);
        harness.run();

        assert!(harness.query_by_label("feature/login").is_some());
        assert!(harness.query_by_label("main").is_none());
        assert!(harness.query_by_label("origin/main").is_none());
    }

    #[test]
    fn branches_search_reports_no_matches() {
        use egui_kittest::{Harness, kittest::Queryable};

        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.state.refs = vec![ref_info("main", "refs/heads/main", RefKind::Branch)];
        app.state.branch_search = "missing".to_owned();

        let mut harness = Harness::builder()
            .with_size([320.0, 240.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.branches_panel(ui), app);
        harness.run();

        assert!(harness.query_by_label("main").is_none());
        assert!(
            harness
                .query_by_label("No branches match the search.")
                .is_some()
        );
    }

    #[test]
    fn long_branch_name_keeps_the_context_menu_header_on_one_line() {
        use egui_kittest::{Harness, kittest::Queryable};

        let name = "feature/a-very-long-branch-name-that-must-not-wrap-the-context-menu-header";
        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.state.refs = vec![ref_info(
            name,
            "refs/heads/feature/a-very-long-branch-name-that-must-not-wrap-the-context-menu-header",
            RefKind::Branch,
        )];

        let mut harness = Harness::builder()
            .with_size([800.0, 400.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.branches_panel(ui), app);
        harness.run();

        harness.get_by_label(name).click_secondary();
        harness.run();

        let header_label = format!("Branch {name}");
        let header = harness.get_by_label(&header_label);
        let rect = header.rect();
        assert!(
            rect.height() <= 24.0,
            "header wrapped to {}px",
            rect.height()
        );
        assert!(
            rect.width() <= theme::MENU_WIDTH + 1.0,
            "header widened the menu to {}px",
            rect.width()
        );
    }

    #[test]
    fn tag_row_opens_a_context_menu_on_right_click() {
        use egui_kittest::{Harness, kittest::Queryable};

        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.state.refs = vec![
            ref_info("v1.0", "refs/tags/v1.0", RefKind::Tag),
            ref_info("v2.0", "refs/tags/v2.0", RefKind::Tag),
        ];

        let mut harness = Harness::builder()
            .with_size([320.0, 240.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.tags_panel(ui), app);
        harness.run();

        harness.get_by_label("v1.0").click_secondary();
        harness.run();

        assert!(harness.query_by_label("Copy tag name").is_some());
        assert!(harness.query_by_label("Rebase onto this tag").is_some());
        assert!(harness.query_by_label("Interactive rebase…").is_some());
    }

    #[test]
    fn tag_rows_highlight_on_hover() {
        use egui_kittest::{Harness, kittest::Queryable};

        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.state.refs = vec![ref_info("v1.0", "refs/tags/v1.0", RefKind::Tag)];

        let mut harness = Harness::builder()
            .with_size([320.0, 240.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.tags_panel(ui), app);
        harness.run();

        let center = harness.get_by_label("v1.0").rect().center();
        assert!(!has_hover_highlight(&harness, center));
        harness.hover_at(center);
        harness.run();

        assert!(
            has_hover_highlight(&harness, center),
            "hovered tag row did not paint its highlight"
        );
    }

    #[test]
    fn tags_search_filters_rows_by_name() {
        use egui_kittest::{Harness, kittest::Queryable};

        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.state.refs = vec![
            ref_info("v1.0", "refs/tags/v1.0", RefKind::Tag),
            ref_info("v1.2", "refs/tags/v1.2", RefKind::Tag),
            ref_info("release-2026", "refs/tags/release-2026", RefKind::Tag),
        ];
        app.state.tag_search = "V1".to_owned();

        let mut harness = Harness::builder()
            .with_size([320.0, 240.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.tags_panel(ui), app);
        harness.run();

        assert!(harness.query_by_label("v1.0").is_some());
        assert!(harness.query_by_label("v1.2").is_some());
        assert!(harness.query_by_label("release-2026").is_none());
    }

    #[test]
    fn tags_search_reports_no_matches() {
        use egui_kittest::{Harness, kittest::Queryable};

        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.state.refs = vec![ref_info("v1.0", "refs/tags/v1.0", RefKind::Tag)];
        app.state.tag_search = "missing".to_owned();

        let mut harness = Harness::builder()
            .with_size([320.0, 240.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.tags_panel(ui), app);
        harness.run();

        assert!(harness.query_by_label("v1.0").is_none());
        assert!(
            harness
                .query_by_label("No tags match the search.")
                .is_some()
        );
    }

    #[test]
    fn submodule_row_opens_a_context_menu_on_right_click() {
        use egui_kittest::{Harness, kittest::Queryable};

        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.state.submodules = vec![git_centola_types::SubmoduleInfo {
            path: "vendor/lib".to_owned(),
            id: "0123456789abcdef".to_owned(),
            state: git_centola_types::SubmoduleState::Current,
            describe: None,
        }];

        let mut harness = Harness::builder()
            .with_size([320.0, 240.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.submodules_panel(ui), app);
        harness.run();

        harness.get_by_label("vendor/lib").click_secondary();
        harness.run();

        assert!(harness.query_by_label("Update").is_some());
    }

    #[test]
    fn submodule_context_update_checks_out_the_recorded_commit() {
        use egui_kittest::{Harness, kittest::Queryable};

        let (mut app, mut commands) = app_with_workspace(Workspace::default());
        app.state.repo = Some(repo("/tmp/repo", 7));
        app.state.submodules = vec![git_centola_types::SubmoduleInfo {
            path: "vendor/lib".to_owned(),
            id: "0123456789abcdef".to_owned(),
            state: git_centola_types::SubmoduleState::Modified,
            describe: None,
        }];

        let mut harness = Harness::builder()
            .with_size([320.0, 240.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.submodules_panel(ui), app);
        harness.run();

        harness.get_by_label("vendor/lib").click_secondary();
        harness.run();
        harness.get_by_label("Update").click();
        harness.run();

        assert_eq!(
            commands.try_recv().expect("update command").command,
            Command::UpdateSubmodule {
                repo: RepoId(7),
                path: Some("vendor/lib".to_owned()),
                remote: false,
                init: true,
            }
        );
    }

    #[test]
    fn submodule_update_all_checks_out_recorded_commits() {
        use egui_kittest::{Harness, kittest::Queryable};

        let (mut app, mut commands) = app_with_workspace(Workspace::default());
        app.state.repo = Some(repo("/tmp/repo", 7));
        app.state.submodules = vec![git_centola_types::SubmoduleInfo {
            path: "vendor/lib".to_owned(),
            id: "0123456789abcdef".to_owned(),
            state: git_centola_types::SubmoduleState::Modified,
            describe: None,
        }];

        let mut harness = Harness::builder()
            .with_size([320.0, 240.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.submodules_panel(ui), app);
        harness.run();

        harness.get_by_label("Update all").click();
        harness.run();

        assert_eq!(
            commands.try_recv().expect("update command").command,
            Command::UpdateSubmodule {
                repo: RepoId(7),
                path: None,
                remote: false,
                init: true,
            }
        );
    }

    #[test]
    fn worktree_row_opens_a_context_menu_on_right_click() {
        use egui_kittest::{Harness, kittest::Queryable};

        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.state.worktrees = vec![WorktreeInfo {
            path: PathBuf::from("/tmp/wt"),
            head: Some("0123456789abcdef".to_owned()),
            branch: Some("feature".to_owned()),
            bare: false,
            detached: false,
            locked: None,
            prunable: None,
        }];

        let mut harness = Harness::builder()
            .with_size([600.0, 600.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.worktrees_panel(ui), app);
        harness.run();

        harness.get_by_label("/tmp/wt").click_secondary();
        harness.run();

        assert!(harness.query_by_label("Open").is_some());
        assert!(harness.query_by_label("Copy path").is_some());
        assert!(harness.query_by_label("Remove").is_some());
        assert!(harness.query_by_label("Force remove").is_some());
    }

    #[test]
    fn terminal_panel_uses_the_tab_repository_without_a_worktree_selector() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut workspace = Workspace::default();
        let index = workspace.open_repo(repo("/tmp/wt-one", 1));
        workspace.tabs_mut()[index]
            .terminal_failed
            .insert(PathBuf::from("/tmp/wt-one"));
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.worktrees = vec![WorktreeInfo {
            path: PathBuf::from("/tmp/wt-two"),
            head: Some("0123456789abcdef".to_owned()),
            branch: Some("feature".to_owned()),
            bare: false,
            detached: false,
            locked: None,
            prunable: None,
        }];

        let mut harness = Harness::builder()
            .with_size([600.0, 600.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, app: &mut CentolaApp| app.terminal_panel(ui, index),
                app,
            );
        harness.run();

        assert!(harness.query_by_label("Select worktree").is_none());
        assert!(harness.query_by_label("/tmp/wt-one").is_none());
        assert!(harness.query_by_label("/tmp/wt-two").is_none());
        assert!(
            harness
                .query_by_label("Unable to start a terminal for this repository.")
                .is_some()
        );
    }

    #[test]
    fn closing_the_terminal_releases_its_tab() {
        let mut workspace = Workspace::default();
        let index = workspace.open_repo(repo("/tmp/wt-one", 1));
        workspace.reveal_terminal(index);
        let (mut app, _commands) = app_with_workspace(workspace);

        assert!(app.terminal_open());

        app.close_terminal_at(index);

        assert!(!app.terminal_open());
        assert!(app.workspace.tabs()[index].terminals.is_empty());
        assert!(app.workspace.tabs()[index].active_terminal.is_none());
    }

    #[test]
    fn clicking_the_top_bar_closes_the_terminal() {
        use egui_kittest::Harness;

        let mut workspace = Workspace::default();
        let index = workspace.open_repo(repo("/tmp/wt-one", 1));
        workspace.reveal_terminal(index);
        let (app, _commands) = app_with_workspace(workspace);

        let mut harness = Harness::builder()
            .with_size([800.0, 80.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, state: &mut (CentolaApp, Option<egui::Rect>)| {
                    state.1 = Some(ui.max_rect());
                    state.0.toolbar(ui);
                },
                (app, None),
            );
        harness.run();

        let bar = harness.state().1.expect("toolbar rect");
        let pos = bar.left_top() + egui::vec2(1.0, 1.0);
        harness.hover_at(pos);
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            });
        }
        harness.run();

        assert!(!harness.state().0.terminal_open());
    }

    #[test]
    fn terminal_panel_has_no_tab() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut workspace = Workspace::default();
        let index = workspace.open_repo(repo("/tmp/wt-one", 1));
        workspace.reveal_terminal(index);
        workspace.tabs_mut()[index]
            .terminal_failed
            .insert(PathBuf::from("/tmp/wt-one"));
        let (app, _commands) = app_with_workspace(workspace);

        let mut harness = Harness::builder()
            .with_size([800.0, 600.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.repo_content(ui), app);
        harness.run();

        assert!(harness.query_by_label("💻 Terminal").is_none());
        assert!(
            harness
                .query_by_label("Unable to start a terminal for this repository.")
                .is_some()
        );
        assert!(harness.state().terminal_open());
    }

    fn sidebar_scroll(app: &CentolaApp) -> Option<f32> {
        app.workspace
            .tabs()
            .first()?
            .dock
            .main_surface()
            .iter()
            .find_map(|node| match node {
                egui_dock::Node::Leaf(leaf) if leaf.tabs.contains(&PanelKind::Branches) => {
                    Some(leaf.scroll)
                }
                _ => None,
            })
    }

    fn sidebar_tab_rect(app: &CentolaApp) -> Option<egui::Rect> {
        app.workspace
            .tabs()
            .first()?
            .dock
            .main_surface()
            .iter()
            .find_map(|node| match node {
                egui_dock::Node::Leaf(leaf) if leaf.tabs.contains(&PanelKind::Branches) => {
                    Some(leaf.rect)
                }
                _ => None,
            })
    }

    #[test]
    fn sidebar_arrows_sit_outside_the_tab_area() {
        let leaf = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(300.0, 200.0));
        let (inner, left, right) = sidebar_arrow_rects(leaf, 30.0, 22.0, 23.0, 30.0);

        assert!(left.right() <= inner.left(), "left arrow overlaps the tabs");
        assert!(
            right.left() >= inner.right(),
            "right arrow overlaps the tabs"
        );
        assert!(left.min.x >= leaf.min.x && left.max.x <= leaf.max.x);
        assert!(right.min.x >= leaf.min.x && right.max.x <= leaf.max.x);
    }

    #[test]
    fn repo_tabs_scroll_with_arrows_instead_of_a_scroll_bar() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut workspace = Workspace::default();
        for index in 0..8 {
            workspace.open_path(PathBuf::from(format!(
                "/tmp/repository-with-a-long-name-{index}"
            )));
        }
        let (app, _commands) = app_with_workspace(workspace);
        let mut harness = Harness::builder()
            .with_size([360.0, 400.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.repo_tab_dock(ui), app);
        harness.run();

        harness.get_by_label("Scroll repo tabs right").click();
        harness.run();

        assert!(
            harness
                .state()
                .workspace
                .repo_scroll()
                .is_some_and(|scroll| scroll < 0.0),
            "the repo right arrow did not scroll the repo tabs"
        );
    }

    #[test]
    fn repo_tabs_can_be_dragged_to_reorder() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/one"));
        workspace.open_path(PathBuf::from("/tmp/two"));
        workspace.open_path(PathBuf::from("/tmp/three"));
        let (app, _commands) = app_with_workspace(workspace);
        let mut harness = Harness::builder()
            .with_size([700.0, 400.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.repo_tab_dock(ui), app);
        harness.run();

        let start = harness.get_by_label_contains("one").rect().center();
        let third = harness.get_by_label_contains("three").rect();
        let end = egui::pos2(third.right() - 2.0, third.center().y);
        harness.hover_at(start);
        harness.step();
        harness.drag_at(start);
        harness.step();
        harness.hover_at(start + egui::vec2(20.0, 0.0));
        harness.step();
        harness.hover_at(end);
        harness.step();
        harness.drop_at(end);
        harness.run();

        let state = harness.state();
        let titles: Vec<&str> = state
            .workspace
            .repo_order()
            .into_iter()
            .filter_map(|key| state.workspace.title_of_key(key))
            .collect();
        assert_eq!(titles, ["two", "three", "one"]);
    }

    #[test]
    fn sidebar_tabs_scroll_with_arrows_instead_of_a_scroll_bar() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut workspace = Workspace::default();
        workspace.open_repo(repo("/tmp/wt-one", 1));
        let (app, _commands) = app_with_workspace(workspace);
        let mut harness = Harness::builder()
            .with_size([900.0, 600.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.repo_content(ui), app);
        harness.run();

        harness.get_by_label("Scroll sidebar tabs right").click();
        harness.run();

        assert!(
            sidebar_scroll(harness.state()).is_some_and(|scroll| scroll < 0.0),
            "the sidebar right arrow did not scroll the panel tabs"
        );

        let leaf = sidebar_tab_rect(harness.state()).expect("sidebar tab bar");
        let gutter = crate::workspace::SIDEBAR_TAB_GUTTER as f32;
        let left = harness.get_by_label("Scroll sidebar tabs left").rect();
        let right = harness.get_by_label("Scroll sidebar tabs right").rect();
        assert!(
            left.right() <= leaf.min.x + gutter,
            "left arrow covers a tab: {left:?}"
        );
        assert!(
            right.left() >= leaf.max.x - gutter,
            "right arrow covers a tab: {right:?}"
        );
    }

    fn ref_info(name: &str, full_name: &str, kind: RefKind) -> git_centola_types::RefInfo {
        git_centola_types::RefInfo {
            name: name.to_owned(),
            full_name: full_name.to_owned(),
            target: "0123456789abcdef".to_owned(),
            kind,
        }
    }

    fn has_hover_highlight(
        harness: &egui_kittest::Harness<'_, CentolaApp>,
        pos: egui::Pos2,
    ) -> bool {
        let fill = harness
            .ctx
            .style_of(harness.ctx.theme())
            .visuals
            .widgets
            .hovered
            .weak_bg_fill;
        harness.output().shapes.iter().any(|clipped| {
            matches!(
                &clipped.shape,
                egui::Shape::Rect(rect) if rect.fill == fill && rect.rect.contains(pos)
            )
        })
    }

    #[test]
    fn commit_file_numbers_use_green_and_red() {
        let job = change_count_job(
            "src/main.rs",
            ChangeCounts {
                additions: 3,
                deletions: 1,
                binary: false,
            },
            crate::widgets::diff::ChangeCountWidths {
                additions: 1,
                numbers: 5,
            },
            &egui::FontId::monospace(12.0),
            egui::Color32::WHITE,
            egui::Color32::GREEN,
            egui::Color32::RED,
        );
        let added = egui::Color32::GREEN;
        let deleted = egui::Color32::RED;
        let sections: Vec<(&str, egui::Color32)> = job
            .sections
            .iter()
            .map(|section| {
                (
                    &job.text[section.byte_range.start.0..section.byte_range.end.0],
                    section.format.color,
                )
            })
            .collect();
        assert_eq!(sections[0], ("+3", added));
        assert_eq!(sections[2], ("-1", deleted));
    }
    #[test]
    fn refresh_bursts_are_coalesced() {
        let (mut app, mut commands) = app_with_workspace(Workspace::default());
        app.state.repo = Some(git_centola_types::RepoInfo {
            id: RepoId(1),
            path: std::path::PathBuf::from("/tmp/repo"),
            git_dir: std::path::PathBuf::from("/tmp/repo/.git"),
            name: "repo".to_owned(),
        });

        app.refresh();
        let mut sent = 0;
        while commands.try_recv().is_ok() {
            sent += 1;
        }
        assert_eq!(sent, 10, "initial refresh sends one batch");

        app.refresh();
        assert!(
            commands.try_recv().is_err(),
            "a refresh inside the debounce window must be coalesced"
        );
        assert!(app.refresh_pending);
    }

    #[test]
    fn manual_refresh_fetches_all_remote_branches() {
        let (mut app, mut commands) = app_with_workspace(Workspace::default());
        let repo = git_centola_types::RepoInfo {
            id: RepoId(1),
            path: std::path::PathBuf::from("/tmp/repo"),
            git_dir: std::path::PathBuf::from("/tmp/repo/.git"),
            name: "repo".to_owned(),
        };
        app.state.repo = Some(repo.clone());

        app.fetch_and_refresh();

        let mut fetched = false;
        while let Ok(request) = commands.try_recv() {
            if let Command::Fetch { repo: fetched_repo } = request.command
                && fetched_repo == repo.id
            {
                fetched = true;
            }
        }
        assert!(fetched, "manual refresh fetches every remote");
    }

    #[test]
    fn checkout_action_reports_in_flight_feedback() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));

        app.handle_graph_action(
            GraphAction::Checkout("feature/login".to_owned()),
            &egui::Context::default(),
        );

        assert_eq!(
            app.in_flight_action().as_deref(),
            Some("checking out feature/login")
        );
        assert!(matches!(
            commands.try_recv().expect("checkout command").command,
            Command::CheckoutBranch { name, .. } if name == "feature/login"
        ));

        let request_id = *app.pending.keys().next().expect("pending checkout");
        app.event_tx
            .try_send(Event::CommandCompleted {
                request_id,
                result: git_centola_types::CommandResult::BranchCheckedOut {
                    branch: "feature/login".to_owned(),
                    auto_stashed: false,
                    reapply_warning: None,
                },
            })
            .expect("queue checkout completion");
        app.drain_events(0.0);

        assert!(app.in_flight_action().is_none());
    }

    #[test]
    fn non_interactive_rebase_action_sends_the_rebase_command() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));

        app.handle_graph_action(
            GraphAction::RebaseNonInteractive("origin/main".to_owned()),
            &egui::Context::default(),
        );

        assert_eq!(
            app.in_flight_action().as_deref(),
            Some("rebasing onto origin/main")
        );
        assert!(matches!(
            commands.try_recv().expect("rebase command").command,
            Command::Rebase { upstream, .. } if upstream == "origin/main"
        ));
    }

    #[test]
    fn interactive_rebase_action_opens_the_plan_dialog() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));

        app.handle_graph_action(
            GraphAction::RebaseInteractive("origin/main".to_owned()),
            &egui::Context::default(),
        );

        assert!(app.dialogs.rebase.open);
        assert_eq!(app.dialogs.rebase.onto, "origin/main");
        assert!(
            commands.try_recv().is_err(),
            "the plan is only requested from the dialog"
        );
    }

    #[test]
    fn background_commands_do_not_report_in_flight_feedback() {
        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.state.repo = Some(repo("/tmp/repo", 7));

        app.send_refresh_commands();

        assert!(app.in_flight_action().is_none());
    }

    #[test]
    fn background_workspace_opens_do_not_report_in_flight_feedback() {
        let (mut app, _commands) = app_with_workspace(Workspace::default());

        app.send_with(
            Command::OpenRepo {
                path: PathBuf::from("/tmp/repo"),
            },
            Some(PendingTarget::WorkspaceRepo),
        );

        assert!(app.in_flight_action().is_none());
    }

    fn reject_push(app: &mut CentolaApp, force_with_lease: bool) {
        let request_id = RequestId(7);
        app.pending.insert(
            request_id,
            PendingRequest {
                target: Some(PendingTarget::Push {
                    remote: "origin".to_owned(),
                    branch: "main".to_owned(),
                    force_with_lease,
                }),
                repo: app.state.repo.as_ref().map(|repo| repo.id),
                kind: CommandKind::Push,
                label: None,
            },
        );
        app.event_tx
            .try_send(Event::CommandFailed {
                request_id,
                command: CommandKind::Push,
                error: git_centola_types::ErrorPayload::new(
                    "push_rejected",
                    "the remote rejected the push because it has commits you do not have",
                    " ! [rejected]        main -> main (non-fast-forward)",
                ),
            })
            .expect("queue rejected push");
        app.drain_events(0.0);
    }

    #[test]
    fn the_toolbar_push_offers_a_force_push_after_rejection() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        let info = repo("/tmp/repo", 7);
        app.state.repo = Some(info.clone());

        app.push_branch(info.id, "origin".to_owned(), "main".to_owned(), false);
        let request_id = commands.try_recv().expect("push command").request_id;

        app.event_tx
            .try_send(Event::CommandFailed {
                request_id,
                command: CommandKind::Push,
                error: git_centola_types::ErrorPayload::new(
                    "push_rejected",
                    "the remote rejected the push because it has commits you do not have",
                    " ! [rejected]        main -> main (non-fast-forward)",
                ),
            })
            .expect("queue rejected push");
        app.drain_events(0.0);

        assert!(app.dialogs.confirm.open);
        assert_eq!(
            app.dialogs.confirm.intent,
            Some(ConfirmIntent::ForcePush {
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
            })
        );
    }

    #[test]
    fn a_rejected_push_offers_a_force_push_with_lease() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));

        reject_push(&mut app, false);

        assert!(app.dialogs.confirm.open);
        assert_eq!(app.dialogs.confirm.title, "Push rejected");
        assert_eq!(
            app.dialogs.confirm.intent,
            Some(ConfirmIntent::ForcePush {
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
            })
        );
        assert!(app.state.error.is_none());
    }

    #[test]
    fn a_rejected_force_push_does_not_offer_another_force_push() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));

        reject_push(&mut app, true);

        assert!(!app.dialogs.confirm.open);
        assert!(app.state.error.is_some());
    }

    #[test]
    fn errors_are_queued_as_toasts_and_stay_out_of_the_status_bar() {
        use egui_kittest::{Harness, kittest::Queryable};

        let (mut app, _commands) = app_with_workspace(Workspace::default());
        app.event_tx
            .try_send(Event::CommandFailed {
                request_id: RequestId(1),
                command: CommandKind::Status,
                error: git_centola_types::ErrorPayload::new(
                    "failed",
                    "fatal: repository not found",
                    "",
                ),
            })
            .expect("queue failure");
        app.drain_events(0.0);

        let mut harness = Harness::builder()
            .with_size([800.0, 200.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.status_bar(ui), app);
        harness.run();

        assert_eq!(harness.state().toasts.len(), 1);
        assert!(
            harness
                .query_by_label("fatal: repository not found")
                .is_none()
        );
    }

    #[test]
    fn confirming_a_rejected_push_sends_a_force_push_with_lease() {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, mut commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));

        app.handle_dialog_actions(
            &egui::Context::default(),
            vec![DialogAction::Confirm(ConfirmIntent::ForcePush {
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
            })],
        );

        assert_eq!(
            commands.try_recv().expect("force push command").command,
            Command::Push {
                repo: RepoId(7),
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
                set_upstream: false,
                force_with_lease: true,
            }
        );
    }
}

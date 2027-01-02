pub mod about;
pub mod approve;
pub mod cherry_pick;
pub mod code;
pub mod commit;
pub mod commit_file;
pub mod commit_message;
pub mod compare;
pub mod confirm;
pub mod conflict;
pub mod diff;
pub mod name;
pub mod prompt;
pub mod rebase;
pub mod remote;
pub mod reset;
pub mod review_log;
pub mod review_step;
pub mod sandbox_rebuild;
pub mod settings;
pub mod skill_download;
pub mod skill_editor;
pub mod stash;
pub mod submodule_log;
pub mod sync;
pub mod worktree;

use std::path::PathBuf;

use git_centola_types::{
    ConflictResolution, Event, ForgeKind, RebaseTodoItem, ResetMode, ReviewJobState, SettingsPatch,
};

pub use about::AboutDialog;
pub use approve::ApproveDialog;
pub use cherry_pick::CherryPickDialog;
pub use code::CodeDialog;
pub use commit::CommitDialog;
pub use commit_file::CommitFileDialog;
pub use commit_message::CommitMessageDialog;
pub use compare::CompareDialog;
pub use confirm::{ConfirmDialog, ConfirmIntent};
pub use conflict::ConflictDialog;
pub use diff::DiffDialog;
pub use name::{NameDialog, NameMode};
pub use prompt::{PromptDialog, PromptIntent};
pub use rebase::RebaseDialog;
pub use remote::RemoteDialog;
pub use reset::ResetDialog;
pub use review_log::ReviewLogDialog;
pub use sandbox_rebuild::SandboxRebuildDialog;
pub use settings::SettingsDialog;
pub use skill_download::SkillDownloadDialog;
pub use skill_editor::SkillEditorDialog;
pub use stash::StashDialog;
pub use submodule_log::SubmoduleLogDialog;
pub use sync::SyncDialog;
pub use worktree::WorktreeDialog;

/// A user intent produced by a dialog. The app turns each into typed commands.
#[derive(Debug, Clone)]
pub enum DialogAction {
    Commit {
        message: String,
        paths: Vec<String>,
    },
    GenerateCommitMessage {
        paths: Vec<String>,
    },
    EditCommitMessage {
        id: String,
        message: String,
    },
    EditCommitFile {
        id: String,
        path: String,
        content: String,
    },
    OpenWorktreeFile {
        path: String,
    },
    LoadRebasePlan {
        onto: String,
    },
    ExecuteRebase {
        onto: String,
        items: Vec<RebaseTodoItem>,
    },
    Reset {
        target: String,
        mode: ResetMode,
    },
    RevertPaths {
        paths: Vec<String>,
    },
    AddToGitignore {
        paths: Vec<String>,
    },
    Stash {
        message: String,
        include_untracked: bool,
    },
    AddWorktree {
        path: PathBuf,
        branch: String,
        start_point: Option<String>,
    },
    AddRemote {
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    },
    UpdateRemote {
        name: String,
        new_name: String,
        fetch_url: String,
        push_url: Option<String>,
    },
    CreateBranch {
        name: String,
        start_point: Option<String>,
    },
    CreateTag {
        name: String,
        target: Option<String>,
    },
    CherryPick {
        id: String,
        mainline: Option<u32>,
        record: bool,
    },
    UpdateSettings {
        patch: Box<SettingsPatch>,
    },
    /// Generate a fresh coder web access token and save it.
    RegenerateWebToken,
    OpenSkillEditor {
        id: Option<String>,
    },
    SaveSkill {
        id: Option<String>,
        name: String,
        description: String,
        body: String,
    },
    DeleteSkill {
        id: String,
    },
    DeleteSkills {
        ids: Vec<String>,
    },
    SetSkillEnabled {
        id: String,
        enabled: bool,
    },
    SetSkillsEnabled {
        ids: Vec<String>,
        enabled: bool,
    },
    InstallSkillRepository {
        repo: String,
    },
    RebuildSandboxImage {
        clean: bool,
    },
    LoadAiModels {
        provider_id: Option<String>,
    },
    TestAi {
        provider_id: Option<String>,
    },
    TestForge {
        forge: ForgeKind,
    },
    LoadContents {
        hash: Option<String>,
        path: String,
        old_path: Option<String>,
    },
    ResolveConflict {
        path: String,
        content: String,
    },
    ResolveSide {
        path: String,
        side: ConflictResolution,
    },
    /// Start a coder session on the repository's own checkout to resolve every
    /// conflicted file and continue the in-progress operation.
    FixConflictsWithAi,
    SubmoduleLog {
        path: String,
    },
    ReviewLog {
        job_id: String,
        index: usize,
    },
    ReviewTrace {
        job_id: String,
        index: u32,
    },
    AgentTrace {
        job_id: String,
        index: u32,
    },
    AuditTrace {
        job_id: String,
        index: u32,
    },
    ExportReviewLog {
        job_id: String,
        suggested_name: String,
    },
    AuditLog {
        job_id: String,
        index: usize,
    },
    ExportAgentLog {
        job_id: String,
        suggested_name: String,
    },
    ExportAuditLog {
        job_id: String,
        suggested_name: String,
    },
    ResumeReviewAtStep {
        job_id: String,
        index: usize,
    },
    ResumeAuditAtStep {
        job_id: String,
        index: usize,
    },
    CheckoutReview {
        iid: u64,
        kind: Option<git_centola_types::ForgeKind>,
        branch: String,
    },
    ApproveReview {
        iid: u64,
        forge: Option<git_centola_types::ForgeKind>,
    },
    StartCompareReview {
        base: String,
        head: String,
    },
    StartCompareAudit {
        base: String,
        head: String,
    },
    Confirm(ConfirmIntent),
    Prompt {
        intent: PromptIntent,
        value: String,
    },
    SetTheme(git_centola_backend::Theme),
    OpenUrl(String),
    CloseAll,
}

/// Inner padding shared by every modal dialog.
pub const DIALOG_MARGIN: i8 = 20;

/// Shows a modal with the shared dialog padding and text rhythm.
///
/// [`egui::Modal`] defaults to the popup frame, whose margin is tuned for menus.
/// Dialogs need roomier padding and line spacing so forms and prose do not feel
/// cramped.
pub fn show_modal<T>(
    ctx: &egui::Context,
    id: egui::Id,
    content: impl FnOnce(&mut egui::Ui) -> T,
) -> egui::ModalResponse<T> {
    let palette = crate::theme::palette(
        crate::theme::active_theme(ctx),
        ctx.global_style().visuals.dark_mode,
    );
    let frame = egui::Frame::popup(&ctx.style_of(ctx.theme()))
        .fill(palette.overlay)
        .stroke(egui::Stroke::new(1.0, palette.border_strong))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(DIALOG_MARGIN));
    egui::Modal::new(id).frame(frame).show(ctx, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
        ui.spacing_mut().button_padding = egui::vec2(12.0, 6.0);
        ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(30.0);
        ui.spacing_mut().extra_text_line_spacing = 2.0;
        content(ui)
    })
}

/// Focuses a dialog's primary text field the first time it is shown after the
/// dialog opens.
pub fn focus_on_open(response: &egui::Response, pending: &mut bool) {
    if std::mem::take(pending) {
        response.request_focus();
    }
}

/// Byte-safe truncation for hashes and refs.
pub fn short(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

pub fn header(ui: &mut egui::Ui, title: &str, subtitle: &str) -> bool {
    header_in(ui, title, subtitle, f32::from(DIALOG_MARGIN))
}

/// Like [`header`], but renders the subtitle at body size and color, so it
/// matches the body rows below it (as in the model log).
pub fn header_body(ui: &mut egui::Ui, title: &str, subtitle: &str) -> bool {
    header_styled(ui, title, subtitle, f32::from(DIALOG_MARGIN), true).close
}

/// Like [`header`], for dialogs whose frame uses a different inner margin.
pub fn header_in(ui: &mut egui::Ui, title: &str, subtitle: &str, margin: f32) -> bool {
    header_styled(ui, title, subtitle, margin, false).close
}

/// Like [`header_in`], but also reports the title-bar rectangle so resizable
/// dialogs can react to double clicks on it (to maximize or restore).
pub fn header_in_rect(ui: &mut egui::Ui, title: &str, subtitle: &str, margin: f32) -> DialogHeader {
    header_styled(ui, title, subtitle, margin, false)
}

/// A dialog header: whether the close button was clicked, plus the rectangle
/// covering the title bar (everything in the header row except the close
/// button).
#[derive(Debug, Clone, Copy)]
pub struct DialogHeader {
    pub close: bool,
    pub title_rect: egui::Rect,
}

fn header_styled(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: &str,
    margin: f32,
    body_subtitle: bool,
) -> DialogHeader {
    let mut close = false;
    let mut close_rect = None;
    let response = ui
        .horizontal(|ui| {
            header_title_styled(ui, title, subtitle, body_subtitle);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                let (clicked, rect) = close_button_in_rect(ui, margin);
                close = clicked;
                close_rect = Some(rect);
            });
        })
        .response;
    ui.add_space(10.0);
    let mut title_rect = egui::Rect::from_min_max(
        egui::pos2(ui.max_rect().left(), response.rect.top()),
        egui::pos2(ui.max_rect().right(), response.rect.bottom()),
    );
    if let Some(close_rect) = close_rect {
        title_rect.max.x = title_rect.max.x.min(close_rect.left());
    }
    DialogHeader { close, title_rect }
}

/// Paints the dialog close button in the top-right corner, reaching into the
/// frame margin so it sits against the dialog edge rather than the content pad.
pub fn close_button(ui: &mut egui::Ui) -> bool {
    close_button_in(ui, f32::from(DIALOG_MARGIN))
}

fn close_button_in(ui: &mut egui::Ui, margin: f32) -> bool {
    close_button_in_rect(ui, margin).0
}

fn close_button_in_rect(ui: &mut egui::Ui, _margin: f32) -> (bool, egui::Rect) {
    let response = crate::icons::button(ui, crate::icons::Icon::Close, "Close dialog", true);
    (response.clicked(), response.rect)
}

/// Remembers whether a resizable dialog is maximized and handles double clicks
/// on its title bar.
#[derive(Debug, Default)]
pub struct DialogMaximize {
    maximized: bool,
    title_rect: Option<egui::Rect>,
    last_rect: Option<egui::Rect>,
    force_rect: Option<egui::Rect>,
    restore_rect: Option<egui::Rect>,
}

impl DialogMaximize {
    pub fn is_maximized(&self) -> bool {
        self.maximized
    }

    /// Toggles maximize when the primary button is double clicked inside the
    /// title bar recorded on the previous frame.
    pub fn toggle_on_title_double_click(&mut self, ctx: &egui::Context) {
        let (double_clicked, pointer) = ctx.input(|input| {
            (
                input
                    .pointer
                    .button_double_clicked(egui::PointerButton::Primary),
                input.pointer.interact_pos(),
            )
        });
        if !double_clicked {
            return;
        }
        let (Some(pointer), Some(title_rect)) = (pointer, self.title_rect) else {
            return;
        };
        if !title_rect.contains(pointer) {
            return;
        }
        if self.maximized {
            self.maximized = false;
            self.force_rect = self.restore_rect.take();
        } else {
            self.maximized = true;
            self.restore_rect = self.last_rect;
            self.force_rect = Some(ctx.content_rect());
        }
    }

    /// The rect the window must adopt this frame, if the state just changed.
    pub fn take_force_rect(&mut self) -> Option<egui::Rect> {
        self.force_rect.take()
    }

    /// Records the title-bar rectangle drawn this frame.
    pub fn set_title_rect(&mut self, rect: egui::Rect) {
        self.title_rect = Some(rect);
    }

    /// Records the window rectangle observed this frame.
    pub fn observe_rect(&mut self, rect: egui::Rect) {
        self.last_rect = Some(rect);
    }
}

/// Layout state for the shared resizable-dialog window shell.
pub(super) struct ModalMeta {
    pub maximized: bool,
    suppress_outside_click: bool,
    rect_just_changed: bool,
}

/// Prepares the backdrop and managed window used by the resizable diff dialogs:
/// shared sizing, maximize state, and first-frame outside-click suppression.
#[allow(clippy::too_many_arguments)]
pub(super) fn begin_modal_window(
    ctx: &egui::Context,
    id: &'static str,
    area_id: egui::Id,
    default_size: egui::Vec2,
    min_size: egui::Vec2,
    movable: bool,
    maximize: &mut DialogMaximize,
    just_opened: &mut bool,
    opened_frame: &mut Option<u64>,
) -> (egui::Window<'static>, ModalMeta) {
    let frame = ctx.cumulative_frame_nr();
    if *just_opened {
        *just_opened = false;
        *opened_frame = Some(frame);
    }
    let suppress_outside_click = *opened_frame == Some(frame);
    let backdrop = area_id.with("backdrop");
    egui::Modal::new(backdrop)
        .area(egui::Modal::default_area(backdrop).order(egui::Order::Middle))
        .frame(egui::Frame::NONE)
        .show(ctx, |_| {});
    let content = ctx.content_rect();
    let available = content.size() * 0.9;
    let default_size = egui::vec2(default_size.x.min(available.x), available.y).max(min_size);
    maximize.toggle_on_title_double_click(ctx);
    let force_rect = maximize.take_force_rect();
    let rect_just_changed = force_rect.is_some();
    let maximized = maximize.is_maximized();
    let mut window = egui::Window::new(id)
        .id(area_id)
        .title_bar(false)
        .collapsible(false)
        .movable(movable && !maximized)
        .resizable(!maximized)
        .order(egui::Order::Foreground)
        .default_pos(content.center() - default_size * 0.5)
        .default_size(default_size)
        .min_size(min_size);
    if let Some(rect) = force_rect {
        window = window.fixed_rect(rect).constrain(false);
    }
    (
        window,
        ModalMeta {
            maximized,
            suppress_outside_click,
            rect_just_changed,
        },
    )
}

/// Observes the window rect and reports whether close, outside click, or Escape
/// ended the modal this frame.
pub(super) fn finish_modal_window(
    ctx: &egui::Context,
    meta: &ModalMeta,
    maximize: &mut DialogMaximize,
    window_rect: Option<egui::Rect>,
    close: bool,
) -> bool {
    if let Some(rect) = window_rect {
        maximize.observe_rect(rect);
    }
    let resize_margin = ctx.global_style().visuals.resize_corner_size;
    let clicked_outside = !meta.suppress_outside_click
        && !meta.rect_just_changed
        && window_rect.is_some_and(|window_rect| {
            let rect = window_rect.expand(resize_margin);
            ctx.input(|input| input.pointer.any_click())
                && ctx
                    .input(|input| input.pointer.interact_pos())
                    .is_some_and(|pos| !rect.contains(pos))
        });
    let escape = !egui::Popup::is_any_open(ctx)
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    close || clicked_outside || escape
}

fn header_title_styled(ui: &mut egui::Ui, title: &str, subtitle: &str, body_subtitle: bool) {
    let palette = crate::theme::active_palette(ui);
    ui.vertical(|ui| {
        ui.label(
            egui::RichText::new(title)
                .font(egui::FontId::new(18.0, crate::theme::semibold_family()))
                .color(palette.text),
        );
        if !subtitle.is_empty() {
            let subtitle = egui::RichText::new(subtitle);
            let subtitle = if body_subtitle {
                subtitle.color(palette.text)
            } else {
                subtitle
                    .font(egui::FontId::proportional(12.5))
                    .color(palette.text_muted)
            };
            ui.label(subtitle);
        }
    });
}

pub(super) fn tokens_per_second(tokens: u64, duration_ms: u64) -> Option<f64> {
    if tokens == 0 || duration_ms == 0 {
        return None;
    }
    Some(tokens as f64 / (duration_ms as f64 / 1000.0))
}

/// Draws one footer row with an optional status message pinned to the left and
/// the buttons added by `add_buttons` pinned to the right.
///
/// Every dialog that shows a status line uses this so the status always sits at
/// the bottom, to the left of the action buttons. Callers add their own
/// spacing around the row.
pub fn footer_bar(ui: &mut egui::Ui, status: &str, add_buttons: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            add_buttons(ui);
            if !status.is_empty() {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(status).weak()).truncate());
                });
            }
        });
    });
}

pub fn footer(ui: &mut egui::Ui, cancel: &str, confirm: &str, enabled: bool) -> Option<bool> {
    footer_variant(ui, cancel, confirm, enabled, false)
}

pub fn footer_status(
    ui: &mut egui::Ui,
    status: &str,
    cancel: &str,
    confirm: &str,
    enabled: bool,
) -> Option<bool> {
    footer_status_variant(ui, status, cancel, confirm, enabled, false)
}

pub fn footer_danger(
    ui: &mut egui::Ui,
    cancel: &str,
    confirm: &str,
    enabled: bool,
) -> Option<bool> {
    footer_variant(ui, cancel, confirm, enabled, true)
}

fn footer_variant(
    ui: &mut egui::Ui,
    cancel: &str,
    confirm: &str,
    enabled: bool,
    danger: bool,
) -> Option<bool> {
    footer_status_variant(ui, "", cancel, confirm, enabled, danger)
}

fn footer_status_variant(
    ui: &mut egui::Ui,
    status: &str,
    cancel: &str,
    confirm: &str,
    enabled: bool,
    danger: bool,
) -> Option<bool> {
    use crate::widgets::controls;

    let mut outcome = None;
    ui.add_space(8.0);
    footer_bar(ui, status, |ui| {
        let confirmed = ui
            .add_enabled_ui(enabled, |ui| {
                if danger {
                    controls::danger_button(ui, confirm)
                } else {
                    controls::primary_button(ui, confirm)
                }
            })
            .inner
            .clicked();
        if confirmed {
            outcome = Some(true);
        }
        if controls::secondary_button(ui, cancel).clicked() {
            outcome = Some(false);
        }
    });
    outcome
}

#[derive(Default)]
pub struct Dialogs {
    pub commit: CommitDialog,
    pub commit_message: CommitMessageDialog,
    pub commit_file: CommitFileDialog,
    pub rebase: RebaseDialog,
    pub reset: ResetDialog,
    pub stash: StashDialog,
    pub worktree: WorktreeDialog,
    pub remote: RemoteDialog,
    pub name: NameDialog,
    pub cherry_pick: CherryPickDialog,
    pub sync: SyncDialog,
    pub confirm: ConfirmDialog,
    pub about: AboutDialog,
    pub approve: ApproveDialog,
    pub settings: SettingsDialog,
    pub diff: DiffDialog,
    pub compare: CompareDialog,
    pub code: CodeDialog,
    pub conflict: ConflictDialog,
    pub submodule_log: SubmoduleLogDialog,
    pub review_log: ReviewLogDialog,
    pub sandbox_rebuild: SandboxRebuildDialog,
    pub skill_download: SkillDownloadDialog,
    pub skill_editor: SkillEditorDialog,
    pub prompt: PromptDialog,
}

impl Dialogs {
    /// Whether any dialog is currently being shown, so the main window can
    /// drop its outline behind the modal backdrop.
    pub fn any_open(&self) -> bool {
        self.commit.open
            || self.commit_message.open
            || self.commit_file.open
            || self.rebase.open
            || self.reset.open
            || self.stash.open
            || self.worktree.open
            || self.remote.open
            || self.name.open
            || self.cherry_pick.open
            || self.sync.open
            || self.confirm.open
            || self.approve.open
            || self.diff.open
            || self.compare.open
            || self.code.open
            || self.conflict.open
            || self.submodule_log.open
            || self.review_log.open
            || self.sandbox_rebuild.open
            || self.skill_download.open
            || self.skill_editor.open
            || self.prompt.open
    }

    /// Feed backend results into the dialogs that consume them.
    pub fn handle_event(&mut self, event: &Event) {
        match event {
            Event::Progress {
                operation, message, ..
            } if operation == "rebuild sandboxes" => {
                self.sandbox_rebuild.progress(message.clone());
                return;
            }
            Event::Log { message, .. } if self.sandbox_rebuild.accepts_log() => {
                self.sandbox_rebuild.log(message.clone());
                return;
            }
            _ => {}
        }
        if let Event::CommandFailed { command, error, .. } = event {
            if *command == git_centola_types::CommandKind::ReviewLog {
                self.review_log
                    .fail(format!("Could not load model input: {}", error.message));
            } else if *command == git_centola_types::CommandKind::ExportReviewLog {
                self.review_log
                    .fail_export(format!("Could not save model log: {}", error.message));
            } else if matches!(
                *command,
                git_centola_types::CommandKind::AgentTrace
                    | git_centola_types::CommandKind::ReviewTrace
                    | git_centola_types::CommandKind::AuditTrace
            ) {
                self.review_log
                    .fail(format!("Could not load tool call: {}", error.message));
            } else if *command == git_centola_types::CommandKind::AuditLog {
                self.review_log
                    .fail(format!("Could not load model input: {}", error.message));
            } else if matches!(
                *command,
                git_centola_types::CommandKind::ExportAgentLog
                    | git_centola_types::CommandKind::ExportAuditLog
            ) {
                self.review_log
                    .fail_export(format!("Could not save model log: {}", error.message));
            } else if matches!(
                *command,
                git_centola_types::CommandKind::ReadCommitMessage
                    | git_centola_types::CommandKind::CheckCommitMessageEdit
            ) {
                self.commit_message.fail(error.message.clone());
            } else if *command == git_centola_types::CommandKind::ReadCommitFileEdit {
                self.commit_file.fail(error.message.clone());
            } else if *command == git_centola_types::CommandKind::RevertPaths {
                self.commit.fail(error.message.clone());
            } else if *command == git_centola_types::CommandKind::RebuildSandboxImage {
                self.settings.fail_sandbox_rebuild(error.message.clone());
                self.sandbox_rebuild.fail(error.message.clone());
            }
            return;
        }
        let Event::CommandCompleted { result, .. } = event else {
            return;
        };
        use git_centola_types::CommandResult as R;
        match result {
            R::Status { status } => {
                if self.commit.open {
                    self.commit.sync_files(status.files.clone());
                }
            }
            R::PathsReverted { .. } => self.commit.reverted(),
            R::ConflictSides { sides } => self.conflict.load(sides.clone()),
            R::RebasePlan { plan } => self.rebase.load_plan(plan.clone()),
            R::CommitMessageRead { id, message } => {
                self.commit_message.load(id.clone(), message.clone())
            }
            R::CommitMessageEditChecked {
                id,
                blocker,
                warning,
            } => self
                .commit_message
                .check(id.clone(), blocker.clone(), warning.clone()),
            R::CommitFileEditLoaded {
                id,
                path,
                content,
                blocker,
                warning,
            } => self.commit_file.load(
                id.clone(),
                path.clone(),
                content.clone(),
                blocker.clone(),
                warning.clone(),
            ),
            R::FileContents { contents } => self.code.load(contents.clone()),
            R::FileContent { path, content } => {
                self.code.load_working(path.clone(), content.clone())
            }
            R::Diff { path, patch } => self.diff.load(path.clone(), patch.clone()),
            R::WorktreeDiff { path, patch } => {
                self.commit.load_diff(path.clone(), patch.clone());
                self.diff.load(path.clone(), patch.clone());
            }
            R::SettingsLoaded { settings } | R::SettingsUpdated { settings } => {
                self.settings.load(settings.clone())
            }
            R::SandboxImageRebuilt { image } => {
                self.settings.set_sandbox_rebuilt(image.clone());
                self.sandbox_rebuild.finish(image.clone());
            }
            R::AiModels { models } => self.settings.set_models(models.clone()),
            R::AiTested { reply } => self.settings.set_status(reply.clone()),
            R::CommitMessage { message } => self.commit.set_message(message.clone()),
            R::SubmoduleLog { path, commits } => {
                self.submodule_log.load(path.clone(), commits.clone())
            }
            R::ForgeResolved { forge } => self.settings.set_forge(forge.clone()),
            R::ForgeTested { username } => self.settings.set_forge_tested(username.clone()),
            R::ReviewLog { prompt } | R::AuditLog { prompt } => {
                self.review_log.load(prompt.clone())
            }
            R::AgentTrace { job_id, trace } => self.review_log.load_trace(job_id, trace.clone()),
            R::ReviewTrace { job_id, trace } | R::AuditTrace { job_id, trace } => {
                self.review_log.load_trace(job_id, trace.clone())
            }
            R::ReviewLogExported { path, bytes }
            | R::AgentLogExported { path, bytes }
            | R::AuditLogExported { path, bytes } => {
                self.review_log.exported(path, *bytes);
            }
            R::SkillRepositories { repositories } => {
                self.skill_download.set_repositories(repositories.clone());
            }
            R::ReviewRequests { requests } => self.approve.set_requests(requests.clone()),
            R::ReviewChanges { changes } => {
                self.approve.set_changes(changes.clone());
                self.compare.load_changes(changes.clone());
            }
            R::ReviewBranchCheckedOut { branch, message } => self
                .approve
                .set_status(format!("checked out {branch}: {message}")),
            R::ReviewApproved => self.approve.set_status("review approved"),
            R::ReviewStarted { job } | R::ReviewStartedWithChanges { job, .. } => {
                self.review_log.set_job(job.clone())
            }
            R::ReviewStatus { job } => self.review_log.set_job(job.clone()),
            R::ReviewResumed { job } => self.review_log.set_job(job.clone()),
            R::ReviewPaused { paused } if *paused => {
                self.review_log.set_state(ReviewJobState::Paused);
            }
            R::ReviewCancelled { cancelled } if *cancelled => {
                self.review_log.set_state(ReviewJobState::Cancelled);
            }
            _ => {}
        }
    }

    pub fn show_all(&mut self, ctx: &egui::Context, ai_available: bool) -> Vec<DialogAction> {
        let mut actions = Vec::new();
        self.conflict.ai_available = ai_available;
        self.commit.suppress_dismiss = self.confirm.open;
        actions.extend(self.commit.show(ctx, ai_available));
        actions.extend(self.commit_message.show(ctx));
        actions.extend(self.commit_file.show(ctx));
        actions.extend(self.rebase.show(ctx));
        actions.extend(self.reset.show(ctx));
        actions.extend(self.stash.show(ctx));
        actions.extend(self.worktree.show(ctx));
        actions.extend(self.remote.show(ctx));
        actions.extend(self.name.show(ctx));
        actions.extend(self.cherry_pick.show(ctx));
        actions.extend(self.sync.show(ctx));
        actions.extend(self.confirm.show(ctx));
        actions.extend(self.approve.show(ctx));
        actions.extend(self.diff.show(ctx));
        actions.extend(self.compare.show(ctx, ai_available));
        actions.extend(self.code.show(ctx));
        actions.extend(self.conflict.show(ctx));
        actions.extend(self.submodule_log.show(ctx));
        actions.extend(self.review_log.show(ctx));
        actions.extend(self.sandbox_rebuild.show(ctx));
        actions.extend(self.skill_download.show(ctx));
        actions.extend(self.skill_editor.show(ctx));
        actions.extend(self.prompt.show(ctx));
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_whether_any_dialog_is_open() {
        let mut dialogs = Dialogs::default();
        assert!(!dialogs.any_open());
        dialogs.commit.open = true;
        assert!(dialogs.any_open());
        dialogs.commit.open = false;
        dialogs.confirm.open = true;
        assert!(dialogs.any_open());
        dialogs.confirm.open = false;
        dialogs.sandbox_rebuild.open = true;
        assert!(dialogs.any_open());
    }

    #[test]
    fn sandbox_rebuild_progress_and_output_reach_the_dialog() {
        use git_centola_types::{CommandResult, LogLevel, RequestId};

        let mut dialogs = Dialogs::default();
        dialogs.sandbox_rebuild.start(false);
        dialogs.handle_event(&Event::Progress {
            request_id: Some(RequestId(4)),
            operation: "rebuild sandboxes".to_owned(),
            message: "Building base sandbox image…".to_owned(),
        });
        assert_eq!(
            dialogs.sandbox_rebuild.status,
            "Building base sandbox image…"
        );
        dialogs.handle_event(&Event::Log {
            level: LogLevel::Info,
            message: "STEP 1/2: FROM debian:stable-slim".to_owned(),
        });
        assert_eq!(
            dialogs.sandbox_rebuild.log,
            vec!["STEP 1/2: FROM debian:stable-slim"]
        );

        dialogs.handle_event(&Event::CommandCompleted {
            request_id: RequestId(4),
            result: CommandResult::SandboxImageRebuilt {
                image: "centola-coder-build:abc".to_owned(),
            },
        });
        assert!(!dialogs.sandbox_rebuild.running);
        assert_eq!(
            dialogs.sandbox_rebuild.image.as_deref(),
            Some("centola-coder-build:abc")
        );
        assert!(dialogs.settings.status.contains("centola-coder-build:abc"));
    }

    #[test]
    fn sandbox_container_commands_do_not_touch_the_settings_dialog() {
        use git_centola_types::{CommandResult, RequestId};

        let mut dialogs = Dialogs::default();
        dialogs.settings.open = true;
        dialogs.handle_event(&Event::CommandCompleted {
            request_id: RequestId(6),
            result: CommandResult::SandboxContainers {
                containers: vec![git_centola_types::SandboxContainerInfo {
                    name: "centola-sandbox-a".to_owned(),
                    repo: String::new(),
                    running: true,
                    in_use: false,
                    persistent: false,
                }],
            },
        });
        assert!(dialogs.settings.status.is_empty());
    }

    #[test]
    fn sandbox_rebuild_failure_is_shown_in_the_dialog() {
        use git_centola_types::{CommandKind, ErrorPayload, RequestId};

        let mut dialogs = Dialogs::default();
        dialogs.sandbox_rebuild.start(false);
        dialogs.handle_event(&Event::CommandFailed {
            request_id: RequestId(5),
            command: CommandKind::RebuildSandboxImage,
            error: ErrorPayload::new("upstream", "failed to build", "detail"),
        });
        assert!(!dialogs.sandbox_rebuild.running);
        assert_eq!(
            dialogs.sandbox_rebuild.error.as_deref(),
            Some("failed to build")
        );
        assert!(dialogs.settings.status.contains("failed to build"));
    }
}

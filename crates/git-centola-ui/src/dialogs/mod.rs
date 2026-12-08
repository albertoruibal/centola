pub mod about;
pub mod ai_conflict;
pub mod approve;
pub mod cherry_pick;
pub mod code;
pub mod commit;
pub mod compare;
pub mod confirm;
pub mod conflict;
pub mod diff;
pub mod name;
pub mod prompt;
pub mod rebase;
pub mod reset;
pub mod review_log;
pub mod review_step;
pub mod settings;
pub mod stash;
pub mod submodule_log;
pub mod sync;
pub mod worktree;
pub mod worktree_input;

use std::path::PathBuf;

use git_centola_types::{
    ConflictFixKind, ConflictResolution, Event, ForgeKind, RebaseTodoItem, ResetMode,
    ReviewJobState, SettingsPatch,
};

pub use about::AboutDialog;
pub use ai_conflict::AiConflictDialog;
pub use approve::ApproveDialog;
pub use cherry_pick::CherryPickDialog;
pub use code::CodeDialog;
pub use commit::CommitDialog;
pub use compare::CompareDialog;
pub use confirm::{ConfirmDialog, ConfirmIntent};
pub use conflict::ConflictDialog;
pub use diff::DiffDialog;
pub use name::{NameDialog, NameMode};
pub use prompt::{PromptDialog, PromptIntent};
pub use rebase::RebaseDialog;
pub use reset::ResetDialog;
pub use review_log::ReviewLogDialog;
pub use settings::SettingsDialog;
pub use stash::StashDialog;
pub use submodule_log::SubmoduleLogDialog;
pub use sync::SyncDialog;
pub use worktree::WorktreeDialog;
pub use worktree_input::{WorktreeInputDialog, WorktreeInputIntent};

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
    Stash {
        message: String,
        include_untracked: bool,
    },
    AddWorktree {
        path: PathBuf,
        branch: String,
        start_point: Option<String>,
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
    ProposeConflictFix {
        path: String,
        provider_id: Option<String>,
    },
    ApplyConflictFix {
        path: String,
        kind: ConflictFixKind,
        content: Option<String>,
    },
    SubmoduleLog {
        path: String,
    },
    ReviewLog {
        job_id: String,
        index: usize,
    },
    ResumeReviewAtStep {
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
    Confirm(ConfirmIntent),
    Prompt {
        intent: PromptIntent,
        value: String,
    },
    SetTheme(git_centola_backend::Theme),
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
    let frame = egui::Frame::popup(&ctx.style_of(ctx.theme()))
        .inner_margin(egui::Margin::same(DIALOG_MARGIN));
    egui::Modal::new(id).frame(frame).show(ctx, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
        ui.spacing_mut().button_padding = egui::vec2(12.0, 6.0);
        ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(30.0);
        ui.spacing_mut().extra_text_line_spacing = 2.0;
        content(ui)
    })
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
    header_styled(ui, title, subtitle, f32::from(DIALOG_MARGIN), true)
}

/// Like [`header`], for dialogs whose frame uses a different inner margin.
pub fn header_in(ui: &mut egui::Ui, title: &str, subtitle: &str, margin: f32) -> bool {
    header_styled(ui, title, subtitle, margin, false)
}

fn header_styled(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: &str,
    margin: f32,
    body_subtitle: bool,
) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        header_title_styled(ui, title, subtitle, body_subtitle);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            close = close_button_in(ui, margin);
        });
    });
    ui.add_space(10.0);
    close
}

/// Paints the dialog close button in the top-right corner, reaching into the
/// frame margin so it sits against the dialog edge rather than the content pad.
pub fn close_button(ui: &mut egui::Ui) -> bool {
    close_button_in(ui, f32::from(DIALOG_MARGIN))
}

fn close_button_in(ui: &mut egui::Ui, margin: f32) -> bool {
    let gap = (margin * 0.4).clamp(2.0, 8.0);
    let size = egui::vec2(30.0, 28.0);
    let top_right = ui.max_rect().right_top() + egui::vec2(margin - gap, -(margin - gap));
    let rect = egui::Rect::from_min_size(egui::pos2(top_right.x - size.x, top_right.y), size);
    let mut close_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    crate::icons::button(
        &mut close_ui,
        crate::icons::Icon::Close,
        "Close dialog",
        true,
    )
    .clicked()
}

/// Like [`header`], but without the close button, for dialogs that place it
/// elsewhere (such as over a logo).
pub fn header_title(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    header_title_styled(ui, title, subtitle, false);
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

pub fn footer(ui: &mut egui::Ui, cancel: &str, confirm: &str, enabled: bool) -> Option<bool> {
    footer_variant(ui, cancel, confirm, enabled, false)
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
    use crate::widgets::controls;

    let mut outcome = None;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
    });
    outcome
}

#[derive(Default)]
pub struct Dialogs {
    pub commit: CommitDialog,
    pub rebase: RebaseDialog,
    pub reset: ResetDialog,
    pub stash: StashDialog,
    pub worktree: WorktreeDialog,
    pub worktree_input: WorktreeInputDialog,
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
    pub ai_conflict: AiConflictDialog,
    pub submodule_log: SubmoduleLogDialog,
    pub review_log: ReviewLogDialog,
    pub prompt: PromptDialog,
}

impl Dialogs {
    /// Whether any dialog is currently being shown, so the main window can
    /// drop its outline behind the modal backdrop.
    pub fn any_open(&self) -> bool {
        self.commit.open
            || self.rebase.open
            || self.reset.open
            || self.stash.open
            || self.worktree.open
            || self.worktree_input.open
            || self.name.open
            || self.cherry_pick.open
            || self.sync.open
            || self.confirm.open
            || self.about.open
            || self.approve.open
            || self.settings.open
            || self.diff.open
            || self.compare.open
            || self.code.open
            || self.conflict.open
            || self.ai_conflict.open
            || self.submodule_log.open
            || self.review_log.open
            || self.prompt.open
    }

    /// Feed backend results into the dialogs that consume them.
    pub fn handle_event(&mut self, event: &Event) {
        if let Event::CommandFailed { command, error, .. } = event {
            if *command == git_centola_types::CommandKind::ReviewLog {
                self.review_log
                    .fail(format!("Could not load model input: {}", error.message));
            }
            return;
        }
        let Event::CommandCompleted { result, .. } = event else {
            return;
        };
        use git_centola_types::CommandResult as R;
        match result {
            R::ConflictSides { sides } => self.conflict.load(sides.clone()),
            R::ConflictFixProposed { fix } => self.ai_conflict.load(fix.clone()),
            R::RebasePlan { plan } => self.rebase.load_plan(plan.clone()),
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
            R::AiModels { models } => self.settings.set_models(models.clone()),
            R::AiTested { reply } => self.settings.set_status(reply.clone()),
            R::CommitMessage { message } => self.commit.set_message(message.clone()),
            R::SubmoduleLog { path, commits } => {
                self.submodule_log.load(path.clone(), commits.clone())
            }
            R::ForgeResolved { forge } => self.settings.set_forge(forge.clone()),
            R::ForgeTested { username } => self.settings.set_forge_tested(username.clone()),
            R::ReviewLog { prompt } => self.review_log.load(prompt.clone()),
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
        actions.extend(self.commit.show(ctx, ai_available));
        actions.extend(self.rebase.show(ctx));
        actions.extend(self.reset.show(ctx));
        actions.extend(self.stash.show(ctx));
        actions.extend(self.worktree.show(ctx));
        actions.extend(self.worktree_input.show(ctx));
        actions.extend(self.name.show(ctx));
        actions.extend(self.cherry_pick.show(ctx));
        actions.extend(self.sync.show(ctx));
        actions.extend(self.confirm.show(ctx));
        actions.extend(self.about.show(ctx));
        actions.extend(self.approve.show(ctx));
        actions.extend(self.settings.show(ctx));
        actions.extend(self.diff.show(ctx));
        actions.extend(self.compare.show(ctx, ai_available));
        actions.extend(self.code.show(ctx));
        actions.extend(self.conflict.show(ctx, ai_available));
        if ai_available {
            actions.extend(self.ai_conflict.show(ctx));
        }
        actions.extend(self.submodule_log.show(ctx));
        actions.extend(self.review_log.show(ctx));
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
        dialogs.about.open = true;
        assert!(dialogs.any_open());
        dialogs.about.open = false;
        dialogs.confirm.open = true;
        assert!(dialogs.any_open());
    }
}

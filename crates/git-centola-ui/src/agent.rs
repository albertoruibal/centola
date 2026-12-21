use std::path::PathBuf;

use eframe::egui;
use egui_dock::{AllowedSplits, DockArea, DockState, TabViewer};
use git_centola_types::{
    AgentJob, AgentTaskMode, AuditJob, AuditScope, CommandResult, DiffRefs, ForgeKind, ModelRef,
    PublicAiSettings, RepoId, RepoInfo, ReviewChanges, ReviewComment, ReviewCommentStatus,
    ReviewFile, ReviewJob, ReviewJobState, ReviewRequest, ReviewSession, ReviewSessionView,
    ReviewSeverity, SessionKind, SessionSummary,
};
use serde::{Deserialize, Serialize};

use crate::dialogs::DialogMaximize;
use crate::status::StatusMessage;
use crate::theme;
use crate::widgets::diff::{
    ChangeCounts, DiffViewer, EXCERPT_CONTEXT, change_count_job_fitted, change_count_widths,
    diff_line_counts, excerpt_lines, show_code_excerpt, show_suggestion_preview,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionAction {
    NewSession,
    RestorePrevious,
}

pub(super) const AGENT_ACTION_BUTTON_SIZE: f32 = 24.0;
pub(super) const AGENT_ACTION_GAP: f32 = 4.0;
pub(super) const AGENT_ACTION_EDGE_PADDING: f32 = 4.0;

pub(super) fn agent_action_bar_width(kind: AgentWindowKind) -> f32 {
    let count = if kind.allows_new_session() { 2.0 } else { 1.0 };
    count * AGENT_ACTION_BUTTON_SIZE + (count - 1.0) * AGENT_ACTION_GAP
}

/// Shared session action icon buttons with hover text.
fn session_icon_buttons(ui: &mut egui::Ui, kind: AgentWindowKind) -> Option<SessionAction> {
    let mut action = None;
    if kind.allows_new_session()
        && crate::icons::compact_button(ui, crate::icons::Icon::Plus, "New session", true).clicked()
    {
        action = Some(SessionAction::NewSession);
    }
    if crate::icons::compact_button(
        ui,
        crate::icons::Icon::History,
        "Restore previous session",
        true,
    )
    .clicked()
    {
        action = Some(SessionAction::RestorePrevious);
    }
    action
}

/// Inert changes for sessions that do not render a review (implementation
/// sessions). The fields are never shown, but keep `AgentSession` uniform.
fn placeholder_changes() -> ReviewChanges {
    ReviewChanges {
        forge: ForgeKind::GitLab,
        mr: ReviewRequest {
            iid: 0,
            title: "New session".to_owned(),
            author: String::new(),
            source_branch: String::new(),
            target_branch: String::new(),
            state: String::new(),
            web_url: String::new(),
            updated_at: String::new(),
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        },
        files: Vec::new(),
        diff_refs: DiffRefs {
            base_sha: String::new(),
            head_sha: String::new(),
            start_sha: String::new(),
        },
        commit: None,
        compare: None,
    }
}

/// Stable identity for an agent session tab, independent of display position.
#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct AgentKey(pub u64);

/// An open agent session as persisted in `ui-state.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedAgentSession {
    pub repo_path: PathBuf,
    pub session_id: String,
    #[serde(default)]
    pub selected_file: usize,
    #[serde(default)]
    pub panel: ReviewerPanelTab,
    #[serde(default)]
    pub show_hidden_comments: bool,
}

/// Open agent sessions in display order, plus the active index in that order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedAgentWindow {
    #[serde(default)]
    pub active: Option<usize>,
    #[serde(default)]
    pub sessions: Vec<PersistedAgentSession>,
}

mod agent_session;
mod agent_window;
mod auditor;
pub mod coder;
mod completion;
mod controls;
mod reviewer;
mod saved_sessions;
#[cfg(test)]
mod tests;

pub use agent_session::AgentSession;
pub(super) use agent_session::SessionLogAction;
pub use agent_window::{AgentWindowKind, AgentWindowResponse, AgentWindowState};
pub use auditor::{AuditScopeKind, AuditorAction, AuditorState};
pub use coder::{CoderAction, CoderPanel, CoderState};
pub(crate) use completion::AgentCompletionWatcher;
pub use reviewer::{
    MergeRequestAction, MergeRequestsState, ReviewStartTarget, ReviewerAction, ReviewerPanelTab,
    show_changes, show_file_changes,
};

pub(crate) use agent_window::{TABLE_SPACING, format_duration_ms};
pub(crate) use reviewer::{comment_file, format_timestamp, show_comments, show_panel_tabs};
pub(crate) use saved_sessions::{
    table_actions, table_cell, table_cell_right, table_cell_with_tooltip, table_row,
};

use saved_sessions::*;

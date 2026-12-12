use std::path::PathBuf;

use eframe::egui;
use egui_dock::{AllowedSplits, DockArea, DockState, TabViewer};
use git_centola_types::{
    AgentJob, AgentTaskMode, CommandResult, DiffRefs, ForgeKind, RepoId, RepoInfo, ReviewChanges,
    ReviewComment, ReviewCommentStatus, ReviewFile, ReviewJob, ReviewJobState, ReviewRequest,
    ReviewSession, ReviewSessionView, ReviewSeverity,
};
use serde::{Deserialize, Serialize};

use crate::coding_agent::{CodingAgentAction, CodingAgentState};
use crate::dialogs::DialogMaximize;
use crate::theme;
use crate::widgets::diff::{
    ChangeCounts, DiffViewer, EXCERPT_CONTEXT, change_count_job_fitted, change_count_widths,
    diff_line_counts, excerpt_lines, show_code_excerpt,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewPanelTab {
    #[default]
    Diff,
    Comments,
}

/// Which saved-session list the restore dialog is showing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SavedSessionTab {
    #[default]
    Review,
    Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionMenuAction {
    NewSession,
    RestorePrevious,
}

/// Shared contents of the Axente add-button menu.
fn session_menu(ui: &mut egui::Ui) -> Option<SessionMenuAction> {
    let mut action = None;
    if ui.button("New session").clicked() {
        action = Some(SessionMenuAction::NewSession);
    }
    if ui.button("Restore previous session").clicked() {
        action = Some(SessionMenuAction::RestorePrevious);
    }
    if action.is_some() {
        ui.close();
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
    pub panel: ReviewPanelTab,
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

#[derive(Debug, Clone)]
pub enum ReviewAction {
    Pause(String),
    Resume(String),
    SaveComments {
        session_id: String,
        comments: Vec<ReviewComment>,
    },
    PostComments {
        iid: u64,
        comments: Vec<ReviewComment>,
        diff_refs: DiffRefs,
        forge: Option<ForgeKind>,
    },
    Approve {
        iid: u64,
        forge: Option<ForgeKind>,
    },
    Checkout {
        iid: u64,
        kind: Option<ForgeKind>,
        branch: String,
    },
    OpenLog(Box<ReviewJob>),
    OpenUrl(String),
    FixWithAi {
        comment: ReviewComment,
    },
}

#[derive(Debug, Clone)]
pub enum MergeRequestAction {
    Refresh,
    Review(u64),
    OpenUrl(String),
    Approve {
        iid: u64,
        forge: Option<ForgeKind>,
    },
    Checkout {
        iid: u64,
        kind: Option<ForgeKind>,
        branch: String,
    },
}

mod agent_session;
mod agent_window;
mod changes;
mod comments;
mod merge_requests;
mod saved_sessions;
#[cfg(test)]
mod tests;

pub use agent_session::AgentSession;
pub use agent_window::{AgentWindowResponse, AgentWindowState};
pub use changes::show_changes;
pub use merge_requests::MergeRequestsState;

pub(crate) use agent_window::{TABLE_SPACING, format_duration_ms};
pub(crate) use saved_sessions::{table_actions, table_cell, table_cell_right, table_row};

use changes::*;
use comments::*;
use saved_sessions::*;

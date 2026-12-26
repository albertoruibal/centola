use git_centola_types::{DiffRefs, ForgeKind, ModelRef, ReviewComment, ReviewJob};

mod changes;
mod comments;
mod merge_requests;

pub(crate) use changes::{format_clock, format_timestamp, show_panel_tabs};
pub use changes::{show_changes, show_file_changes};
pub(crate) use comments::*;
pub use merge_requests::MergeRequestsState;
#[cfg(test)]
pub(crate) use merge_requests::review_state_label;

/// The panels shown for a reviewer session: its diff and its comments.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewerPanelTab {
    #[default]
    Diff,
    Conversation,
    Comments,
}

/// Where a pending review should start once its prompt is confirmed in the
/// Conversation tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewStartTarget {
    Commit { hash: String },
    Compare { base: String, head: String },
    MergeRequest { tab: usize, iid: u64 },
}

impl ReviewStartTarget {
    pub fn label(&self) -> String {
        match self {
            Self::Commit { hash } => {
                let short: String = hash.chars().take(8).collect();
                format!("Commit {short}")
            }
            Self::Compare { base, head } => format!("{base} → {head}"),
            Self::MergeRequest { iid, .. } => format!("Merge request #{iid}"),
        }
    }
}

/// Actions emitted by a reviewer session.
#[derive(Debug, Clone)]
pub enum ReviewerAction {
    Start {
        prompt: String,
        model: Option<ModelRef>,
    },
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

/// Actions emitted by the merge-request list.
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

use git_centola_types::{DiffRefs, ForgeKind, ReviewComment, ReviewJob};

mod changes;
mod comments;
mod merge_requests;

pub(crate) use changes::{format_timestamp, show_panel_tabs};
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
    Comments,
}

/// Actions emitted by a reviewer session.
#[derive(Debug, Clone)]
pub enum ReviewerAction {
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

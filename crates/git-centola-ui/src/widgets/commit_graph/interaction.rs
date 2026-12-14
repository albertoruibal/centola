use super::*;

#[derive(Debug, Clone, PartialEq)]
pub struct GraphInteraction {
    pub zoom: f32,
    pub pan_x: f32,
    pub ai_available: bool,
}

impl Default for GraphInteraction {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan_x: 0.0,
            ai_available: true,
        }
    }
}

impl GraphInteraction {
    pub fn lane_width(&self) -> f32 {
        LANE_WIDTH * self.zoom
    }

    pub fn zoom_by(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
    }

    pub fn pan_by(&mut self, delta: f32) {
        self.pan_x = (self.pan_x + delta).clamp(-400.0, 400.0);
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn zoom_percent(&self) -> u32 {
        (self.zoom * 100.0).round() as u32
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphAction {
    ReviewWithAi(String),
    Checkout(String),
    CheckoutRemoteBranch { remote: String, branch: String },
    SyncRemoteBranch { remote: String, branch: String },
    CherryPick(String),
    Revert(String),
    EditCommitMessage(String),
    ResetHard(String),
    Reset(String),
    RebaseNonInteractive(String),
    RebaseInteractive(String),
    CreateBranch(String),
    CreateTag(String),
    CreateWorktree(String),
    CopyHash(String),
    CopyName(String),
    CopyComment(String),
    DeleteTag(String),
    DeleteBranch { name: String, remote: bool },
    RenameBranch { name: String, remote: bool },
    MergeBranch(String),
    CompareWithBranch(String),
    OpenConflicts,
    OpenPendingChanges,
    ContinueOperation,
    SkipOperation,
    AbortOperation,
    StashApply(String),
    StashPop(String),
    StashDelete(String),
}

#[derive(Debug, Clone, Default)]
pub struct GraphResponse {
    pub selected_commit: Option<String>,
    pub ref_clicked: Option<String>,
    pub stash_clicked: Option<String>,
    pub action: Option<GraphAction>,
}

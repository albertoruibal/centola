use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use git_centola_backend::Theme;
use git_centola_types::{
    AgentJob, AgentJobState, AgentOption, AgentQuestion, AgentTaskMode, AgentTodo, AgentTodoStatus,
    CompareMode, ConflictSides, DiffRefs, ForgeKind, RepoId, ReviewChanges, ReviewCompareInfo,
    ReviewFile, ReviewJob, ReviewJobState, ReviewOutputKind, ReviewOutputSegment, ReviewPromptStep,
    ReviewRequest, ReviewSession, ReviewTraceStep, StatusEntry, StatusFile,
};
use git_centola_ui::agent::coder::{CoderAction, CoderState};
use git_centola_ui::agent::{MergeRequestAction, MergeRequestsState};
use git_centola_ui::dialogs::review_step::{ReviewStepContent, ReviewStepDialog};
use git_centola_ui::dialogs::{
    AboutDialog, AgentPromptDialog, AgentPromptIntent, AiConflictDialog, CommitDialog,
    CommitMessageDialog, CompareDialog, ConfirmDialog, ConfirmIntent, ConflictDialog, DialogAction,
    DiffDialog, NameDialog, NameMode, PromptDialog, PromptIntent, ResetDialog, ReviewLogDialog,
    SettingsDialog, StashDialog, WorktreeInputDialog, WorktreeInputIntent,
};
use git_centola_ui::toasts::{ToastKind, Toasts};
use serde_json::{Value, json};

#[path = "key_screens/about_confirm.rs"]
mod about_confirm;
#[path = "key_screens/coder.rs"]
mod coder;
#[path = "key_screens/commit.rs"]
mod commit;
#[path = "key_screens/common.rs"]
mod common;
#[path = "key_screens/conflict.rs"]
mod conflict;
#[path = "key_screens/dialogs.rs"]
mod dialogs;
#[path = "key_screens/maximize.rs"]
mod maximize;
#[path = "key_screens/merge_requests.rs"]
mod merge_requests;
#[path = "key_screens/name.rs"]
mod name;
#[path = "key_screens/review_log.rs"]
mod review_log;
#[path = "key_screens/review_step.rs"]
mod review_step;
#[path = "key_screens/settings.rs"]
mod settings;
#[path = "key_screens/settings_prefix.rs"]
mod settings_prefix;
#[path = "key_screens/toasts.rs"]
mod toasts;

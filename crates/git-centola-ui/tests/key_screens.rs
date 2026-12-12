use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use git_centola_backend::Theme;
use git_centola_types::{
    AgentJob, AgentJobState, AgentOption, AgentQuestion, AgentTaskMode, AgentTodo, AgentTodoStatus,
    CompareMode, ConflictSides, DiffRefs, ForgeKind, ReviewChanges, ReviewCompareInfo, ReviewFile,
    ReviewJob, ReviewJobState, ReviewOutputKind, ReviewOutputSegment, ReviewPromptStep,
    ReviewRequest, ReviewSession, ReviewTraceStep, StatusEntry, StatusFile,
};
use git_centola_ui::coding_agent::{CodingAgentAction, CodingAgentState};
use git_centola_ui::dialogs::review_step::{ReviewStepContent, ReviewStepDialog};
use git_centola_ui::dialogs::{
    AboutDialog, CommitDialog, CompareDialog, ConfirmDialog, ConfirmIntent, ConflictDialog,
    DialogAction, DiffDialog, NameDialog, NameMode, ReviewLogDialog, SettingsDialog,
};
use git_centola_ui::review::{MergeRequestAction, MergeRequestsState};
use git_centola_ui::toasts::{ToastKind, Toasts};
use serde_json::{Value, json};

#[path = "key_screens/about_confirm.rs"]
mod about_confirm;
#[path = "key_screens/coding_agent.rs"]
mod coding_agent;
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

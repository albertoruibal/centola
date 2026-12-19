use std::path::PathBuf;

use eframe::egui;
use git_centola_backend::Theme;
use git_centola_types::{
    AgentSettingsPatch, AiModelInfo, AiSettingsPatch, AuditRule, AuditRulePatch, AuditSeverity,
    CommitRule, CommitRulePatch, DiffView, ForgeInfo, ForgeKind, ForgePreference, GitHubPatch,
    GitLabPatch, ProviderPatch, PublicProvider, PublicSettings, ReviewRule, ReviewRulePatch,
    ReviewSeverity, SandboxBackend, SettingsPatch, UiSettingsPatch,
};

use super::{DialogAction, header};

const K: f64 = 1024.0;
const DIALOG_WIDTH: f32 = 860.0;
const FIELD_WIDTH: f32 = 280.0;
const BODY_MIN_HEIGHT: f32 = 240.0;
const BODY_MAX_HEIGHT: f32 = 520.0;
const DIALOG_CHROME_HEIGHT: f32 = 200.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Theme,
    Ai,
    Coder,
    Reviewer,
    Auditor,
    Commit,
    Forge,
}

#[derive(Debug, Default)]
pub struct SettingsDialog {
    pub open: bool,
    pub tab: Option<SettingsTab>,
    pub loaded: bool,
    pub providers: Vec<ProviderDraft>,
    pub active_provider: Option<String>,
    pub reviewer_instructions: String,
    pub reviewer_comment_prefix: String,
    pub reviewer_severity: ReviewSeverity,
    pub reviewer_ignore_globs: String,
    pub reviewer_max_comments: u32,
    pub reviewer_batch_by_file: bool,
    pub reviewer_suggest_changes: bool,
    pub reviewer_dockerfile: String,
    pub reviewer_sandbox_backend: SandboxBackend,
    pub reviewer_docker_network: bool,
    pub reviewer_exec_timeout_ms: u64,
    pub reviewer_worktree_root: String,
    pub commit_instructions: String,
    pub include_history: bool,
    pub max_diff_chars: u32,
    pub coder_dockerfile: String,
    pub coder_sandbox_backend: SandboxBackend,
    pub coder_docker_network: bool,
    pub coder_exec_timeout_ms: u64,
    pub coder_question_timeout_ms: u64,
    pub coder_worktree_root: String,
    pub auditor_instructions: String,
    pub auditor_severity: AuditSeverity,
    pub auditor_ignore_globs: String,
    pub auditor_max_findings: u32,
    pub auditor_batch_by_file: bool,
    pub auditor_dockerfile: String,
    pub auditor_sandbox_backend: SandboxBackend,
    pub auditor_docker_network: bool,
    pub auditor_exec_timeout_ms: u64,
    pub auditor_worktree_root: String,
    pub gitlab_base_url: String,
    pub gitlab_token: String,
    pub gitlab_has_token: bool,
    pub github_base_url: String,
    pub github_token: String,
    pub github_has_token: bool,
    pub forge: ForgePreference,
    pub theme: Theme,
    pub diff_view: DiffView,
    pub ai_enabled: bool,
    pub models: Vec<AiModelInfo>,
    pub models_for: Option<String>,
    pub pending_models_for: Option<String>,
    pub testing_forge: Option<ForgeKind>,
    pub saving: bool,
    pub status: String,
}

mod agent;
mod ai;
mod commit;
mod core;
mod forge;
mod general;
mod provider;
#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests;
mod theme_card;

pub use provider::ProviderDraft;

use provider::*;

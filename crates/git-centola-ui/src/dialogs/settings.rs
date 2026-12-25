use std::path::PathBuf;

use eframe::egui;
use git_centola_backend::Theme;
use git_centola_types::{
    AgentSettingsPatch, AiModelInfo, AiSettingsPatch, AuditRule, AuditRulePatch, AuditSeverity,
    CommitRule, CommitRulePatch, DiffView, FirecrawlPluginPatch, ForgeInfo, ForgeKind,
    ForgePreference, FunctionPluginsPatch, GitHubPatch, GitLabPatch, ModelRef, ProviderModel,
    ProviderPatch, PublicProvider, PublicSettings, PublicSkill, PublicSkillDocument, ReviewRule,
    ReviewRulePatch, ReviewSeverity, SandboxBackend, SettingsPatch, SkillsPatch, UiSettingsPatch,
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
    Sandbox,
    Theme,
    Ai,
    Coder,
    Reviewer,
    Auditor,
    Commit,
    Forge,
    Plugins,
}

#[derive(Debug, Clone, Default)]
pub struct SkillDraft {
    pub id: Option<String>,
    pub name: String,
    pub description: String,
    pub body: String,
    pub loaded: bool,
}

impl SkillDraft {
    pub fn new_skill() -> Self {
        Self {
            loaded: true,
            ..Self::default()
        }
    }

    pub fn loading(id: String) -> Self {
        Self {
            id: Some(id),
            ..Self::default()
        }
    }

    pub fn from_document(document: PublicSkillDocument) -> Self {
        Self {
            id: Some(document.id),
            name: document.name,
            description: document.description,
            body: document.body,
            loaded: true,
        }
    }
}

#[derive(Debug, Default)]
pub struct SettingsDialog {
    pub open: bool,
    pub tab: Option<SettingsTab>,
    pub loaded: bool,
    pub providers: Vec<ProviderDraft>,
    pub preferred_model: Option<ModelRef>,
    pub reviewer_instructions: String,
    pub reviewer_comment_prefix: String,
    pub reviewer_severity: ReviewSeverity,
    pub reviewer_max_comments: u32,
    pub reviewer_batch_by_file: bool,
    pub reviewer_suggest_changes: bool,
    pub commit_instructions: String,
    pub include_history: bool,
    pub max_diff_chars: u32,
    pub coder_question_timeout_ms: u64,
    pub coder_context_budget_percent: u32,
    pub auditor_instructions: String,
    pub auditor_severity: AuditSeverity,
    pub auditor_max_findings: u32,
    pub auditor_batch_by_file: bool,
    pub gitlab_base_url: String,
    pub gitlab_token: String,
    pub gitlab_has_token: bool,
    pub github_base_url: String,
    pub github_token: String,
    pub github_has_token: bool,
    pub forge: ForgePreference,
    pub theme: Theme,
    pub diff_view: DiffView,
    pub agent_finish_sound: bool,
    pub sandbox_backend: SandboxBackend,
    pub docker_network: bool,
    pub dockerfile: String,
    pub sandbox_memory_mb: u64,
    pub exec_timeout_ms: u64,
    pub worktree_root: String,
    pub ignore_globs: String,
    pub firecrawl_enabled: bool,
    pub firecrawl_url: String,
    pub firecrawl_api_key: String,
    pub firecrawl_has_api_key: bool,
    pub skills_enabled: bool,
    pub skills_allow_editing: bool,
    pub skills: Vec<PublicSkill>,
    pub skill_editor: Option<SkillDraft>,
    pub ai_enabled: bool,
    pub models: Vec<AiModelInfo>,
    pub models_for: Option<String>,
    pub pending_models_for: Option<String>,
    pub testing_forge: Option<ForgeKind>,
    pub rebuilding_sandbox: bool,
    pub saving: bool,
    pub status: String,
}

mod agent;
mod ai;
mod commit;
mod core;
mod forge;
mod general;
mod plugins;
mod provider;
mod sandbox;
#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests;
mod theme_card;

pub use provider::ProviderDraft;

pub(super) fn timeout_seconds_from_ms(ms: u64) -> u64 {
    ms.div_ceil(1_000).max(1)
}

pub(super) fn timeout_ms_from_seconds(seconds: u64) -> u64 {
    seconds.saturating_mul(1_000).max(1_000)
}

use provider::*;

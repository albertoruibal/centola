use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use git_centola_types::Theme;

use git_centola_types::{
    AgentSettings, AuditRule, CommitRule, DEFAULT_DOCKERFILE, DEFAULT_EXEC_TIMEOUT_MS,
    DEFAULT_FIRECRAWL_URL, DEFAULT_SANDBOX_CPUS, DEFAULT_SANDBOX_DISPLAY,
    DEFAULT_SANDBOX_MEMORY_MB, DEFAULT_SANDBOX_TMPFS_MB, DiffView, ForgePreference, ModelRef,
    ProviderModel, PublicAiSettings, PublicAskUserSettings, PublicBrowserSettings,
    PublicFirecrawlSettings, PublicFunctionPlugins, PublicGitHub, PublicGitLab, PublicProvider,
    PublicSettings, PublicSkill, PublicSkillsSettings, PublicUiSettings, ReviewRule,
    SandboxBackend, SettingsPatch, SkillsPatch, default_ignore_globs, normalize_sandbox_display,
};

use crate::paths::AppPaths;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub ui: UiSettings,
    pub sandbox_backend: SandboxBackend,
    pub docker_network: bool,
    pub dockerfile: String,
    pub sandbox_memory_mb: u64,
    pub sandbox_cpus: u32,
    pub sandbox_tmpfs_mb: u64,
    pub sandbox_display: String,
    pub sandbox_gpu: bool,
    pub exec_timeout_ms: u64,
    pub worktree_root: Option<PathBuf>,
    pub ignore_globs: Vec<String>,
    pub function_plugins: FunctionPluginsSettings,
    pub skills: SkillsSettings,
    pub ai: AiSettings,
    pub review: ReviewRule,
    pub audit: AuditRule,
    pub commit: CommitRule,
    pub agent: AgentSettings,
    pub reviewer: AgentSettings,
    pub auditor: AgentSettings,
    pub gitlab: GitLabSettings,
    pub github: GitHubSettings,
    pub forge: ForgePreference,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ui: UiSettings::default(),
            sandbox_backend: SandboxBackend::Auto,
            docker_network: false,
            dockerfile: DEFAULT_DOCKERFILE.to_owned(),
            sandbox_memory_mb: DEFAULT_SANDBOX_MEMORY_MB,
            sandbox_cpus: DEFAULT_SANDBOX_CPUS,
            sandbox_tmpfs_mb: DEFAULT_SANDBOX_TMPFS_MB,
            sandbox_display: DEFAULT_SANDBOX_DISPLAY.to_owned(),
            sandbox_gpu: false,
            exec_timeout_ms: DEFAULT_EXEC_TIMEOUT_MS,
            worktree_root: None,
            ignore_globs: default_ignore_globs(),
            function_plugins: FunctionPluginsSettings::default(),
            skills: SkillsSettings::default(),
            ai: AiSettings::default(),
            review: ReviewRule::default(),
            audit: AuditRule::default(),
            commit: CommitRule::default(),
            agent: AgentSettings::default(),
            reviewer: AgentSettings::default(),
            auditor: AgentSettings::default(),
            gitlab: GitLabSettings::default(),
            github: GitHubSettings::default(),
            forge: ForgePreference::default(),
        }
    }
}

fn apply_skills_patch(target: &mut SkillsSettings, patch: SkillsPatch) {
    if let Some(enabled) = patch.enabled {
        target.enabled = enabled;
    }
    if let Some(allow_editing) = patch.allow_editing {
        target.allow_editing = allow_editing;
    }
}

fn apply_agent_patch(target: &mut AgentSettings, patch: git_centola_types::AgentSettingsPatch) {
    if let Some(exec_timeout_ms) = patch.exec_timeout_ms {
        target.exec_timeout_ms = exec_timeout_ms;
    }
    if let Some(question_timeout_ms) = patch.question_timeout_ms {
        target.question_timeout_ms = question_timeout_ms;
    }
    if let Some(context_budget_percent) = patch.context_budget_percent {
        target.context_budget_percent = context_budget_percent.clamp(1, 100);
    }
    if let Some(include_instructions) = patch.include_instructions {
        target.include_instructions = include_instructions;
    }
    if let Some(vnc_enabled) = patch.vnc_enabled {
        target.vnc_enabled = vnc_enabled;
    }
    if let Some(web_enabled) = patch.web_enabled {
        target.web_enabled = web_enabled;
    }
    if let Some(web_bind_ip) = patch.web_bind_ip {
        target.web_bind_ip = web_bind_ip;
    }
    if let Some(web_port) = patch.web_port
        && web_port != 0
    {
        target.web_port = web_port;
    }
    if let Some(web_token) = patch.web_token {
        let token = web_token.trim();
        if !token.is_empty() {
            target.web_token = token.to_owned();
        }
    }
    if let Some(worktree_root) = patch.worktree_root {
        target.worktree_root = worktree_root;
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FirecrawlSettings {
    pub enabled: bool,
    pub url: String,
    pub api_key: String,
}

impl Default for FirecrawlSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            url: DEFAULT_FIRECRAWL_URL.to_owned(),
            api_key: String::new(),
        }
    }
}

impl std::fmt::Debug for FirecrawlSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FirecrawlSettings")
            .field("enabled", &self.enabled)
            .field("url", &self.url)
            .field("api_key", &REDACTED)
            .finish()
    }
}

/// The `ask_user` plugin pauses the coding agent until the human answers, so
/// the coder always works when it is enabled. It is on by default: the model
/// only calls the tool when it is genuinely blocked on a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AskUserSettings {
    pub enabled: bool,
}

impl Default for AskUserSettings {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// The `browser` plugin drives a headless Chromium (headed on X11 only when
/// the VNC viewer is enabled) inside the session's sandbox container. Off by
/// default: the image must include Chromium.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserSettings {
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FunctionPluginsSettings {
    pub firecrawl: FirecrawlSettings,
    pub ask_user: AskUserSettings,
    pub browser: BrowserSettings,
}

/// Skills are stored on disk, so only the feature switches live in settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillsSettings {
    /// Expose `skill_search` and `skill_get` to the agents.
    pub enabled: bool,
    /// Also expose `skill_save` so agents can create and edit skills.
    pub allow_editing: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub enabled: bool,
    pub providers: Vec<StoredProvider>,
    pub preferred_model: Option<ModelRef>,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            providers: Vec::new(),
            preferred_model: None,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredProvider {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub api_key: String,
    pub models: Vec<ProviderModel>,
    /// Effective model selected for one request; filled by resolution from
    /// `models` and never persisted.
    #[serde(skip)]
    pub model: String,
    #[serde(skip)]
    pub context_window: u32,
    /// Output token cap for this request; `0` (the default) means unlimited.
    #[serde(skip)]
    pub max_tokens: u32,
    /// Tool-result character cap for this request; `0` means unlimited.
    #[serde(skip)]
    pub tool_result_chars: u32,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitLabSettings {
    pub base_url: String,
    pub token: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitHubSettings {
    pub base_url: String,
    pub token: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub theme: Theme,
    pub diff_view: DiffView,
    pub agent_finish_sound: bool,
    pub recent_repos: Vec<PathBuf>,
}

impl Default for StoredProvider {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "Local model".to_owned(),
            base_url: "http://localhost:11434/v1".to_owned(),
            api_key: String::new(),
            models: Vec::new(),
            tool_result_chars: 0,
            model: String::new(),
            context_window: 0,
            max_tokens: 0,
        }
    }
}

impl Default for GitLabSettings {
    fn default() -> Self {
        Self {
            base_url: "https://gitlab.com".to_owned(),
            token: String::new(),
        }
    }
}

impl Default for GitHubSettings {
    fn default() -> Self {
        Self {
            base_url: "https://api.github.com".to_owned(),
            token: String::new(),
        }
    }
}

const REDACTED: &str = "<redacted>";

impl std::fmt::Debug for StoredProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredProvider")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("api_key", &REDACTED)
            .field("models", &self.models)
            .field("tool_result_chars", &self.tool_result_chars)
            .finish()
    }
}

impl std::fmt::Debug for GitLabSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitLabSettings")
            .field("base_url", &self.base_url)
            .field("token", &REDACTED)
            .finish()
    }
}

impl std::fmt::Debug for GitHubSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHubSettings")
            .field("base_url", &self.base_url)
            .field("token", &REDACTED)
            .finish()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("failed to read or write settings: {0}")]
    Io(#[from] io::Error),
    #[error("settings file is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
}

impl Settings {
    pub fn load(paths: &AppPaths) -> Result<Self, ConfigError> {
        Self::load_from(paths.config_file())
    }

    pub fn load_from(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let path = path.as_ref();
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        match serde_json::from_slice(&bytes) {
            Ok(settings) => Ok(settings),
            Err(error) => {
                // A corrupt config should not prevent the app from starting.
                // Preserve the broken file for inspection and fall back to
                // defaults so the user can recover from the UI.
                let timestamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_secs())
                    .unwrap_or(0);
                let file_name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "config.json".to_owned());
                let broken = path.with_file_name(format!("{file_name}.broken-{timestamp}"));
                if let Err(rename_error) = fs::rename(path, &broken) {
                    eprintln!(
                        "warning: could not preserve corrupt settings file {}: {rename_error}",
                        path.display()
                    );
                } else {
                    eprintln!(
                        "warning: settings file {} was corrupt ({error}); moved to {} and loaded defaults",
                        path.display(),
                        broken.display()
                    );
                }
                Ok(Self::default())
            }
        }
    }

    pub fn save(&self, paths: &AppPaths) -> Result<(), ConfigError> {
        self.save_to(paths.config_file())
    }

    pub fn save_to(&self, path: impl AsRef<Path>) -> Result<(), ConfigError> {
        let path = path.as_ref();
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "config path has no parent")
        })?;
        fs::create_dir_all(parent)?;

        let temp_path = path.with_extension(format!("json.tmp.{}", std::process::id()));
        let bytes = serde_json::to_vec_pretty(self)?;
        fs::write(&temp_path, bytes)?;
        crate::paths::restrict_permissions(&temp_path, 0o600)?;

        if let Err(error) = fs::rename(&temp_path, path) {
            if error.kind() == io::ErrorKind::AlreadyExists {
                fs::remove_file(path)?;
                fs::rename(&temp_path, path)?;
            } else {
                let _ = fs::remove_file(&temp_path);
                return Err(error.into());
            }
        }
        Ok(())
    }

    /// Merge a partial settings patch, preserving omitted secrets.
    pub fn apply_patch(&mut self, patch: SettingsPatch) {
        if let Some(sandbox_backend) = patch.sandbox_backend {
            self.sandbox_backend = sandbox_backend;
        }
        if let Some(docker_network) = patch.docker_network {
            self.docker_network = docker_network;
        }
        if let Some(dockerfile) = patch.dockerfile {
            self.dockerfile = dockerfile;
        }
        if let Some(sandbox_memory_mb) = patch.sandbox_memory_mb {
            self.sandbox_memory_mb = sandbox_memory_mb;
        }
        if let Some(sandbox_cpus) = patch.sandbox_cpus {
            self.sandbox_cpus = sandbox_cpus.clamp(1, 256);
        }
        if let Some(sandbox_tmpfs_mb) = patch.sandbox_tmpfs_mb {
            self.sandbox_tmpfs_mb = sandbox_tmpfs_mb;
        }
        if let Some(sandbox_display) = patch.sandbox_display {
            self.sandbox_display = normalize_sandbox_display(&sandbox_display);
        }
        if let Some(sandbox_gpu) = patch.sandbox_gpu {
            self.sandbox_gpu = sandbox_gpu;
        }
        if let Some(exec_timeout_ms) = patch.exec_timeout_ms {
            self.exec_timeout_ms = exec_timeout_ms;
        }
        if let Some(worktree_root) = patch.worktree_root {
            self.worktree_root = worktree_root;
        }
        if let Some(ignore_globs) = patch.ignore_globs {
            self.ignore_globs = ignore_globs
                .into_iter()
                .map(|glob| glob.trim().to_owned())
                .filter(|glob| !glob.is_empty())
                .collect();
        }
        if let Some(plugins) = patch.function_plugins {
            if let Some(firecrawl) = plugins.firecrawl {
                let target = &mut self.function_plugins.firecrawl;
                if let Some(enabled) = firecrawl.enabled {
                    target.enabled = enabled;
                }
                if let Some(url) = firecrawl.url {
                    let url = strip_trailing_slashes(url.trim().to_owned());
                    if !url.is_empty() {
                        target.url = url;
                    }
                }
                if let Some(api_key) = firecrawl.api_key {
                    target.api_key = api_key;
                }
            }
            if let Some(ask_user) = plugins.ask_user
                && let Some(enabled) = ask_user.enabled
            {
                self.function_plugins.ask_user.enabled = enabled;
            }
            if let Some(browser) = plugins.browser
                && let Some(enabled) = browser.enabled
            {
                self.function_plugins.browser.enabled = enabled;
            }
        }
        if let Some(skills) = patch.skills {
            apply_skills_patch(&mut self.skills, skills);
        }
        let mut ui_theme = None;
        if let Some(ui) = patch.ui {
            ui_theme = ui.theme;
            if let Some(diff_view) = ui.diff_view {
                self.ui.diff_view = diff_view;
            }
            if let Some(agent_finish_sound) = ui.agent_finish_sound {
                self.ui.agent_finish_sound = agent_finish_sound;
            }
        }
        // `ui.theme` is the more specific form; the legacy top-level `theme`
        // only applies when the nested value is absent.
        if let Some(theme) = ui_theme.or(patch.theme) {
            self.ui.theme = theme;
        }

        if let Some(ai) = patch.ai {
            if let Some(enabled) = ai.enabled {
                self.ai.enabled = enabled;
            }
            if let Some(providers) = ai.providers {
                let existing: std::collections::HashMap<String, StoredProvider> = self
                    .ai
                    .providers
                    .drain(..)
                    .map(|p| (p.id.clone(), p))
                    .collect();
                let mut reserved: Vec<String> = existing.keys().cloned().collect();
                reserved.extend(
                    providers
                        .iter()
                        .filter_map(|provider| provider.id.clone())
                        .filter(|id| !id.is_empty()),
                );
                let mut next: Vec<StoredProvider> = Vec::new();
                for incoming in providers {
                    let id = incoming.id.filter(|id| !id.is_empty()).unwrap_or_else(|| {
                        let id = git_centola_types::settings::next_provider_id(
                            reserved.iter().map(String::as_str),
                        );
                        reserved.push(id.clone());
                        id
                    });
                    let previous = existing.get(&id).cloned().unwrap_or_default();
                    next.push(StoredProvider {
                        id,
                        name: incoming.name.unwrap_or(previous.name),
                        base_url: strip_trailing_slashes(
                            incoming.base_url.unwrap_or(previous.base_url),
                        ),
                        api_key: incoming.api_key.unwrap_or(previous.api_key),
                        models: incoming.models.unwrap_or(previous.models),
                        ..StoredProvider::default()
                    });
                }
                self.ai.providers = next;
            }

            if let Some(preferred) = ai.preferred_model {
                self.ai.preferred_model = preferred.filter(|preferred| {
                    self.ai.providers.iter().any(|provider| {
                        provider.id == preferred.provider_id
                            && provider.models.iter().any(|model| {
                                model.id == preferred.model_id && !model.id.trim().is_empty()
                            })
                    })
                });
            }
            if !self.ai.preferred_model.as_ref().is_some_and(|preferred| {
                self.ai.providers.iter().any(|provider| {
                    provider.id == preferred.provider_id
                        && provider.models.iter().any(|model| {
                            model.id == preferred.model_id && !model.id.trim().is_empty()
                        })
                })
            }) {
                self.ai.preferred_model = first_model_ref(&self.ai.providers);
            }
        }

        if let Some(review) = patch.review {
            if let Some(instructions) = review.instructions {
                self.review.instructions = instructions;
            }
            if let Some(comment_prefix) = review.comment_prefix {
                self.review.comment_prefix = comment_prefix;
            }
            if let Some(severity_threshold) = review.severity_threshold {
                self.review.severity_threshold = severity_threshold;
            }
            if let Some(max_comments) = review.max_comments {
                self.review.max_comments = max_comments;
            }
            if let Some(batch_by_file) = review.batch_by_file {
                self.review.batch_by_file = batch_by_file;
            }
            if let Some(suggest_changes) = review.suggest_changes {
                self.review.suggest_changes = suggest_changes;
            }
        }
        if let Some(audit) = patch.audit {
            if let Some(instructions) = audit.instructions {
                self.audit.instructions = instructions;
            }
            if let Some(severity_threshold) = audit.severity_threshold {
                self.audit.severity_threshold = severity_threshold;
            }
            if let Some(max_findings) = audit.max_findings {
                self.audit.max_findings = max_findings;
            }
            if let Some(batch_by_file) = audit.batch_by_file {
                self.audit.batch_by_file = batch_by_file;
            }
        }
        if let Some(agent) = patch.agent {
            apply_agent_patch(&mut self.agent, agent);
        }
        if let Some(reviewer) = patch.reviewer {
            apply_agent_patch(&mut self.reviewer, reviewer);
        }
        if let Some(auditor) = patch.auditor {
            apply_agent_patch(&mut self.auditor, auditor);
        }
        if let Some(commit) = patch.commit {
            if let Some(instructions) = commit.instructions {
                self.commit.instructions = instructions;
            }
            if let Some(include_history) = commit.include_history {
                self.commit.include_history = include_history;
            }
            if let Some(max_diff_chars) = commit.max_diff_chars {
                self.commit.max_diff_chars = max_diff_chars;
            }
        }

        if let Some(gitlab) = patch.gitlab {
            if let Some(base_url) = gitlab.base_url {
                let base_url = strip_trailing_slashes(base_url);
                if !base_url.is_empty() {
                    self.gitlab.base_url = base_url;
                }
            }
            if let Some(token) = gitlab.token {
                self.gitlab.token = token;
            }
        }

        if let Some(github) = patch.github {
            if let Some(base_url) = github.base_url {
                let base_url = strip_trailing_slashes(base_url);
                if !base_url.is_empty() {
                    self.github.base_url = base_url;
                }
            }
            if let Some(token) = github.token {
                self.github.token = token;
            }
        }

        if let Some(forge) = patch.forge {
            self.forge = forge;
        }
    }

    /// The settings as exposed to the UI, with every secret masked.
    pub fn public(&self) -> PublicSettings {
        self.public_with_env(|key| std::env::var(key).ok())
    }

    pub fn public_with_env<F>(&self, mut env: F) -> PublicSettings
    where
        F: FnMut(&str) -> Option<String>,
    {
        let ai_key = env_non_empty(&mut env, "CENTOLA_AI_API_KEY");
        let gitlab_token = env_non_empty(&mut env, "CENTOLA_GITLAB_TOKEN");
        let github_token = env_non_empty(&mut env, "CENTOLA_GITHUB_TOKEN");
        let firecrawl_api_key = env_non_empty(&mut env, "CENTOLA_FIRECRAWL_API_KEY");

        let mut review = self.review.clone();
        review.ignore_globs.clear();
        let mut audit = self.audit.clone();
        audit.ignore_globs.clear();
        PublicSettings {
            ui: PublicUiSettings {
                theme: self.ui.theme,
                diff_view: self.ui.diff_view,
                agent_finish_sound: self.ui.agent_finish_sound,
            },
            sandbox_backend: self.sandbox_backend,
            docker_network: self.docker_network,
            dockerfile: self.dockerfile.clone(),
            sandbox_memory_mb: self.sandbox_memory_mb,
            sandbox_cpus: self.sandbox_cpus,
            sandbox_tmpfs_mb: self.sandbox_tmpfs_mb,
            sandbox_display: self.sandbox_display.clone(),
            sandbox_gpu: self.sandbox_gpu,
            exec_timeout_ms: self.exec_timeout_ms,
            worktree_root: self.worktree_root.clone(),
            ignore_globs: self.ignore_globs.clone(),
            function_plugins: PublicFunctionPlugins {
                firecrawl: PublicFirecrawlSettings {
                    enabled: self.function_plugins.firecrawl.enabled,
                    url: self.function_plugins.firecrawl.url.clone(),
                    has_api_key: !self.function_plugins.firecrawl.api_key.is_empty()
                        || firecrawl_api_key.is_some(),
                },
                ask_user: PublicAskUserSettings {
                    enabled: self.function_plugins.ask_user.enabled,
                },
                browser: PublicBrowserSettings {
                    enabled: self.function_plugins.browser.enabled,
                },
            },
            skills: PublicSkillsSettings {
                enabled: self.skills.enabled,
                allow_editing: self.skills.allow_editing,
                skills: Vec::new(),
            },
            ai: PublicAiSettings {
                enabled: self.ai.enabled,
                providers: self
                    .ai
                    .providers
                    .iter()
                    .map(|provider| PublicProvider {
                        id: provider.id.clone(),
                        name: provider.name.clone(),
                        base_url: provider.base_url.clone(),
                        has_key: !provider.api_key.is_empty() || ai_key.is_some(),
                        models: provider.models.clone(),
                    })
                    .collect(),
                preferred_model: self
                    .ai
                    .preferred_model
                    .clone()
                    .or_else(|| first_model_ref(&self.ai.providers)),
            },
            review,
            audit,
            commit: self.commit.clone(),
            agent: self.agent.public(),
            reviewer: self.reviewer.public(),
            auditor: self.auditor.public(),
            gitlab: PublicGitLab {
                base_url: self.gitlab.base_url.clone(),
                has_token: !self.gitlab.token.is_empty() || gitlab_token.is_some(),
            },
            github: PublicGitHub {
                base_url: self.github.base_url.clone(),
                has_token: !self.github.token.is_empty() || github_token.is_some(),
            },
            forge: self.forge,
        }
    }

    /// Public settings with the on-disk skill list merged in.
    pub fn public_with_skills(&self, skills: Vec<PublicSkill>) -> PublicSettings {
        let mut public = self.public();
        public.skills.skills = skills;
        public
    }

    pub fn provider_by_id(&self, id: &str) -> Option<&StoredProvider> {
        self.ai.providers.iter().find(|provider| provider.id == id)
    }

    fn preferred_provider(&self) -> Option<&StoredProvider> {
        if let Some(preferred) = &self.ai.preferred_model
            && let Some(provider) = self.provider_by_id(&preferred.provider_id)
        {
            return Some(provider);
        }
        self.ai.providers.first()
    }

    /// Resolve a provider and model, returning a clone with the selected
    /// model's id and limits filled into the runtime fields.
    pub fn resolve_provider_model(
        &self,
        id: Option<&str>,
        model_id: Option<&str>,
    ) -> Option<StoredProvider> {
        let provider = match id {
            Some(id) => self
                .provider_by_id(id)
                .or_else(|| self.preferred_provider()),
            None => self.preferred_provider(),
        }?;
        let preferred_for_provider = self
            .ai
            .preferred_model
            .as_ref()
            .filter(|preferred| preferred.provider_id == provider.id)
            .map(|preferred| preferred.model_id.as_str());
        let selected = model_id
            .and_then(|wanted| {
                provider
                    .models
                    .iter()
                    .find(|model| model.id == wanted && !model.id.trim().is_empty())
            })
            .or_else(|| {
                preferred_for_provider.and_then(|wanted| {
                    provider
                        .models
                        .iter()
                        .find(|model| model.id == wanted && !model.id.trim().is_empty())
                })
            })
            .or_else(|| {
                provider
                    .models
                    .iter()
                    .find(|model| !model.id.trim().is_empty())
            });
        let mut resolved = provider.clone();
        resolved.model = selected.map(|model| model.id.clone()).unwrap_or_default();
        resolved.context_window = selected.map(|model| model.context_window).unwrap_or(0);
        resolved.max_tokens = selected.map(|model| model.max_tokens).unwrap_or(0);
        resolved.tool_result_chars = selected.map(|model| model.tool_result_chars).unwrap_or(0);
        Some(resolved)
    }

    /// Resolve an explicit provider id, falling back to the preferred provider.
    pub fn resolve_provider(&self, id: Option<&str>) -> Option<StoredProvider> {
        self.resolve_provider_model(id, None)
    }

    pub fn provider_api_key(&self, provider: &StoredProvider) -> String {
        env_override("CENTOLA_AI_API_KEY", &provider.api_key)
    }

    pub fn gitlab_token(&self) -> String {
        env_override("CENTOLA_GITLAB_TOKEN", &self.gitlab.token)
    }

    pub fn github_token(&self) -> String {
        env_override("CENTOLA_GITHUB_TOKEN", &self.github.token)
    }

    pub fn firecrawl_api_key(&self) -> String {
        env_override(
            "CENTOLA_FIRECRAWL_API_KEY",
            &self.function_plugins.firecrawl.api_key,
        )
    }

    pub fn firecrawl_url(&self) -> String {
        env_override(
            "CENTOLA_FIRECRAWL_URL",
            &self.function_plugins.firecrawl.url,
        )
    }

    /// Reject function plugin settings that cannot be used safely or at all.
    pub fn validate(&self) -> Result<(), String> {
        if self.skills.allow_editing && !self.skills.enabled {
            return Err(
                "Allow agents to edit skills requires Enable skills for the agents".to_owned(),
            );
        }
        let firecrawl = &self.function_plugins.firecrawl;
        if !firecrawl.enabled {
            return Ok(());
        }
        if !self.docker_network {
            return Err(
                "Firecrawl LLM functions require network access; enable Allow network in the container in Settings -> Sandbox"
                    .to_owned(),
            );
        }
        let url = self.firecrawl_url();
        let parsed = reqwest::Url::parse(url.trim())
            .map_err(|_| "Firecrawl URL must be a valid http(s) URL".to_owned())?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err("Firecrawl URL must be a valid http(s) URL".to_owned());
        }
        if !is_local_firecrawl_url(&url) && self.firecrawl_api_key().trim().is_empty() {
            return Err("Enter a Firecrawl API key to enable Firecrawl LLM functions".to_owned());
        }
        Ok(())
    }
}

/// Self-hosted Firecrawl instances on loopback may not require an API key.
pub fn is_local_firecrawl_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host = host
        .trim_end_matches('.')
        .trim_start_matches('[')
        .trim_end_matches(']');
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<std::net::IpAddr>().is_ok_and(|ip| match ip {
        std::net::IpAddr::V4(ip) => ip.is_loopback() || ip.is_unspecified(),
        std::net::IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip
                    .to_ipv4_mapped()
                    .is_some_and(|ip| ip.is_loopback() || ip.is_unspecified())
        }
    })
}

fn env_override(key: &str, stored: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| stored.to_owned())
}

fn strip_trailing_slashes(value: String) -> String {
    value.trim_end_matches('/').to_owned()
}

fn first_model_ref(providers: &[StoredProvider]) -> Option<ModelRef> {
    providers.iter().find_map(|provider| {
        provider
            .models
            .iter()
            .find(|model| !model.id.trim().is_empty())
            .map(|model| ModelRef {
                provider_id: provider.id.clone(),
                model_id: model.id.clone(),
            })
    })
}

fn env_non_empty<F>(env: &mut F, key: &str) -> Option<String>
where
    F: FnMut(&str) -> Option<String>,
{
    env(key).filter(|value| !value.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use git_centola_types::{
        AiSettingsPatch, BrowserPluginPatch, FirecrawlPluginPatch, ForgePreference,
        FunctionPluginsPatch, GitHubPatch, ProviderPatch, ReviewSeverity, SandboxBackend,
        UiSettingsPatch,
    };

    use super::*;

    fn provider_model(id: &str, context_window: u32, max_tokens: u32) -> ProviderModel {
        ProviderModel {
            id: id.to_owned(),
            context_window,
            max_tokens,
            tool_result_chars: 0,
        }
    }

    fn model_ref(provider_id: &str, model_id: &str) -> ModelRef {
        ModelRef {
            provider_id: provider_id.to_owned(),
            model_id: model_id.to_owned(),
        }
    }

    #[test]
    fn missing_file_loads_defaults() {
        let directory = tempfile::tempdir().expect("tempdir");
        let settings = Settings::load_from(directory.path().join("missing.json")).expect("load");
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn default_shell_timeout_is_ten_minutes() {
        let settings = Settings::default();
        assert_eq!(settings.exec_timeout_ms, 600_000);
        assert_eq!(settings.agent.exec_timeout_ms, 600_000);
        assert_eq!(settings.reviewer.exec_timeout_ms, 600_000);
        assert_eq!(settings.auditor.exec_timeout_ms, 600_000);
    }

    #[test]
    fn patch_persists_the_coder_context_budget_percent() {
        let mut settings = Settings::default();
        assert_eq!(
            settings.agent.context_budget_percent,
            git_centola_types::DEFAULT_CONTEXT_BUDGET_PERCENT
        );

        settings.apply_patch(SettingsPatch {
            agent: Some(git_centola_types::AgentSettingsPatch {
                context_budget_percent: Some(75),
                ..Default::default()
            }),
            ..SettingsPatch::default()
        });
        assert_eq!(settings.agent.context_budget_percent, 75);
        assert_eq!(settings.public().agent.context_budget_percent, 75);

        settings.apply_patch(SettingsPatch {
            agent: Some(git_centola_types::AgentSettingsPatch {
                context_budget_percent: Some(0),
                ..Default::default()
            }),
            ..SettingsPatch::default()
        });
        assert_eq!(settings.agent.context_budget_percent, 1);
        settings.apply_patch(SettingsPatch {
            agent: Some(git_centola_types::AgentSettingsPatch {
                context_budget_percent: Some(250),
                ..Default::default()
            }),
            ..SettingsPatch::default()
        });
        assert_eq!(settings.agent.context_budget_percent, 100);
    }

    #[test]
    fn patch_persists_the_coder_instruction_file_setting() {
        let mut settings = Settings::default();
        assert!(
            settings.agent.include_instructions,
            "repository instruction files are included by default"
        );
        assert!(settings.public().agent.include_instructions);

        settings.apply_patch(SettingsPatch {
            agent: Some(git_centola_types::AgentSettingsPatch {
                include_instructions: Some(false),
                ..Default::default()
            }),
            ..SettingsPatch::default()
        });
        assert!(!settings.agent.include_instructions);
        assert!(!settings.public().agent.include_instructions);
        assert!(settings.reviewer.include_instructions);
        assert!(settings.auditor.include_instructions);
    }

    #[test]
    fn patch_persists_the_coder_web_interface_settings() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        let mut settings = Settings::default();
        assert!(!settings.agent.web_enabled);
        assert_eq!(settings.agent.web_bind_ip.to_string(), "127.0.0.1");
        assert_eq!(settings.agent.web_port, 7070);
        assert!(settings.agent.web_token.is_empty());
        assert!(!settings.public().agent.has_web_token);

        settings.apply_patch(SettingsPatch {
            agent: Some(git_centola_types::AgentSettingsPatch {
                web_enabled: Some(true),
                web_bind_ip: Some("192.168.1.5".parse().expect("ip")),
                web_port: Some(9090),
                web_token: Some("  manual-token  ".to_owned()),
                ..Default::default()
            }),
            ..SettingsPatch::default()
        });
        assert!(settings.agent.web_enabled);
        assert_eq!(settings.agent.web_bind_ip.to_string(), "192.168.1.5");
        assert_eq!(settings.agent.web_port, 9090);
        assert_eq!(settings.agent.web_token, "manual-token");
        assert!(settings.public().agent.web_enabled);
        assert_eq!(settings.public().agent.web_port, 9090);
        assert!(settings.public().agent.has_web_token);
        let serialized = serde_json::to_string(&settings.public()).expect("serialize");
        assert!(!serialized.contains("manual-token"), "{serialized}");

        // Blank tokens leave the saved token untouched, and port 0 is not a
        // selectable listening port; the reviewer and auditor settings are
        // unaffected.
        settings.apply_patch(SettingsPatch {
            agent: Some(git_centola_types::AgentSettingsPatch {
                web_port: Some(0),
                web_token: Some("   ".to_owned()),
                ..Default::default()
            }),
            ..SettingsPatch::default()
        });
        assert_eq!(settings.agent.web_port, 9090);
        assert_eq!(settings.agent.web_token, "manual-token");
        assert!(!settings.reviewer.web_enabled);
        assert!(!settings.auditor.web_enabled);

        settings.save_to(&path).expect("save");
        let mut loaded = Settings::load_from(&path).expect("load");
        assert!(loaded.agent.web_enabled);
        assert_eq!(loaded.agent.web_bind_ip.to_string(), "192.168.1.5");
        assert_eq!(loaded.agent.web_port, 9090);
        assert_eq!(loaded.agent.web_token, "manual-token");

        // Regenerating replaces the stored token and it survives another load.
        loaded.apply_patch(SettingsPatch {
            agent: Some(git_centola_types::AgentSettingsPatch {
                web_token: Some("regenerated-token".to_owned()),
                ..Default::default()
            }),
            ..SettingsPatch::default()
        });
        assert_eq!(loaded.agent.web_token, "regenerated-token");
        loaded.save_to(&path).expect("save");
        let reloaded = Settings::load_from(&path).expect("reload");
        assert_eq!(reloaded.agent.web_token, "regenerated-token");
    }

    #[test]
    fn ai_features_default_to_enabled_and_round_trip() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        let mut settings = Settings::default();
        assert!(settings.ai.enabled);
        assert!(settings.public().ai.enabled);

        settings.apply_patch(SettingsPatch {
            ai: Some(AiSettingsPatch {
                enabled: Some(false),
                ..AiSettingsPatch::default()
            }),
            ..SettingsPatch::default()
        });
        settings.save_to(&path).expect("save");

        let loaded = Settings::load_from(&path).expect("load");
        assert!(!loaded.ai.enabled);
        assert!(!loaded.public().ai.enabled);
    }

    #[test]
    fn sandbox_backend_defaults_and_round_trips() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        let mut settings = Settings::default();
        assert_eq!(settings.sandbox_backend, SandboxBackend::Auto);
        assert_eq!(settings.sandbox_memory_mb, DEFAULT_SANDBOX_MEMORY_MB);
        assert_eq!(settings.sandbox_cpus, DEFAULT_SANDBOX_CPUS);
        assert_eq!(settings.sandbox_tmpfs_mb, DEFAULT_SANDBOX_TMPFS_MB);
        assert_eq!(settings.sandbox_display, DEFAULT_SANDBOX_DISPLAY);
        assert!(!settings.sandbox_gpu);

        assert!(settings.dockerfile.contains("shellcheck"));
        settings.apply_patch(SettingsPatch {
            sandbox_backend: Some(SandboxBackend::WslContainer),
            docker_network: Some(true),
            dockerfile: Some("FROM custom-image".to_owned()),
            sandbox_memory_mb: Some(8192),
            sandbox_cpus: Some(4),
            sandbox_tmpfs_mb: Some(1024),
            sandbox_display: Some("1280X720".to_owned()),
            sandbox_gpu: Some(true),
            ..SettingsPatch::default()
        });
        settings.save_to(&path).expect("save");

        let loaded = Settings::load_from(&path).expect("load");
        assert_eq!(loaded.sandbox_backend, SandboxBackend::WslContainer);
        assert!(loaded.docker_network);
        assert_eq!(loaded.dockerfile, "FROM custom-image");
        assert_eq!(loaded.sandbox_memory_mb, 8192);
        assert_eq!(loaded.sandbox_cpus, 4);
        assert_eq!(loaded.sandbox_tmpfs_mb, 1024);
        assert_eq!(loaded.sandbox_display, "1280x720");
        assert!(loaded.sandbox_gpu);
    }

    #[test]
    fn settings_without_a_sandbox_backend_default_to_auto() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        fs::write(
            &path,
            br#"{"agent":{"dockerfile":"FROM debian:stable-slim"}}"#,
        )
        .expect("write");

        let settings = Settings::load_from(&path).expect("load");
        assert_eq!(settings.sandbox_backend, SandboxBackend::Auto);
    }

    #[test]
    fn configs_without_ai_enabled_stay_enabled() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        fs::write(&path, br#"{"ai":{"providers":[]}}"#).expect("write");

        let settings = Settings::load_from(&path).expect("load");
        assert!(settings.ai.enabled);
    }

    #[test]
    fn corrupt_file_falls_back_to_defaults_and_is_preserved() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        fs::write(&path, b"{ not json").expect("write");

        let settings = Settings::load_from(&path).expect("load defaults");
        assert_eq!(settings, Settings::default());
        assert!(!path.exists());

        let preserved = fs::read_dir(directory.path())
            .expect("read dir")
            .filter_map(Result::ok)
            .any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("config.json.broken-")
            });
        assert!(preserved, "broken config should be preserved");
    }

    #[test]
    fn patch_persists_the_theme() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        let mut settings = Settings::default();

        settings.apply_patch(SettingsPatch {
            ui: Some(UiSettingsPatch {
                theme: Some(Theme::Nord),
                ..UiSettingsPatch::default()
            }),
            ..SettingsPatch::default()
        });
        settings.save_to(&path).expect("save");

        let loaded = Settings::load_from(&path).expect("load");
        assert_eq!(loaded.ui.theme, Theme::Nord);

        settings.apply_patch(SettingsPatch {
            theme: Some(Theme::Dracula),
            ..SettingsPatch::default()
        });
        settings.save_to(&path).expect("save");

        let loaded = Settings::load_from(&path).expect("load");
        assert_eq!(loaded.ui.theme, Theme::Dracula);
    }

    #[test]
    fn patch_persists_the_diff_view() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        let mut settings = Settings::default();

        settings.apply_patch(SettingsPatch {
            ui: Some(UiSettingsPatch {
                diff_view: Some(DiffView::Split),
                ..UiSettingsPatch::default()
            }),
            ..SettingsPatch::default()
        });
        settings.save_to(&path).expect("save");

        let loaded = Settings::load_from(&path).expect("load");
        assert_eq!(loaded.ui.diff_view, DiffView::Split);
        assert_eq!(loaded.public().ui.diff_view, DiffView::Split);
    }

    #[test]
    fn patch_persists_the_agent_finish_sound() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        let mut settings = Settings::default();
        assert!(!settings.public().ui.agent_finish_sound);

        settings.apply_patch(SettingsPatch {
            ui: Some(UiSettingsPatch {
                agent_finish_sound: Some(true),
                ..UiSettingsPatch::default()
            }),
            ..SettingsPatch::default()
        });
        assert!(settings.ui.agent_finish_sound);
        assert!(settings.public().ui.agent_finish_sound);
        settings.save_to(&path).expect("save");

        let loaded = Settings::load_from(&path).expect("load");
        assert!(loaded.ui.agent_finish_sound);
    }

    #[test]
    fn round_trips_settings() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        let mut settings = Settings {
            ui: UiSettings {
                theme: Theme::Dark,
                diff_view: DiffView::Split,
                agent_finish_sound: true,
                recent_repos: vec![PathBuf::from("/tmp/repo")],
            },
            ..Settings::default()
        };
        settings.forge = ForgePreference::GitLab;
        settings.review.comment_prefix = "[AI] ".to_owned();

        settings.save_to(&path).expect("save");
        let loaded = Settings::load_from(&path).expect("load");
        assert_eq!(loaded, settings);
    }

    #[test]
    fn patch_preserves_omitted_secrets() {
        let mut settings = Settings::default();
        settings.apply_patch(SettingsPatch {
            ai: Some(AiSettingsPatch {
                enabled: None,
                providers: Some(vec![ProviderPatch {
                    id: Some("p1".to_owned()),
                    name: Some("OpenAI".to_owned()),
                    base_url: Some("https://api.openai.com/v1/".to_owned()),
                    models: Some(vec![provider_model("gpt-test", 8192, 1024)]),
                    api_key: Some("secret".to_owned()),
                }]),
                preferred_model: Some(Some(model_ref("p1", "gpt-test"))),
            }),
            github: Some(GitHubPatch {
                token: Some("gh-secret".to_owned()),
                ..GitHubPatch::default()
            }),
            ..SettingsPatch::default()
        });

        assert_eq!(
            settings.ai.providers[0].base_url,
            "https://api.openai.com/v1"
        );
        assert_eq!(settings.ai.providers[0].api_key, "secret");
        assert_eq!(
            settings.ai.providers[0].models,
            vec![provider_model("gpt-test", 8192, 1024)]
        );
        assert_eq!(settings.github.token, "gh-secret");

        settings.apply_patch(SettingsPatch {
            ai: Some(AiSettingsPatch {
                enabled: None,
                providers: Some(vec![ProviderPatch {
                    id: Some("p1".to_owned()),
                    name: Some("Renamed".to_owned()),
                    ..ProviderPatch::default()
                }]),
                preferred_model: None,
            }),
            github: Some(GitHubPatch::default()),
            ..SettingsPatch::default()
        });

        assert_eq!(settings.ai.providers[0].name, "Renamed");
        assert_eq!(settings.ai.providers[0].api_key, "secret");
        assert_eq!(
            settings.ai.providers[0].base_url,
            "https://api.openai.com/v1"
        );
        assert_eq!(settings.github.token, "gh-secret");
        assert_eq!(
            settings.ai.preferred_model,
            Some(model_ref("p1", "gpt-test"))
        );
    }

    #[test]
    fn patch_can_clear_secrets_and_replaces_review_rule() {
        let mut settings = Settings::default();
        settings.ai.providers.push(StoredProvider {
            id: "p1".to_owned(),
            api_key: "secret".to_owned(),
            ..StoredProvider::default()
        });
        settings.ai.preferred_model = Some(model_ref("p1", "gpt-test"));
        settings.gitlab.token = "gl-secret".to_owned();
        settings.review.severity_threshold = ReviewSeverity::Info;

        settings.apply_patch(SettingsPatch {
            ai: Some(AiSettingsPatch {
                enabled: None,
                providers: Some(vec![ProviderPatch {
                    id: Some("p1".to_owned()),
                    api_key: Some(String::new()),
                    ..ProviderPatch::default()
                }]),
                preferred_model: None,
            }),
            gitlab: Some(git_centola_types::GitLabPatch {
                token: Some(String::new()),
                ..git_centola_types::GitLabPatch::default()
            }),
            review: Some(git_centola_types::ReviewRulePatch {
                severity_threshold: Some(ReviewSeverity::Error),
                max_comments: Some(5),
                suggest_changes: Some(true),
                ..git_centola_types::ReviewRulePatch::default()
            }),
            ..SettingsPatch::default()
        });

        assert!(settings.ai.providers[0].api_key.is_empty());
        assert!(settings.gitlab.token.is_empty());
        assert_eq!(settings.review.severity_threshold, ReviewSeverity::Error);
        assert_eq!(settings.review.max_comments, 5);
        assert!(settings.review.suggest_changes);
    }

    #[test]
    fn partial_rule_patches_preserve_other_fields() {
        let mut settings = Settings::default();
        let original_review = settings.review.clone();
        let original_ignore_globs = settings.ignore_globs.clone();
        let original_commit = settings.commit.clone();

        settings.apply_patch(SettingsPatch {
            review: Some(git_centola_types::ReviewRulePatch {
                max_comments: Some(7),
                ..git_centola_types::ReviewRulePatch::default()
            }),
            commit: Some(git_centola_types::CommitRulePatch {
                max_diff_chars: Some(999),
                ..git_centola_types::CommitRulePatch::default()
            }),
            ..SettingsPatch::default()
        });

        assert_eq!(settings.review.max_comments, 7);
        assert_eq!(settings.review.instructions, original_review.instructions);
        assert_eq!(settings.ignore_globs, original_ignore_globs);
        assert_eq!(settings.commit.max_diff_chars, 999);
        assert_eq!(settings.commit.instructions, original_commit.instructions);
        assert_eq!(
            settings.commit.include_history,
            original_commit.include_history
        );
    }

    #[test]
    fn nested_ui_theme_takes_precedence_over_legacy_theme() {
        let mut settings = Settings::default();
        settings.apply_patch(SettingsPatch {
            ui: Some(git_centola_types::UiSettingsPatch {
                theme: Some(Theme::Nord),
                diff_view: None,
                agent_finish_sound: None,
            }),
            theme: Some(Theme::Dracula),
            ..SettingsPatch::default()
        });
        assert_eq!(settings.ui.theme, Theme::Nord);
    }

    #[test]
    fn new_providers_get_ids_and_preferred_model_defaults_to_first() {
        let mut settings = Settings::default();
        settings.apply_patch(SettingsPatch {
            ai: Some(AiSettingsPatch {
                enabled: None,
                providers: Some(vec![ProviderPatch {
                    name: Some("First".to_owned()),
                    models: Some(vec![
                        provider_model("first-model", 8192, 1024),
                        provider_model("second-model", 16384, 2048),
                    ]),
                    ..ProviderPatch::default()
                }]),
                preferred_model: None,
            }),
            ..SettingsPatch::default()
        });

        assert_eq!(settings.ai.providers[0].id, "p1");
        assert_eq!(
            settings.ai.preferred_model,
            Some(model_ref("p1", "first-model"))
        );
    }

    #[test]
    fn models_without_persisted_limits_resolve_unlimited() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        // A config written before the limits existed has neither field.
        let legacy = serde_json::json!({
            "ai": {
                "providers": [{
                    "id": "p1",
                    "name": "Local",
                    "base_url": "http://localhost:11434/v1",
                    "models": [{ "id": "llama", "context_window": 8192 }],
                }],
                "preferred_model": { "provider_id": "p1", "model_id": "llama" },
            }
        });
        std::fs::write(&path, legacy.to_string()).expect("write");

        let settings = Settings::load_from(&path).expect("load");
        assert_eq!(settings.ai.providers[0].models[0].max_tokens, 0);
        assert_eq!(settings.ai.providers[0].models[0].tool_result_chars, 0);

        let resolved = settings.resolve_provider(None).expect("provider");
        assert_eq!(resolved.model, "llama");
        assert_eq!(resolved.context_window, 8192);
        assert_eq!(resolved.max_tokens, 0);
        assert_eq!(resolved.tool_result_chars, 0);
    }

    #[test]
    fn resolve_provider_model_selects_requested_model_and_limits() {
        let mut settings = Settings::default();
        settings.apply_patch(SettingsPatch {
            ai: Some(AiSettingsPatch {
                enabled: None,
                providers: Some(vec![ProviderPatch {
                    id: Some("p1".to_owned()),
                    name: Some("Local".to_owned()),
                    models: Some(vec![
                        provider_model("small", 4096, 512),
                        ProviderModel {
                            tool_result_chars: 4096,
                            ..provider_model("large", 32768, 4096)
                        },
                    ]),
                    ..ProviderPatch::default()
                }]),
                preferred_model: Some(Some(model_ref("p1", "small"))),
            }),
            ..SettingsPatch::default()
        });

        let preferred = settings
            .resolve_provider_model(None, None)
            .expect("provider");
        assert_eq!(preferred.model, "small");
        assert_eq!(preferred.context_window, 4096);
        assert_eq!(preferred.max_tokens, 512);
        assert_eq!(preferred.tool_result_chars, 0);

        let selected = settings
            .resolve_provider_model(Some("p1"), Some("large"))
            .expect("provider");
        assert_eq!(selected.model, "large");
        assert_eq!(selected.context_window, 32768);
        assert_eq!(selected.max_tokens, 4096);
        assert_eq!(selected.tool_result_chars, 4096);

        let fallback = settings
            .resolve_provider_model(Some("p1"), Some("missing"))
            .expect("provider");
        assert_eq!(fallback.model, "small");
    }

    #[test]
    fn all_agents_share_the_default_dockerfile_with_auditor_tools() {
        let mut settings = Settings::default();
        assert!(settings.dockerfile.contains("shellcheck"));
        assert!(settings.dockerfile.contains("yamllint"));
        settings.apply_patch(SettingsPatch {
            dockerfile: Some("FROM shared-image".to_owned()),
            ..SettingsPatch::default()
        });
        assert_eq!(settings.dockerfile, "FROM shared-image");
        assert_eq!(settings.public().dockerfile, "FROM shared-image");
    }

    #[test]
    fn public_settings_mask_secrets_and_honor_env() {
        let mut settings = Settings::default();
        settings.ai.providers.push(StoredProvider {
            id: "p1".to_owned(),
            api_key: "stored".to_owned(),
            ..StoredProvider::default()
        });
        settings.ai.preferred_model = Some(model_ref("p1", "gpt-test"));
        settings.gitlab.token = "stored-gl".to_owned();

        let public = settings.public_with_env(|key| match key {
            "CENTOLA_GITHUB_TOKEN" => Some("env-gh".to_owned()),
            _ => None,
        });
        assert!(public.ai.providers[0].has_key);
        assert!(public.gitlab.has_token);
        assert!(public.github.has_token);

        let serialized = serde_json::to_string(&public).expect("serialize");
        assert!(!serialized.contains("stored"));
        assert!(!serialized.contains("stored-gl"));
    }
    #[test]
    fn browser_plugin_defaults_off_and_round_trips() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        let mut settings = Settings::default();
        assert!(!settings.function_plugins.browser.enabled);
        assert!(!settings.public().function_plugins.browser.enabled);
        settings.apply_patch(SettingsPatch {
            function_plugins: Some(FunctionPluginsPatch {
                browser: Some(BrowserPluginPatch {
                    enabled: Some(true),
                }),
                ..FunctionPluginsPatch::default()
            }),
            ..SettingsPatch::default()
        });
        assert!(settings.function_plugins.browser.enabled);
        assert!(settings.validate().is_ok());
        settings.save_to(&path).expect("save");
        let mut loaded = Settings::load_from(&path).expect("load");
        assert!(loaded.function_plugins.browser.enabled);
        assert!(loaded.public().function_plugins.browser.enabled);
        loaded.apply_patch(SettingsPatch {
            function_plugins: Some(FunctionPluginsPatch {
                browser: Some(BrowserPluginPatch { enabled: None }),
                ..FunctionPluginsPatch::default()
            }),
            ..SettingsPatch::default()
        });
        assert!(loaded.function_plugins.browser.enabled);
    }

    #[test]
    fn firecrawl_plugin_defaults_round_trips_and_preserves_secret() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        let mut settings = Settings::default();
        assert!(!settings.function_plugins.firecrawl.enabled);
        assert!(!settings.function_plugins.browser.enabled);
        assert_eq!(
            settings.function_plugins.firecrawl.url,
            git_centola_types::DEFAULT_FIRECRAWL_URL
        );
        settings.apply_patch(SettingsPatch {
            function_plugins: Some(FunctionPluginsPatch {
                firecrawl: Some(FirecrawlPluginPatch {
                    enabled: Some(true),
                    url: Some("http://localhost:3002/".to_owned()),
                    api_key: Some("fc-secret".to_owned()),
                }),
                ask_user: None,
                browser: None,
            }),
            docker_network: Some(true),
            ..SettingsPatch::default()
        });
        assert_eq!(
            settings.function_plugins.firecrawl.url,
            "http://localhost:3002"
        );
        assert_eq!(settings.function_plugins.firecrawl.api_key, "fc-secret");
        settings.save_to(&path).expect("save");

        let loaded = Settings::load_from(&path).expect("load");
        assert!(loaded.function_plugins.firecrawl.enabled);
        assert_eq!(
            loaded.function_plugins.firecrawl.url,
            "http://localhost:3002"
        );
        assert_eq!(loaded.function_plugins.firecrawl.api_key, "fc-secret");
        let public = loaded.public();
        assert!(public.function_plugins.firecrawl.enabled);
        assert!(public.function_plugins.firecrawl.has_api_key);
        let serialized = serde_json::to_string(&public).expect("serialize");
        assert!(!serialized.contains("fc-secret"));
        let debug = format!("{loaded:?}");
        assert!(!debug.contains("fc-secret"));

        settings.apply_patch(SettingsPatch {
            function_plugins: Some(FunctionPluginsPatch {
                firecrawl: Some(FirecrawlPluginPatch {
                    enabled: Some(true),
                    url: Some("".to_owned()),
                    api_key: None,
                }),
                ask_user: None,
                browser: None,
            }),
            ..SettingsPatch::default()
        });
        assert_eq!(
            settings.function_plugins.firecrawl.url,
            "http://localhost:3002"
        );
        assert_eq!(settings.function_plugins.firecrawl.api_key, "fc-secret");
    }

    #[test]
    fn firecrawl_plugin_validation_requires_network_url_and_key() {
        let mut settings = Settings::default();
        settings.apply_patch(SettingsPatch {
            function_plugins: Some(FunctionPluginsPatch {
                firecrawl: Some(FirecrawlPluginPatch {
                    enabled: Some(true),
                    url: Some("not-a-url".to_owned()),
                    api_key: Some("key".to_owned()),
                }),
                ask_user: None,
                browser: None,
            }),
            ..SettingsPatch::default()
        });
        assert!(settings.validate().unwrap_err().contains("network"));

        settings.docker_network = true;
        assert!(settings.validate().unwrap_err().contains("URL"));

        settings.function_plugins.firecrawl.url =
            git_centola_types::DEFAULT_FIRECRAWL_URL.to_owned();
        settings.function_plugins.firecrawl.api_key.clear();
        assert!(settings.validate().unwrap_err().contains("API key"));

        settings.function_plugins.firecrawl.url = "http://localhost:3002".to_owned();
        assert!(settings.validate().is_ok());

        settings.function_plugins.firecrawl.url = "http://127.0.0.1:3002".to_owned();
        assert!(settings.validate().is_ok());

        settings.function_plugins.firecrawl.url = "http://[::1]:3002".to_owned();
        assert!(settings.validate().is_ok());

        settings.function_plugins.firecrawl.url =
            git_centola_types::DEFAULT_FIRECRAWL_URL.to_owned();
        settings.function_plugins.firecrawl.api_key = "key".to_owned();
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn firecrawl_local_url_detection() {
        for url in [
            "http://localhost:3002",
            "https://localhost",
            "http://127.0.0.1:3002",
            "http://[::1]:3002",
            "http://[::ffff:127.0.0.1]:3002",
            "http://0.0.0.0:3002",
        ] {
            assert!(is_local_firecrawl_url(url), "{url}");
        }
        for url in [
            "https://api.firecrawl.dev",
            "http://192.168.1.20:3002",
            "http://example.com",
            "not-a-url",
            "ftp://localhost",
        ] {
            assert!(!is_local_firecrawl_url(url), "{url}");
        }
    }

    #[test]
    fn public_settings_honor_firecrawl_env_key() {
        let settings = Settings::default();
        let public = settings.public_with_env(|key| {
            (key == "CENTOLA_FIRECRAWL_API_KEY").then(|| "env-fc".to_owned())
        });
        assert!(public.function_plugins.firecrawl.has_api_key);
        let serialized = serde_json::to_string(&public).expect("serialize");
        assert!(!serialized.contains("env-fc"));
    }
    #[test]
    fn skills_patch_defaults_off_and_editing_implies_enabled() {
        let mut settings = Settings::default();
        assert!(!settings.skills.enabled);
        assert!(!settings.skills.allow_editing);

        settings.apply_patch(SettingsPatch {
            skills: Some(SkillsPatch {
                enabled: Some(true),
                allow_editing: Some(true),
            }),
            ..SettingsPatch::default()
        });
        assert!(settings.skills.enabled);
        assert!(settings.skills.allow_editing);
        assert!(settings.validate().is_ok());

        settings.apply_patch(SettingsPatch {
            skills: Some(SkillsPatch {
                enabled: Some(false),
                allow_editing: None,
            }),
            ..SettingsPatch::default()
        });
        assert!(!settings.skills.enabled);
        assert!(settings.skills.allow_editing);
        // Editing without exposing the tools is a configuration warning, not
        // a way to enable editing on its own.
        assert!(settings.validate().unwrap_err().contains("skills"));

        settings.apply_patch(SettingsPatch {
            skills: Some(SkillsPatch {
                enabled: None,
                allow_editing: Some(false),
            }),
            ..SettingsPatch::default()
        });
        assert!(!settings.skills.allow_editing);
        assert!(settings.validate().is_ok());

        let mut invalid = Settings::default();
        invalid.skills.allow_editing = true;
        assert!(invalid.validate().unwrap_err().contains("skills"));
    }

    #[test]
    fn public_settings_merge_installed_skills() {
        let settings = Settings::default();
        let skills = vec![PublicSkill {
            id: "review".to_owned(),
            name: "Review".to_owned(),
            description: "Review code".to_owned(),
            enabled: true,
            source: "local".to_owned(),
            bytes: 10,
        }];
        let public = settings.public_with_skills(skills.clone());
        assert_eq!(public.skills.skills, skills);
        assert!(!public.skills.enabled);
    }
}

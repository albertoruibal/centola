use crate::is_false;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewSeverity {
    #[default]
    Info,
    Warning,
    Error,
}

/// Files excluded from AI review, AI audit, and file watching by default.
pub fn default_ignore_globs() -> Vec<String> {
    vec![
        "**/dist/**".to_owned(),
        "**/node_modules/**".to_owned(),
        "**/*.lock".to_owned(),
        "**/*.min.js".to_owned(),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewRule {
    pub instructions: String,
    pub comment_prefix: String,
    pub severity_threshold: ReviewSeverity,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore_globs: Vec<String>,
    pub max_comments: u32,
    pub batch_by_file: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub suggest_changes: bool,
}

/// Allocate the next free `pN` provider id.
pub fn next_provider_id<'a>(existing: impl IntoIterator<Item = &'a str>) -> String {
    let ids: Vec<&str> = existing.into_iter().collect();
    let mut index = 1usize;
    loop {
        let candidate = format!("p{index}");
        if !ids.contains(&candidate.as_str()) {
            return candidate;
        }
        index += 1;
    }
}

impl Default for ReviewRule {
    fn default() -> Self {
        Self {
            instructions: "You are a careful senior reviewer. Focus on correctness, security, and \
                           maintainability. Point to concrete lines and explain the risk. Avoid \
                           style nitpicks unless they hide a bug."
                .to_owned(),
            comment_prefix: String::new(),
            severity_threshold: ReviewSeverity::Info,
            ignore_globs: Vec::new(),
            max_comments: 0,
            batch_by_file: true,
            suggest_changes: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitRule {
    pub instructions: String,
    pub include_history: bool,
    pub max_diff_chars: u32,
}

impl Default for CommitRule {
    fn default() -> Self {
        Self {
            instructions: "Write a clear, conventional commit message for the staged changes. Use \
                           the imperative mood in the subject line, keep it under 72 characters, \
                           and add a short body only when the change needs explaining. Describe \
                           what changed and why."
                .to_owned(),
            include_history: true,
            max_diff_chars: 12_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AuditRule {
    pub instructions: String,
    pub severity_threshold: crate::agent::auditor::AuditSeverity,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore_globs: Vec<String>,
    pub max_findings: u32,
    pub batch_by_file: bool,
}

impl Default for AuditRule {
    fn default() -> Self {
        Self {
            instructions: "You are a thorough security auditor. Focus on exploitable vulnerabilities, \
                           authentication and authorization flaws, injection, insecure deserialization, \
                           path traversal, unsafe command execution, credential exposure, weak cryptography, \
                           dependency and supply-chain risk, and unsafe configuration. Report only \
                           issues you can substantiate with concrete evidence. Avoid speculative or \
                           style-only findings."
                .to_owned(),
            severity_threshold: crate::agent::auditor::AuditSeverity::Info,
            ignore_globs: Vec::new(),
            max_findings: 0,
            batch_by_file: true,
        }
    }
}

/// Default sandbox image with the `bash` and `timeout` the sandbox preflights,
/// common build, review, and text tools, and the Auditor's static, secret, and
/// configuration scanners (`bandit`, `checksec`, `cppcheck`, `flawfinder`,
/// `git-secrets`, `gitleaks`, `graudit`, `lua-check`, `shellcheck`,
/// `yamllint`). Commented examples install an X11 display with a light window
/// manager (for GUI tools, the browser tool plugin, and the VNC viewer tab),
/// Chromium, and the Rust, Java, and Node toolchains for customizing the
/// image. Dependency/CVE databases are not baked in; use an explicit
/// network-enabled run or a custom image with an offline database.
pub const DEFAULT_SANDBOX_MEMORY_MB: u64 = 4096;
pub const DEFAULT_SANDBOX_CPUS: u32 = 2;
pub const DEFAULT_SANDBOX_TMPFS_MB: u64 = 5120;
pub const DEFAULT_EXEC_TIMEOUT_MS: u64 = 600_000;
/// Default X11 display resolution started by Xvfb inside every sandbox
/// container, as `WIDTHxHEIGHT`.
pub const DEFAULT_SANDBOX_DISPLAY: &str = "1920x1080";

/// Fallback resolution when a configured display value is unparsable.
pub const DEFAULT_SANDBOX_DISPLAY_SIZE: (u32, u32) = (1920, 1080);

/// Parse a `WIDTHxHEIGHT` display resolution, e.g. `1920x1080`. Rejects values
/// that are not two positive integers in a sane range.
pub fn parse_sandbox_display(value: &str) -> Option<(u32, u32)> {
    let value = value.trim().to_ascii_lowercase();
    let (width, height) = value.split_once('x')?;
    let width = width.trim().parse::<u32>().ok()?;
    let height = height.trim().parse::<u32>().ok()?;
    if !(SANDBOX_DISPLAY_RANGE.0..=SANDBOX_DISPLAY_RANGE.1).contains(&width)
        || !(SANDBOX_DISPLAY_RANGE.0..=SANDBOX_DISPLAY_RANGE.1).contains(&height)
    {
        return None;
    }
    Some((width, height))
}

const SANDBOX_DISPLAY_RANGE: (u32, u32) = (320, 16_384);

/// Normalize a display resolution to `WIDTHxHEIGHT`, falling back to the
/// default when the value cannot be parsed.
pub fn normalize_sandbox_display(value: &str) -> String {
    let (width, height) = parse_sandbox_display(value).unwrap_or(DEFAULT_SANDBOX_DISPLAY_SIZE);
    format!("{width}x{height}")
}

pub const DEFAULT_DOCKERFILE: &str = r#"FROM debian:stable-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
    bash build-essential ca-certificates curl diffutils file git jq patch \
    procps python3 ripgrep sed \
 && rm -rf /var/lib/apt/lists/*

# X11 display and light window manager (uncomment to install; the sandbox then
# starts Xvfb on :99 and openbox, and x11vnc on port 5900 for the VNC viewer
# tab in Settings -> AI coder, published on a unique loopback port on the host)
# ENV DISPLAY=:99
# RUN apt-get update && apt-get install -y --no-install-recommends \
#       xvfb openbox x11vnc \
#  && rm -rf /var/lib/apt/lists/*

# Security audit tools (static, secret, and configuration scanners)
RUN apt-get update && apt-get install -y --no-install-recommends \
    bandit checksec cppcheck flawfinder git-secrets gitleaks graudit lua-check \
    shellcheck yamllint \
 && rm -rf /var/lib/apt/lists/*

# Rust toolchain (uncomment to install via rustup)
# ENV RUSTUP_HOME=/usr/local/rustup \
#     CARGO_HOME=/usr/local/cargo \
#     PATH=/usr/local/cargo/bin:$PATH
# RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
#       | sh -s -- -y --no-modify-path \
#  && chmod -R a+rwX /usr/local/cargo /usr/local/rustup

# Java (uncomment to install)
# RUN apt-get update && apt-get install -y --no-install-recommends \
#       default-jdk-headless \
#  && rm -rf /var/lib/apt/lists/*

# Node.js (uncomment to install)
# RUN curl -fsSL https://deb.nodesource.com/setup_lts.x | bash - \
#  && apt-get install -y --no-install-recommends nodejs \
#  && rm -rf /var/lib/apt/lists/*

# Chromium for the browser tool plugin (uncomment to install; headless unless the VNC viewer is enabled)
# RUN apt-get update && apt-get install -y --no-install-recommends \
#       chromium fonts-liberation \
#  && rm -rf /var/lib/apt/lists/*
"#;

pub const AUDIT_DOCKERFILE: &str = DEFAULT_DOCKERFILE;
pub const REVIEWER_DOCKERFILE: &str = DEFAULT_DOCKERFILE;
pub const DEFAULT_FIRECRAWL_URL: &str = "https://api.firecrawl.dev";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxBackend {
    #[default]
    Auto,
    Docker,
    AppleContainer,
    WslContainer,
}

impl SandboxBackend {
    pub const ALL: [SandboxBackend; 4] = [
        SandboxBackend::Auto,
        SandboxBackend::Docker,
        SandboxBackend::AppleContainer,
        SandboxBackend::WslContainer,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SandboxBackend::Auto => "Automatic",
            SandboxBackend::Docker => "Docker",
            SandboxBackend::AppleContainer => "Apple container",
            SandboxBackend::WslContainer => "WSL container",
        }
    }
}

/// Default maximum share of the model context window the coder may fill.
pub const DEFAULT_CONTEXT_BUDGET_PERCENT: u32 = 50;

/// Default for [`AgentSettings::include_instructions`]: repository
/// instruction files are included in the coder system prompt.
pub const DEFAULT_INCLUDE_INSTRUCTIONS: bool = true;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSettings {
    pub exec_timeout_ms: u64,
    pub question_timeout_ms: u64,
    /// Maximum share of the model context window the coder may fill, 1–100.
    pub context_budget_percent: u32,
    /// Include repository instruction files (AGENTS.md, CLAUDE.md, GEMINI.md,
    /// .cursorrules, and similar) from the worktree root in the coder system
    /// prompt. Enabled by default.
    pub include_instructions: bool,
    /// Show the VNC viewer tab on coder sessions and publish each sandbox's
    /// VNC server on a unique loopback port.
    pub vnc_enabled: bool,
    /// Serve the browser-based Centola Coder interface while the desktop app
    /// is running.
    pub web_enabled: bool,
    /// Address the coder web interface binds to. Defaults to loopback.
    pub web_bind_ip: IpAddr,
    /// Port the coder web interface listens on.
    pub web_port: u16,
    /// Access token required by the coder web interface. Empty means no token
    /// has been set yet; it is kept across restarts.
    pub web_token: String,
    /// Parent directory for scratch worktrees; `None` =
    /// `$XDG_STATE_HOME/centola/worktrees` (default
    /// `~/.local/state/centola/worktrees`).
    pub worktree_root: Option<PathBuf>,
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            exec_timeout_ms: DEFAULT_EXEC_TIMEOUT_MS,
            question_timeout_ms: 0,
            context_budget_percent: DEFAULT_CONTEXT_BUDGET_PERCENT,
            include_instructions: DEFAULT_INCLUDE_INSTRUCTIONS,
            vnc_enabled: false,
            web_enabled: false,
            web_bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            web_port: 7070,
            web_token: String::new(),
            worktree_root: None,
        }
    }
}

impl std::fmt::Debug for AgentSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSettings")
            .field("exec_timeout_ms", &self.exec_timeout_ms)
            .field("question_timeout_ms", &self.question_timeout_ms)
            .field("context_budget_percent", &self.context_budget_percent)
            .field("include_instructions", &self.include_instructions)
            .field("vnc_enabled", &self.vnc_enabled)
            .field("web_enabled", &self.web_enabled)
            .field("web_bind_ip", &self.web_bind_ip)
            .field("web_port", &self.web_port)
            .field("web_token", &"<redacted>")
            .field("worktree_root", &self.worktree_root)
            .finish()
    }
}

impl AgentSettings {
    /// The settings as exposed to the UI, with the web token masked.
    pub fn public(&self) -> PublicAgentSettings {
        PublicAgentSettings {
            exec_timeout_ms: self.exec_timeout_ms,
            question_timeout_ms: self.question_timeout_ms,
            context_budget_percent: self.context_budget_percent,
            include_instructions: self.include_instructions,
            vnc_enabled: self.vnc_enabled,
            web_enabled: self.web_enabled,
            web_bind_ip: self.web_bind_ip,
            web_port: self.web_port,
            has_web_token: !self.web_token.trim().is_empty(),
            worktree_root: self.worktree_root.clone(),
        }
    }
}

/// The agent settings with the coder web access token masked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PublicAgentSettings {
    pub exec_timeout_ms: u64,
    pub question_timeout_ms: u64,
    pub context_budget_percent: u32,
    pub include_instructions: bool,
    pub vnc_enabled: bool,
    pub web_enabled: bool,
    pub web_bind_ip: IpAddr,
    pub web_port: u16,
    /// Whether an access token is saved for the coder web interface.
    pub has_web_token: bool,
    pub worktree_root: Option<PathBuf>,
}

impl Default for PublicAgentSettings {
    fn default() -> Self {
        AgentSettings::default().public()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSettingsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exec_timeout_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question_timeout_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_budget_percent: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_instructions: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vnc_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_bind_ip: Option<IpAddr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_token: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    pub worktree_root: Option<Option<PathBuf>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForgeKind {
    GitLab,
    GitHub,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForgePreference {
    #[default]
    Auto,
    GitLab,
    GitHub,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffView {
    #[default]
    Unified,
    Split,
}

impl DiffView {
    pub fn label(self) -> &'static str {
        match self {
            DiffView::Unified => "Unified",
            DiffView::Split => "Split",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
    Midnight,
    Dracula,
    Nord,
    Gruvbox,
    Solarized,
    Phosphor,
    TokyoNight,
    Catppuccin,
    OneDark,
    Monokai,
    RosePine,
    Everforest,
    Synthwave,
    AyuDark,
}

impl Theme {
    pub const ALL: [Theme; 17] = [
        Theme::System,
        Theme::Light,
        Theme::Dark,
        Theme::Midnight,
        Theme::Dracula,
        Theme::Nord,
        Theme::Gruvbox,
        Theme::Solarized,
        Theme::Phosphor,
        Theme::TokyoNight,
        Theme::Catppuccin,
        Theme::OneDark,
        Theme::Monokai,
        Theme::RosePine,
        Theme::Everforest,
        Theme::Synthwave,
        Theme::AyuDark,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiModelInfo {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeInfo {
    pub kind: ForgeKind,
    pub label: String,
    pub short_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderModel {
    pub id: String,
    pub context_window: u32,
    /// Output token cap per reply. `0` (the default) means unlimited: the
    /// request omits `max_tokens` and the server decides.
    #[serde(default)]
    pub max_tokens: u32,
    /// Character cap for each tool result fed back to the model. `0` (the
    /// default) means unlimited: the agent falls back to a context-sized cap.
    #[serde(default)]
    pub tool_result_chars: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRef {
    pub provider_id: String,
    pub model_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PublicProvider {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub has_key: bool,
    pub models: Vec<ProviderModel>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PublicAiSettings {
    pub enabled: bool,
    pub providers: Vec<PublicProvider>,
    pub preferred_model: Option<ModelRef>,
}

impl PublicAiSettings {
    /// Whether a model reference exists in the configured catalog.
    pub fn has_model(&self, reference: &ModelRef) -> bool {
        self.providers.iter().any(|provider| {
            provider.id == reference.provider_id
                && provider
                    .models
                    .iter()
                    .any(|model| model.id == reference.model_id && !model.id.trim().is_empty())
        })
    }

    /// The preferred model, or the first configured model when none is set.
    pub fn effective_preferred_model(&self) -> Option<ModelRef> {
        if let Some(reference) = self.preferred_model.as_ref()
            && self.has_model(reference)
        {
            return Some(reference.clone());
        }
        self.providers.iter().find_map(|provider| {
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

    pub fn provider_for(&self, provider_id: &str) -> Option<&PublicProvider> {
        self.providers
            .iter()
            .find(|provider| provider.id == provider_id)
    }

    pub fn model_label(&self, reference: &ModelRef) -> String {
        match self.provider_for(&reference.provider_id) {
            Some(provider) => format!("{} / {}", provider.name, reference.model_id),
            None => reference.model_id.clone(),
        }
    }

    /// AI features are enabled and at least one model is configured.
    pub fn is_configured(&self) -> bool {
        self.enabled && self.effective_preferred_model().is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicGitLab {
    pub base_url: String,
    pub has_token: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicGitHub {
    pub base_url: String,
    pub has_token: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PublicUiSettings {
    pub theme: Theme,
    pub diff_view: DiffView,
    pub agent_finish_sound: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicFirecrawlSettings {
    pub enabled: bool,
    pub url: String,
    pub has_api_key: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicAskUserSettings {
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicBrowserSettings {
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicFunctionPlugins {
    pub firecrawl: PublicFirecrawlSettings,
    pub ask_user: PublicAskUserSettings,
    pub browser: PublicBrowserSettings,
}

/// A stored skill as exposed to the UI. The body is omitted; it is fetched on
/// demand with [`Command::GetSkill`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PublicSkill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub source: String,
    pub bytes: usize,
}

/// A skill together with its `SKILL.md` body.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PublicSkillDocument {
    pub id: String,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub source: String,
    pub body: String,
}

/// Skills are stored on disk, so the public view carries only the switches;
/// the list of skills comes from [`Command::ListSkills`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PublicSkillsSettings {
    pub enabled: bool,
    pub allow_editing: bool,
    pub skills: Vec<PublicSkill>,
}

/// A skill set that can be downloaded from a known repository.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillRepositoryInfo {
    pub id: String,
    pub name: String,
    pub url: String,
    pub branch: String,
    pub description: String,
}

/// Outcome of installing one skill repository.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillInstallReport {
    pub repository: String,
    pub installed: Vec<String>,
    pub skipped: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PublicSettings {
    pub ui: PublicUiSettings,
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
    pub function_plugins: PublicFunctionPlugins,
    pub skills: PublicSkillsSettings,
    pub ai: PublicAiSettings,
    pub review: ReviewRule,
    pub audit: AuditRule,
    pub commit: CommitRule,
    pub agent: PublicAgentSettings,
    pub reviewer: PublicAgentSettings,
    pub auditor: PublicAgentSettings,
    pub gitlab: PublicGitLab,
    pub github: PublicGitHub,
    pub forge: ForgePreference,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewRulePatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment_prefix: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity_threshold: Option<ReviewSeverity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_comments: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch_by_file: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggest_changes: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AuditRulePatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity_threshold: Option<crate::agent::auditor::AuditSeverity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_findings: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch_by_file: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitRulePatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_history: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_diff_chars: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ui: Option<UiSettingsPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sandbox_backend: Option<SandboxBackend>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub docker_network: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dockerfile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sandbox_memory_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sandbox_cpus: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sandbox_tmpfs_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sandbox_display: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sandbox_gpu: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exec_timeout_ms: Option<u64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    pub worktree_root: Option<Option<PathBuf>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignore_globs: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub function_plugins: Option<FunctionPluginsPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skills: Option<SkillsPatch>,
    /// Legacy alias for `ui.theme`; ignored when `ui.theme` is present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai: Option<AiSettingsPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<ReviewRulePatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audit: Option<AuditRulePatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitRulePatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentSettingsPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<AgentSettingsPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auditor: Option<AgentSettingsPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gitlab: Option<GitLabPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github: Option<GitHubPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forge: Option<ForgePreference>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettingsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_view: Option<DiffView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_finish_sound: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettingsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub providers: Option<Vec<ProviderPatch>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    pub preferred_model: Option<Option<ModelRef>>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// Omitted preserves the stored secret; an explicit empty string clears it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub models: Option<Vec<ProviderModel>>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitLabPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitHubPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FirecrawlPluginPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AskUserPluginPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserPluginPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FunctionPluginsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub firecrawl: Option<FirecrawlPluginPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask_user: Option<AskUserPluginPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<BrowserPluginPatch>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_editing: Option<bool>,
}

const REDACTED: &str = "<redacted>";

impl std::fmt::Debug for ProviderPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderPatch")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| REDACTED))
            .field("models", &self.models)
            .finish()
    }
}

impl std::fmt::Debug for GitLabPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitLabPatch")
            .field("base_url", &self.base_url)
            .field("token", &self.token.as_ref().map(|_| REDACTED))
            .finish()
    }
}

impl std::fmt::Debug for GitHubPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHubPatch")
            .field("base_url", &self.base_url)
            .field("token", &self.token.as_ref().map(|_| REDACTED))
            .finish()
    }
}

impl std::fmt::Debug for FirecrawlPluginPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FirecrawlPluginPatch")
            .field("enabled", &self.enabled)
            .field("url", &self.url)
            .field("api_key", &self.api_key.as_ref().map(|_| REDACTED))
            .finish()
    }
}

fn double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_coder_image_installs_review_tools() {
        assert!(DEFAULT_DOCKERFILE.starts_with("FROM debian:stable-slim\n"));
        for tool in [
            "bandit",
            "build-essential",
            "checksec",
            "cppcheck",
            "diffutils",
            "file",
            "flawfinder",
            "git",
            "git-secrets",
            "gitleaks",
            "graudit",
            "jq",
            "lua-check",
            "patch",
            "procps",
            "python3",
            "ripgrep",
            "sed",
            "shellcheck",
            "yamllint",
        ] {
            assert!(DEFAULT_DOCKERFILE.contains(tool), "missing {tool}");
        }
        assert!(DEFAULT_DOCKERFILE.contains("# Security audit tools"));
        assert!(DEFAULT_DOCKERFILE.contains("# Rust toolchain (uncomment to install via rustup)"));
        assert!(DEFAULT_DOCKERFILE.contains("# Java (uncomment to install)"));
        assert!(DEFAULT_DOCKERFILE.contains("# Node.js (uncomment to install)"));
        assert!(DEFAULT_DOCKERFILE.contains("# Chromium for the browser tool plugin"));
        assert!(DEFAULT_DOCKERFILE.contains("#       chromium fonts-liberation"));
        assert!(DEFAULT_DOCKERFILE.contains("# X11 display and light window manager"));
        assert!(DEFAULT_DOCKERFILE.contains("# ENV DISPLAY=:99"));
        assert!(DEFAULT_DOCKERFILE.contains("#       xvfb openbox x11vnc"));
        assert_eq!(DEFAULT_SANDBOX_TMPFS_MB, 5120);
    }

    #[test]
    fn sandbox_display_parses_normalizes_and_defaults_to_1920x1080() {
        assert_eq!(DEFAULT_SANDBOX_DISPLAY, "1920x1080");
        assert_eq!(parse_sandbox_display("1920x1080"), Some((1920, 1080)));
        assert_eq!(parse_sandbox_display(" 1280X720 "), Some((1280, 720)));
        assert_eq!(parse_sandbox_display("1280*720"), None);
        assert_eq!(parse_sandbox_display("1280x"), None);
        assert_eq!(parse_sandbox_display(""), None);
        assert_eq!(parse_sandbox_display("0x1080"), None);
        assert_eq!(parse_sandbox_display("100x100"), None);
        assert_eq!(parse_sandbox_display("1920x1080x24"), None);
        assert_eq!(normalize_sandbox_display(" 1280X720 "), "1280x720");
        assert_eq!(normalize_sandbox_display("bogus"), "1920x1080");

        let patch = SettingsPatch {
            sandbox_display: Some("2560x1440".to_owned()),
            ..SettingsPatch::default()
        };
        let encoded = serde_json::to_string(&patch).expect("serialize");
        assert_eq!(encoded, r#"{"sandbox_display":"2560x1440"}"#);
        let decoded: SettingsPatch = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded.sandbox_display.as_deref(), Some("2560x1440"));
    }

    #[test]
    fn instruction_setting_defaults_to_enabled_and_round_trips_through_the_agent_patch() {
        let settings = AgentSettings::default();
        assert!(
            settings.include_instructions,
            "repository instruction files are included by default"
        );
        assert!(
            DEFAULT_INCLUDE_INSTRUCTIONS,
            "the include-instructions default constant is true"
        );
        let patch = AgentSettingsPatch {
            include_instructions: Some(false),
            ..AgentSettingsPatch::default()
        };
        let encoded = serde_json::to_string(&patch).expect("serialize");
        assert_eq!(encoded, r#"{"include_instructions":false}"#);
        let decoded: AgentSettingsPatch = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded.include_instructions, Some(false));
    }

    #[test]
    fn vnc_setting_round_trips_through_the_agent_patch() {
        let settings = AgentSettings::default();
        assert!(!settings.vnc_enabled, "the VNC tab is opt-in");
        let patch = AgentSettingsPatch {
            vnc_enabled: Some(true),
            ..AgentSettingsPatch::default()
        };
        let encoded = serde_json::to_string(&patch).expect("serialize");
        assert_eq!(encoded, r#"{"vnc_enabled":true}"#);
        let decoded: AgentSettingsPatch = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded.vnc_enabled, Some(true));
    }

    #[test]
    fn web_interface_setting_round_trips_through_the_agent_patch() {
        let settings = AgentSettings::default();
        assert!(!settings.web_enabled, "the web interface is opt-in");
        assert_eq!(settings.web_bind_ip.to_string(), "127.0.0.1");
        assert_eq!(settings.web_port, 7070);
        assert!(settings.web_token.is_empty());
        assert!(!settings.public().has_web_token);
        let patch = AgentSettingsPatch {
            web_enabled: Some(true),
            web_bind_ip: Some("0.0.0.0".parse().expect("ip")),
            web_port: Some(8080),
            ..AgentSettingsPatch::default()
        };
        let encoded = serde_json::to_string(&patch).expect("serialize");
        assert_eq!(
            encoded,
            r#"{"web_enabled":true,"web_bind_ip":"0.0.0.0","web_port":8080}"#
        );
        let decoded: AgentSettingsPatch = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded.web_enabled, Some(true));
        assert_eq!(decoded.web_bind_ip, Some("0.0.0.0".parse().expect("ip")));
        assert_eq!(decoded.web_port, Some(8080));
        assert_eq!(decoded.web_token, None);

        let with_token = AgentSettingsPatch {
            web_token: Some("secret-token".to_owned()),
            ..AgentSettingsPatch::default()
        };
        let encoded = serde_json::to_string(&with_token).expect("serialize");
        assert_eq!(encoded, r#"{"web_token":"secret-token"}"#);
        let decoded: AgentSettingsPatch = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded.web_token.as_deref(), Some("secret-token"));

        let saved = AgentSettings {
            web_token: "secret-token".to_owned(),
            ..AgentSettings::default()
        };
        let public = saved.public();
        assert!(public.has_web_token);
        let serialized = serde_json::to_string(&public).expect("serialize");
        assert!(!serialized.contains("secret-token"), "{serialized}");
        assert!(!format!("{saved:?}").contains("secret-token"));
    }

    #[test]
    fn default_image_documents_x11_and_a_light_window_manager() {
        // The X11 + window manager block is opt-in: the base image installs
        // none of the X11 tools until the block is uncommented.
        let install_lines = DEFAULT_DOCKERFILE
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n");
        for tool in ["xvfb", "x11vnc", "openbox"] {
            assert!(!install_lines.contains(tool), "{tool}: {install_lines}");
        }
        // Uncommenting it installs Xvfb, a light window manager, and x11vnc,
        // and exports the display the sandbox starts them on.
        assert!(DEFAULT_DOCKERFILE.contains("# X11 display and light window manager"));
        assert!(DEFAULT_DOCKERFILE.contains("# ENV DISPLAY=:99"));
        assert!(DEFAULT_DOCKERFILE.contains("#       xvfb openbox x11vnc"));
    }

    #[test]
    fn default_patch_round_trip_is_a_no_op() {
        let encoded = serde_json::to_string(&SettingsPatch::default()).expect("serialize");
        assert_eq!(encoded, "{}");
        let decoded: SettingsPatch = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded, SettingsPatch::default());
    }

    #[test]
    fn skills_patch_leaves_omitted_fields_untouched() {
        let decoded: SkillsPatch =
            serde_json::from_str(r#"{"enabled":true}"#).expect("deserialize");
        assert_eq!(decoded.enabled, Some(true));
        assert_eq!(decoded.allow_editing, None);

        let encoded = serde_json::to_string(&decoded).expect("serialize");
        assert_eq!(encoded, r#"{"enabled":true}"#);
        let default = SkillsPatch::default();
        assert_eq!(default.enabled, None);
        assert_eq!(default.allow_editing, None);
    }

    #[test]
    fn clearing_preferred_model_still_round_trips_as_null() {
        let patch = AiSettingsPatch {
            preferred_model: Some(None),
            ..AiSettingsPatch::default()
        };
        let encoded = serde_json::to_string(&patch).expect("serialize");
        assert!(encoded.contains("\"preferred_model\":null"), "{encoded}");
        let decoded: AiSettingsPatch = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded.preferred_model, Some(None));
    }

    fn model(id: &str, context_window: u32, max_tokens: u32) -> ProviderModel {
        ProviderModel {
            id: id.to_owned(),
            context_window,
            max_tokens,
            tool_result_chars: 0,
        }
    }

    #[test]
    fn provider_model_limits_default_to_unlimited() {
        let decoded: ProviderModel =
            serde_json::from_str(r#"{"id":"m","context_window":8192}"#).expect("deserialize");
        assert_eq!(decoded.max_tokens, 0);
        assert_eq!(decoded.tool_result_chars, 0);

        let explicit: ProviderModel = serde_json::from_str(
            r#"{"id":"m","context_window":8192,"max_tokens":2048,"tool_result_chars":4096}"#,
        )
        .expect("deserialize");
        assert_eq!(explicit.max_tokens, 2048);
        assert_eq!(explicit.tool_result_chars, 4096);
    }

    #[test]
    fn provider_models_round_trip_unlimited_limits() {
        let models = vec![model("m", 8192, 0)];
        let encoded = serde_json::to_string(&models).expect("serialize");
        let decoded: Vec<ProviderModel> = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded, models);
        assert_eq!(decoded[0].max_tokens, 0);
        assert_eq!(decoded[0].tool_result_chars, 0);
    }

    fn provider(id: &str, model_ids: &[&str]) -> PublicProvider {
        PublicProvider {
            id: id.to_owned(),
            name: id.to_owned(),
            base_url: "http://localhost:11434/v1".to_owned(),
            has_key: false,
            models: model_ids
                .iter()
                .map(|model_id| model(model_id, 8192, 1024))
                .collect(),
        }
    }

    fn ai(providers: Vec<PublicProvider>, preferred: Option<(&str, &str)>) -> PublicAiSettings {
        PublicAiSettings {
            enabled: true,
            providers,
            preferred_model: preferred.map(|(provider_id, model_id)| ModelRef {
                provider_id: provider_id.to_owned(),
                model_id: model_id.to_owned(),
            }),
        }
    }

    #[test]
    fn ai_is_not_configured_without_a_model() {
        let mut disabled = ai(vec![provider("a", &["model"])], None);
        disabled.enabled = false;
        assert!(!disabled.is_configured());
        assert!(!ai(Vec::new(), None).is_configured());
        assert!(!ai(vec![provider("a", &[""])], None).is_configured());
        assert!(!ai(vec![provider("a", &["   "])], None).is_configured());
    }

    #[test]
    fn ai_is_configured_with_any_configured_model() {
        assert!(ai(vec![provider("a", &["model"])], None).is_configured());
        assert!(ai(vec![provider("a", &["model"])], Some(("a", "model"))).is_configured());
    }

    #[test]
    fn ai_prefers_the_selected_model_with_a_first_model_fallback() {
        let providers = vec![
            provider("a", &["first", "second"]),
            provider("b", &["third"]),
        ];
        let with_preference = ai(providers.clone(), Some(("a", "second")));
        assert_eq!(
            with_preference.effective_preferred_model(),
            Some(ModelRef {
                provider_id: "a".to_owned(),
                model_id: "second".to_owned(),
            })
        );
        let missing = ai(providers.clone(), Some(("a", "missing")));
        assert_eq!(
            missing.effective_preferred_model(),
            Some(ModelRef {
                provider_id: "a".to_owned(),
                model_id: "first".to_owned(),
            })
        );
        let empty_first = ai(vec![provider("a", &[""]), provider("b", &["third"])], None);
        assert_eq!(
            empty_first.effective_preferred_model(),
            Some(ModelRef {
                provider_id: "b".to_owned(),
                model_id: "third".to_owned(),
            })
        );
        let none = ai(vec![provider("a", &[""])], None);
        assert!(!none.is_configured());
    }
}

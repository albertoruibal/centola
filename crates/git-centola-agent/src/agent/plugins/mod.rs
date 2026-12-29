use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::agent::sandbox::Sandbox;
use crate::agent::tools::ToolDefinition;
use crate::config::Settings;
use crate::error::BackendError;

/// Runtime context a plugin call can use beyond the raw arguments. The browser
/// plugin drives Chromium in the run's sandbox, and the skills plugin reads
/// skills from the run's repository checkout.
#[derive(Clone, Copy)]
pub struct PluginContext<'a> {
    pub sandbox: Option<&'a Sandbox>,
    pub exec_timeout_ms: u64,
    pub workspace_root: Option<&'a Path>,
}

mod ask_user;
mod browser;
mod firecrawl;
mod skills;

pub use ask_user::AskUserPlugin;
pub use browser::BrowserPlugin;
pub use firecrawl::FirecrawlPlugin;
pub use skills::SkillsPlugin;

type PluginFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub(super) fn required_string<'a>(args: &'a Value, key: &str) -> Result<&'a str, BackendError> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| BackendError::InvalidInput(format!("missing {key}")))
}

/// A host-side function plugin exposed to sandboxed agent harnesses when it is
/// enabled in the sandbox settings.
pub trait FunctionPlugin: Send + Sync {
    fn id(&self) -> &'static str;
    fn requires_network(&self) -> bool {
        false
    }
    fn tool_definitions(&self) -> Vec<ToolDefinition>;
    fn execute<'a>(
        &'a self,
        name: &'a str,
        args: &'a Value,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, Result<Option<String>, BackendError>>;
    /// Like [`FunctionPlugin::execute`] but with the run's sandbox context.
    /// Plugins that do not need the sandbox keep the default delegation.
    fn execute_in<'a>(
        &'a self,
        name: &'a str,
        args: &'a Value,
        cancel: &'a CancellationToken,
        _context: PluginContext<'a>,
    ) -> PluginFuture<'a, Result<Option<String>, BackendError>> {
        self.execute(name, args, cancel)
    }
}

/// The enabled function plugins for one run. The collection is built from
/// current settings at start/resume time and is never serialized, so plugin
/// secrets stay in memory.
#[derive(Clone, Default)]
pub struct FunctionPlugins {
    plugins: Vec<Arc<dyn FunctionPlugin>>,
    definitions: Vec<ToolDefinition>,
    native: Vec<Value>,
    tokens: usize,
    by_name: HashMap<String, usize>,
}

impl std::fmt::Debug for FunctionPlugins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FunctionPlugins")
            .field(
                "plugins",
                &self
                    .plugins
                    .iter()
                    .map(|plugin| plugin.id())
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl FunctionPlugins {
    pub fn resolve(
        settings: &Settings,
        network_allowed: bool,
        skills_dir: &Path,
    ) -> Result<Self, BackendError> {
        let mut plugins: Vec<Arc<dyn FunctionPlugin>> = Vec::new();
        if settings.function_plugins.firecrawl.enabled {
            plugins.push(Arc::new(FirecrawlPlugin::from_settings(
                settings,
                network_allowed,
            )?));
        }
        if let Some(plugin) = SkillsPlugin::from_settings(settings, skills_dir) {
            plugins.push(Arc::new(plugin));
        }
        if let Some(plugin) = AskUserPlugin::from_settings(settings) {
            plugins.push(Arc::new(plugin));
        }
        if let Some(plugin) = BrowserPlugin::from_settings(settings) {
            plugins.push(Arc::new(plugin));
        }
        Ok(Self::from_plugins(plugins))
    }

    /// Resolve optional plugins for an agent run. A misconfigured optional
    /// plugin is skipped with a warning instead of blocking unrelated agents.
    /// Each plugin is resolved independently so one bad plugin (for example a
    /// missing Firecrawl API key) never hides the others.
    pub fn resolve_lenient(settings: &Settings, network_allowed: bool, skills_dir: &Path) -> Self {
        let mut plugins: Vec<Arc<dyn FunctionPlugin>> = Vec::new();
        if settings.function_plugins.firecrawl.enabled {
            match FirecrawlPlugin::from_settings(settings, network_allowed) {
                Ok(plugin) => plugins.push(Arc::new(plugin)),
                Err(error) => eprintln!("Centola: firecrawl plugin disabled: {error}"),
            }
        }
        if let Some(plugin) = SkillsPlugin::from_settings(settings, skills_dir) {
            plugins.push(Arc::new(plugin));
        }
        if let Some(plugin) = AskUserPlugin::from_settings(settings) {
            plugins.push(Arc::new(plugin));
        }
        if let Some(plugin) = BrowserPlugin::from_settings(settings) {
            plugins.push(Arc::new(plugin));
        }
        Self::from_plugins(plugins)
    }

    /// Drop the named plugins from this collection. The reviewer and auditor
    /// batch harnesses cannot pause for a human answer, so `ask_user` must not
    /// reach them even when the coding-agent plugin is enabled.
    pub fn without(self, ids: &[&str]) -> Self {
        let mut dropped = false;
        let kept: Vec<Arc<dyn FunctionPlugin>> = self
            .plugins
            .iter()
            .filter(|plugin| {
                if ids.contains(&plugin.id()) {
                    dropped = true;
                    false
                } else {
                    true
                }
            })
            .cloned()
            .collect();
        if dropped {
            Self::from_plugins(kept)
        } else {
            self
        }
    }

    fn from_plugins(plugins: Vec<Arc<dyn FunctionPlugin>>) -> Self {
        let mut definitions = Vec::new();
        let mut by_name = HashMap::new();
        for (plugin_index, plugin) in plugins.iter().enumerate() {
            for definition in plugin.tool_definitions() {
                by_name
                    .entry(definition.name.clone())
                    .or_insert(plugin_index);
                definitions.push(definition);
            }
        }
        let native: Vec<Value> = definitions
            .iter()
            .map(ToolDefinition::native_json)
            .collect();
        let tokens = crate::agent::tools::estimate_tokens(
            &serde_json::to_string(&native).unwrap_or_default(),
        );
        Self {
            plugins,
            definitions,
            native,
            tokens,
            by_name,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    pub fn tool_definitions(&self) -> Vec<ToolDefinition> {
        self.definitions.clone()
    }

    pub fn native_tools(&self) -> Vec<Value> {
        self.native.clone()
    }

    pub fn tools_tokens(&self) -> usize {
        self.tokens
    }

    pub fn provides(&self, name: &str) -> bool {
        self.by_name.contains_key(name)
    }

    pub async fn execute(
        &self,
        name: &str,
        args: &Value,
        cancel: &CancellationToken,
    ) -> Result<Option<String>, BackendError> {
        self.execute_with_context(
            name,
            args,
            cancel,
            PluginContext {
                sandbox: None,
                exec_timeout_ms: 0,
                workspace_root: None,
            },
        )
        .await
    }

    pub async fn execute_with_context(
        &self,
        name: &str,
        args: &Value,
        cancel: &CancellationToken,
        context: PluginContext<'_>,
    ) -> Result<Option<String>, BackendError> {
        if let Some(index) = self.by_name.get(name).copied() {
            return self.plugins[index]
                .execute_in(name, args, cancel, context)
                .await;
        }
        Ok(None)
    }

    pub fn requires_network(&self) -> bool {
        self.plugins.iter().any(|plugin| plugin.requires_network())
    }
}

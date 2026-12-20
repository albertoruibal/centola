use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::agent::tools::ToolDefinition;
use crate::config::Settings;
use crate::error::BackendError;

mod firecrawl;

pub use firecrawl::FirecrawlPlugin;

type PluginFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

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
    pub fn resolve(settings: &Settings, network_allowed: bool) -> Result<Self, BackendError> {
        let mut plugins: Vec<Arc<dyn FunctionPlugin>> = Vec::new();
        if settings.function_plugins.firecrawl.enabled {
            let plugin = FirecrawlPlugin::from_settings(settings, network_allowed)?;
            plugins.push(Arc::new(plugin));
        }
        Ok(Self::from_plugins(plugins))
    }

    /// Resolve optional plugins for an agent run. A misconfigured optional
    /// plugin is skipped with a warning instead of blocking unrelated agents.
    pub fn resolve_lenient(settings: &Settings, network_allowed: bool) -> Self {
        match Self::resolve(settings, network_allowed) {
            Ok(plugins) => plugins,
            Err(error) => {
                eprintln!("Centola: optional function plugins disabled: {error}");
                Self::default()
            }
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
        if let Some(index) = self.by_name.get(name).copied() {
            return self.plugins[index].execute(name, args, cancel).await;
        }
        Ok(None)
    }

    pub fn requires_network(&self) -> bool {
        self.plugins.iter().any(|plugin| plugin.requires_network())
    }
}

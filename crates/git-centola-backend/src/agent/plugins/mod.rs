use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::{Value, json};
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
        Ok(Self { plugins })
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    pub fn tool_definitions(&self) -> Vec<ToolDefinition> {
        self.plugins
            .iter()
            .flat_map(|plugin| plugin.tool_definitions())
            .collect()
    }

    pub fn native_tools(&self) -> Vec<Value> {
        self.tool_definitions()
            .into_iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.parameters,
                    }
                })
            })
            .collect()
    }

    pub fn tools_tokens(&self) -> usize {
        let tools = serde_json::to_string(&self.native_tools()).unwrap_or_default();
        crate::agent::tools::estimate_tokens(&tools)
    }

    pub fn provides(&self, name: &str) -> bool {
        self.plugins.iter().any(|plugin| {
            plugin
                .tool_definitions()
                .iter()
                .any(|tool| tool.name == name)
        })
    }

    pub async fn execute(
        &self,
        name: &str,
        args: &Value,
        cancel: &CancellationToken,
    ) -> Result<Option<String>, BackendError> {
        for plugin in &self.plugins {
            if plugin
                .tool_definitions()
                .iter()
                .any(|tool| tool.name == name)
            {
                return plugin.execute(name, args, cancel).await;
            }
        }
        Ok(None)
    }

    pub fn requires_network(&self) -> bool {
        self.plugins.iter().any(|plugin| plugin.requires_network())
    }
}

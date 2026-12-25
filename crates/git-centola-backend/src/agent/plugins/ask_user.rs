use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{FunctionPlugin, PluginFuture};
use crate::agent::tools::ToolDefinition;
use crate::config::Settings;
use crate::error::BackendError;

/// Exposes `ask_user` to the coding agent so it can park the run on a
/// single-choice question to the human instead of guessing. The coder loop owns
/// the parking itself; this plugin only advertises the tool and answers calls
/// made by harnesses that cannot pause.
pub struct AskUserPlugin;

impl std::fmt::Debug for AskUserPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AskUserPlugin").finish()
    }
}

impl AskUserPlugin {
    pub fn new() -> Self {
        Self
    }

    /// Build the plugin from settings when the user enabled it.
    pub fn from_settings(settings: &Settings) -> Option<Self> {
        settings.function_plugins.ask_user.enabled.then(Self::new)
    }
}

impl Default for AskUserPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl FunctionPlugin for AskUserPlugin {
    fn id(&self) -> &'static str {
        "ask_user"
    }

    fn tool_definitions(&self) -> Vec<ToolDefinition> {
        vec![ToolDefinition {
            name: "ask_user".to_owned(),
            description: "Ask the user a single-choice question and wait for the answer; the run pauses until they reply. Ask only when blocked: an ambiguous requirement, an irreversible or destructive choice, or a missing credential. Never ask for permission when the task is already clear. Put the safest or recommended option first."
                .to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string", "description": "The question to ask, in one or two sentences." },
                    "options": {
                        "type": "array",
                        "minItems": 2,
                        "maxItems": 5,
                        "description": "Choices the user can pick from; put the recommended option first.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "label": { "type": "string" },
                                "description": { "type": "string" }
                            },
                            "required": ["label"]
                        }
                    },
                    "allow_free_text": { "type": "boolean", "description": "Allow a typed answer (default true)." }
                },
                "required": ["question", "options"]
            }),
        }]
    }

    fn execute<'a>(
        &'a self,
        name: &'a str,
        _args: &'a Value,
        _cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, Result<Option<String>, BackendError>> {
        Box::pin(async move {
            Ok(match name {
                "ask_user" => Some(
                    "(ask_user is only available to the coding agent, which pauses the run for the answer; decide with the information you have.)"
                        .to_owned(),
                ),
                _ => None,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::plugins::FunctionPlugins;

    fn settings(enabled: bool) -> Settings {
        let mut settings = Settings::default();
        settings.function_plugins.ask_user.enabled = enabled;
        settings
    }

    #[test]
    fn resolves_only_when_enabled() {
        assert!(AskUserPlugin::from_settings(&settings(false)).is_none());
        let plugin = AskUserPlugin::from_settings(&settings(true)).expect("enabled");
        let definitions = plugin.tool_definitions();
        assert_eq!(definitions.len(), 1);
        assert_eq!(definitions[0].name, "ask_user");
        let description = &definitions[0].description;
        assert!(
            description.contains("pauses until they reply"),
            "{description}"
        );
        assert!(
            description.contains("ambiguous requirement"),
            "{description}"
        );
        assert!(
            definitions[0].parameters["properties"]["options"]["minItems"] == 2,
            "{:?}",
            definitions[0].parameters
        );
    }

    #[test]
    fn function_plugins_carry_ask_user_only_when_enabled() {
        let enabled = FunctionPlugins::resolve_lenient(&settings(true), false, &skills_dir());
        assert!(enabled.provides("ask_user"));
        let disabled = FunctionPlugins::resolve_lenient(&settings(false), false, &skills_dir());
        assert!(!disabled.provides("ask_user"));
    }

    #[tokio::test]
    async fn execute_points_non_coder_harnesses_at_the_tool_definition() {
        let plugin = AskUserPlugin::new();
        let cancel = CancellationToken::new();
        let result = plugin
            .execute("ask_user", &json!({}), &cancel)
            .await
            .expect("execute");
        let text = result.expect("fallback text");
        assert!(text.contains("coding agent"), "{text}");
        assert!(
            plugin
                .execute("other", &json!({}), &cancel)
                .await
                .expect("execute")
                .is_none()
        );
    }

    fn skills_dir() -> std::path::PathBuf {
        std::env::temp_dir().join("centola-ask-user-plugin-tests")
    }
}

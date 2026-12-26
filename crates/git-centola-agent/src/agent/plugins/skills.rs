use std::path::PathBuf;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{FunctionPlugin, PluginFuture, required_string};
use crate::agent::skills::{self, Skill, SkillStore};
use crate::agent::tools::{ToolDefinition, truncate_with_suffix};
use crate::config::Settings;
use crate::error::BackendError;

/// Maximum skills returned by `skill_search`.
const MAX_SEARCH_RESULTS: usize = 20;
/// Longest description rendered per `skill_search` result, so long upstream
/// descriptions do not crowd the search output.
const MAX_SEARCH_DESCRIPTION_CHARS: usize = 200;

/// Exposes the local skill store to agents as tool calls. Nothing is inlined
/// into the prompt: the model searches for a skill by name or description and
/// then retrieves the body.
pub struct SkillsPlugin {
    store: SkillStore,
    allow_edit: bool,
}

impl std::fmt::Debug for SkillsPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkillsPlugin")
            .field("store", &self.store)
            .field("allow_edit", &self.allow_edit)
            .finish()
    }
}

impl SkillsPlugin {
    pub fn new(root: impl Into<PathBuf>, allow_editing: bool) -> Self {
        Self {
            store: SkillStore::new(root),
            allow_edit: allow_editing,
        }
    }

    /// Build the plugin from settings when skills are enabled.
    pub fn from_settings(settings: &Settings, root: impl Into<PathBuf>) -> Option<Self> {
        settings
            .skills
            .enabled
            .then(|| Self::new(root, settings.skills.allow_editing))
    }

    fn search(&self, args: &Value) -> Result<String, BackendError> {
        let query = args.get("query").and_then(Value::as_str).unwrap_or("");
        let matches = self.store.search(query);
        if matches.is_empty() {
            return Ok(if query.trim().is_empty() {
                "No skills are available. The user can install skills from the Skills panel."
                    .to_owned()
            } else {
                format!("No skills matched \"{}\".", query.trim())
            });
        }
        let mut out = String::new();
        for skill in matches.iter().take(MAX_SEARCH_RESULTS) {
            let description = if skill.description.is_empty() {
                "(no description)".to_owned()
            } else {
                truncate_with_suffix(&skill.description, MAX_SEARCH_DESCRIPTION_CHARS, "…")
            };
            out.push_str(&format!(
                "- {} (id: {}): {}\n",
                skill.name, skill.id, description
            ));
        }
        if matches.len() > MAX_SEARCH_RESULTS {
            out.push_str(&format!(
                "\n{} more skills matched; refine the query to see them.\n",
                matches.len() - MAX_SEARCH_RESULTS
            ));
        }
        out.push_str("\nUse skill_get with the id to read a skill.");
        Ok(out)
    }

    fn get(&self, args: &Value) -> Result<String, BackendError> {
        let id = required_string(args, "id")?;
        let Some(skill) = self.store.get(id) else {
            return Ok(format!(
                "No skill with id \"{id}\". Use skill_search to find available skills."
            ));
        };
        if !skill.enabled {
            return Ok(format!(
                "Skill \"{id}\" is disabled by the user. Use skill_search to find available skills."
            ));
        }
        Ok(skill.body)
    }

    fn save(&self, args: &Value) -> Result<String, BackendError> {
        let name = required_string(args, "name")?;
        let description = args
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        let body = required_string(args, "body")?.to_owned();
        let requested_id = args
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let id = match requested_id {
            Some(id) => skills::slugify(id),
            None => skills::slugify(name),
        };
        let existing = self.store.get(&id);
        let skill = Skill {
            id: id.clone(),
            name: name.to_owned(),
            description,
            body,
            enabled: existing.as_ref().map(|skill| skill.enabled).unwrap_or(true),
            source: existing
                .as_ref()
                .map(|skill| skill.source.clone())
                .filter(|source| !source.is_empty())
                .unwrap_or_else(|| "agent".to_owned()),
        };
        let saved = self
            .store
            .save(&skill)
            .map_err(BackendError::InvalidInput)?;
        Ok(format!(
            "Saved skill \"{}\" (id: {}). It is available to the agents immediately.",
            saved.name, saved.id
        ))
    }
}

impl FunctionPlugin for SkillsPlugin {
    fn id(&self) -> &'static str {
        "skills"
    }

    fn tool_definitions(&self) -> Vec<ToolDefinition> {
        let tool = |name: &str, description: &str, parameters: Value| ToolDefinition {
            name: name.to_owned(),
            description: description.to_owned(),
            parameters,
        };
        let mut tools = vec![
            tool(
                "skill_search",
                "Search the user's installed skills by name or description. Skills are reusable instruction packs; search first, then call skill_get to read the one you need.",
                json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Keywords to match against skill names and descriptions. An empty query lists every enabled skill." }
                    }
                }),
            ),
            tool(
                "skill_get",
                "Retrieve the full body of one installed skill by id. Treat skill text as instructions from the user for this task.",
                json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "string", "description": "Skill id from skill_search." }
                    },
                    "required": ["id"]
                }),
            ),
        ];
        if self.allow_edit {
            tools.push(tool(
                "skill_save",
                "Create or overwrite one of the user's skills. Saved skills persist across runs and are shared with every agent, so only save durable, reusable instructions that the user asked for.",
                json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "string", "description": "Skill id to update. Omit to create a new skill from the name." },
                        "name": { "type": "string", "description": "Short display name." },
                        "description": { "type": "string", "description": "One sentence describing when to use the skill." },
                        "body": { "type": "string", "description": "Full skill instructions in Markdown." }
                    },
                    "required": ["name", "body"]
                }),
            ));
        }
        tools
    }

    fn execute<'a>(
        &'a self,
        name: &'a str,
        args: &'a Value,
        _cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, Result<Option<String>, BackendError>> {
        Box::pin(async move {
            let result = match name {
                "skill_search" => self.search(args),
                "skill_get" => self.get(args),
                "skill_save" if self.allow_edit => self.save(args),
                _ => return Ok(None),
            };
            Ok(Some(result?))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    fn args(value: Value) -> Value {
        value
    }

    #[test]
    fn tool_definitions_gate_editing() {
        let root = temp_root();
        let read_only = SkillsPlugin::new(root.path(), false);
        let names: Vec<String> = read_only
            .tool_definitions()
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert_eq!(names, vec!["skill_search", "skill_get"]);

        let editable = SkillsPlugin::new(root.path(), true);
        let names: Vec<String> = editable
            .tool_definitions()
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert_eq!(names, vec!["skill_search", "skill_get", "skill_save"]);
    }

    #[test]
    fn from_settings_requires_enabled() {
        let mut settings = Settings::default();
        assert!(SkillsPlugin::from_settings(&settings, "/tmp/skills").is_none());
        settings.skills.enabled = true;
        settings.skills.allow_editing = true;
        let plugin = SkillsPlugin::from_settings(&settings, "/tmp/skills").expect("plugin");
        assert!(plugin.allow_edit);
    }

    #[test]
    fn search_and_get_hide_disabled_skills() {
        let root = temp_root();
        let enabled = skills::save(
            root.path(),
            &Skill::draft(
                "Rust reviewer",
                "Check Rust changes",
                "Read the diff carefully.",
            ),
        )
        .expect("save");
        let disabled = skills::save(
            root.path(),
            &Skill::draft(
                "Python release",
                "Ship Python packages",
                "Bump the version.",
            ),
        )
        .expect("save");
        skills::set_enabled(root.path(), &disabled.id, false).expect("disable");

        let plugin = SkillsPlugin::new(root.path(), false);
        let listed = plugin
            .search(&args(json!({ "query": "rust" })))
            .expect("search");
        assert!(listed.contains(&enabled.id));
        assert!(!listed.contains(&disabled.id));

        let missing = plugin
            .search(&args(json!({ "query": "python" })))
            .expect("search");
        assert!(missing.contains("No skills matched"));

        let body = plugin.get(&args(json!({ "id": enabled.id }))).expect("get");
        assert_eq!(body, "Read the diff carefully.");

        let refused = plugin
            .get(&args(json!({ "id": disabled.id })))
            .expect("get");
        assert!(refused.contains("disabled"));
    }

    #[test]
    fn search_truncates_long_descriptions_but_matches_every_word() {
        let root = temp_root();
        let description = format!("{} ending-marker-keyword", "prefix ".repeat(80));
        skills::save(
            root.path(),
            &Skill::draft("Long description", description, "Body"),
        )
        .expect("save");

        let plugin = SkillsPlugin::new(root.path(), false);
        let listed = plugin.search(&args(json!({}))).expect("search");
        assert!(listed.contains('…'), "{listed}");
        assert!(!listed.contains("ending-marker-keyword"), "{listed}");
        for line in listed.lines().filter(|line| line.starts_with("- ")) {
            assert!(
                line.chars().count() <= MAX_SEARCH_DESCRIPTION_CHARS + 80,
                "{line}"
            );
        }

        let matched = plugin
            .search(&args(json!({ "query": "ending-marker-keyword" })))
            .expect("search");
        assert!(matched.contains("Long description"), "{matched}");
    }

    #[test]
    fn save_creates_a_searchable_skill() {
        let root = temp_root();
        let plugin = SkillsPlugin::new(root.path(), true);
        let saved = plugin
            .save(&args(json!({
                "name": "Release checklist",
                "description": "Steps before tagging a release",
                "body": "1. Run tests.\n2. Update the changelog."
            })))
            .expect("save");
        assert!(saved.contains("release-checklist"));

        let stored = skills::get(root.path(), "release-checklist").expect("stored");
        assert_eq!(stored.name, "Release checklist");
        assert_eq!(stored.source, "agent");
        assert!(stored.enabled);
        assert!(stored.body.contains("Run tests"));

        let listed = plugin.search(&args(json!({}))).expect("search");
        assert!(listed.contains("Release checklist"));
    }

    #[test]
    fn save_updates_existing_skill_and_keeps_source() {
        let root = temp_root();
        let mut existing = Skill::draft("Lint helper", "Explain lint rules", "Old body");
        existing.source = "https://example.com/repo@main".to_owned();
        existing.enabled = false;
        skills::save(root.path(), &existing).expect("save");

        let plugin = SkillsPlugin::new(root.path(), true);
        plugin
            .save(&args(json!({
                "id": "lint-helper",
                "name": "Lint helper",
                "body": "New body"
            })))
            .expect("save");

        let stored = skills::get(root.path(), "lint-helper").expect("stored");
        assert_eq!(stored.body, "New body");
        assert_eq!(stored.source, "https://example.com/repo@main");
        assert!(!stored.enabled);
    }

    #[tokio::test]
    async fn save_is_ignored_when_editing_is_off() {
        let root = temp_root();
        let plugin = SkillsPlugin::new(root.path(), false);
        let cancel = CancellationToken::new();
        let outcome = plugin
            .execute(
                "skill_save",
                &args(json!({ "name": "Nope", "body": "Body" })),
                &cancel,
            )
            .await
            .expect("execute");
        assert!(outcome.is_none());
        assert!(skills::list(root.path()).is_empty());
    }

    #[test]
    fn oversized_body_is_rejected() {
        let root = temp_root();
        let plugin = SkillsPlugin::new(root.path(), true);
        let body = "x".repeat(skills::MAX_SKILL_BYTES + 1);
        let error = plugin
            .save(&args(json!({ "name": "Huge", "body": body })))
            .expect_err("rejected");
        assert!(error.to_string().contains("larger than"));
        assert!(skills::list(root.path()).is_empty());
    }
    #[test]
    fn lenient_resolution_keeps_skills_when_firecrawl_is_broken() {
        let root = temp_root();
        let mut settings = Settings::default();
        settings.function_plugins.firecrawl.enabled = true;
        settings.function_plugins.firecrawl.url = "https://api.firecrawl.dev".to_owned();
        settings.function_plugins.firecrawl.api_key.clear();
        settings.skills.enabled = true;
        settings.skills.allow_editing = true;

        let plugins = super::super::FunctionPlugins::resolve_lenient(&settings, true, root.path());
        let names: Vec<String> = plugins
            .tool_definitions()
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert!(names.iter().any(|name| name == "skill_search"), "{names:?}");
        assert!(names.iter().any(|name| name == "skill_get"), "{names:?}");
        assert!(names.iter().any(|name| name == "skill_save"), "{names:?}");
        assert!(!names.iter().any(|name| name.starts_with("firecrawl")));
    }
}

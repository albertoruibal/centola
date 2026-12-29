use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{FunctionPlugin, PluginContext, PluginFuture, required_string};
use crate::agent::skills::{self, Skill, SkillStore};
use crate::agent::tools::{ToolDefinition, truncate_with_suffix};
use crate::config::Settings;
use crate::error::BackendError;

/// Maximum skills returned by `skill_search`.
const MAX_SEARCH_RESULTS: usize = 20;
/// Longest description rendered per `skill_search` result, so long upstream
/// descriptions do not crowd the search output.
const MAX_SEARCH_DESCRIPTION_CHARS: usize = 200;

/// Exposes installed skills to agents as tool calls. Nothing is inlined into
/// the prompt: the model searches for a skill by name or description and then
/// retrieves the body. Skills in the active repository's `.agents/skills`
/// directory take precedence over the global skill store, and agents add or
/// edit repository skills with the normal repository file tools.
pub struct SkillsPlugin {
    store: SkillStore,
}

impl std::fmt::Debug for SkillsPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkillsPlugin")
            .field("store", &self.store)
            .finish()
    }
}

impl SkillsPlugin {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            store: SkillStore::new(root),
        }
    }

    /// Build the plugin from settings when skills are enabled.
    pub fn from_settings(settings: &Settings, root: impl Into<PathBuf>) -> Option<Self> {
        settings.skills.enabled.then(|| Self::new(root))
    }

    fn search(&self, args: &Value, workspace_root: Option<&Path>) -> Result<String, BackendError> {
        let query = args.get("query").and_then(Value::as_str).unwrap_or("");
        let matches = self.matches(query, workspace_root);
        if matches.is_empty() {
            return Ok(if query.trim().is_empty() {
                "No skills are available. Add skills under .agents/skills in the repository."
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

    fn matches(&self, query: &str, workspace_root: Option<&Path>) -> Vec<Skill> {
        let mut matches = Vec::new();
        let mut shadowed = HashSet::new();
        if let Some(root) = workspace_root {
            let repo_dir = skills::repo_skills_dir(root);
            for skill in skills::list(&repo_dir) {
                shadowed.insert(skill.id);
            }
            matches.extend(skills::search(&repo_dir, query));
        }
        for skill in self.store.search(query) {
            if !shadowed.contains(&skill.id) {
                matches.push(skill);
            }
        }
        matches.sort_by_key(|skill| skill.name.to_lowercase());
        matches
    }

    fn resolve(&self, id: &str, workspace_root: Option<&Path>) -> Option<Skill> {
        if let Some(root) = workspace_root
            && let Some(skill) = skills::get(&skills::repo_skills_dir(root), id)
        {
            return Some(skill);
        }
        self.store.get(id)
    }

    fn get(&self, args: &Value, workspace_root: Option<&Path>) -> Result<String, BackendError> {
        let id = required_string(args, "id")?;
        let Some(skill) = self.resolve(id, workspace_root) else {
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
        vec![
            tool(
                "skill_search",
                "Search installed skills by name or description. Skills are reusable instruction packs; the repository's .agents/skills directory is searched first, then the global store. Search first, then call skill_get to read the one you need.",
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
        ]
    }

    fn execute<'a>(
        &'a self,
        name: &'a str,
        args: &'a Value,
        _cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, Result<Option<String>, BackendError>> {
        self.execute_in(
            name,
            args,
            _cancel,
            PluginContext {
                sandbox: None,
                exec_timeout_ms: 0,
                workspace_root: None,
            },
        )
    }

    fn execute_in<'a>(
        &'a self,
        name: &'a str,
        args: &'a Value,
        _cancel: &'a CancellationToken,
        context: PluginContext<'a>,
    ) -> PluginFuture<'a, Result<Option<String>, BackendError>> {
        Box::pin(async move {
            let result = match name {
                "skill_search" => self.search(args, context.workspace_root),
                "skill_get" => self.get(args, context.workspace_root),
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
    fn tool_definitions_expose_only_read_tools() {
        let root = temp_root();
        let plugin = SkillsPlugin::new(root.path());
        let names: Vec<String> = plugin
            .tool_definitions()
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert_eq!(names, vec!["skill_search", "skill_get"]);
    }

    #[tokio::test]
    async fn execute_in_searches_the_run_worktree_skills() {
        let global = temp_root();
        let repo = temp_root();
        let repo_skills = skills::repo_skills_dir(repo.path());
        skills::save(
            &repo_skills,
            &Skill::draft("Repo skill", "Lives in the repository", "Repo body"),
        )
        .expect("save repo");
        let plugin = SkillsPlugin::new(global.path());
        let cancel = CancellationToken::new();
        let found = plugin
            .execute_in(
                "skill_search",
                &args(json!({ "query": "repo" })),
                &cancel,
                PluginContext {
                    sandbox: None,
                    exec_timeout_ms: 0,
                    workspace_root: Some(repo.path()),
                },
            )
            .await
            .expect("execute")
            .expect("search result");
        assert!(found.contains("repo-skill"), "{found}");
        let body = plugin
            .execute_in(
                "skill_get",
                &args(json!({ "id": "repo-skill" })),
                &cancel,
                PluginContext {
                    sandbox: None,
                    exec_timeout_ms: 0,
                    workspace_root: Some(repo.path()),
                },
            )
            .await
            .expect("execute")
            .expect("get result");
        assert_eq!(body, "Repo body");
    }

    #[test]
    fn from_settings_requires_enabled() {
        let mut settings = Settings::default();
        assert!(SkillsPlugin::from_settings(&settings, "/tmp/skills").is_none());
        settings.skills.enabled = true;
        assert!(SkillsPlugin::from_settings(&settings, "/tmp/skills").is_some());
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

        let plugin = SkillsPlugin::new(root.path());
        let listed = plugin
            .search(&args(json!({ "query": "rust" })), None)
            .expect("search");
        assert!(listed.contains(&enabled.id));
        assert!(!listed.contains(&disabled.id));

        let missing = plugin
            .search(&args(json!({ "query": "python" })), None)
            .expect("search");
        assert!(missing.contains("No skills matched"));

        let body = plugin
            .get(&args(json!({ "id": enabled.id })), None)
            .expect("get");
        assert_eq!(body, "Read the diff carefully.");

        let refused = plugin
            .get(&args(json!({ "id": disabled.id })), None)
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

        let plugin = SkillsPlugin::new(root.path());
        let listed = plugin.search(&args(json!({})), None).expect("search");
        assert!(listed.contains('…'), "{listed}");
        assert!(!listed.contains("ending-marker-keyword"), "{listed}");
        for line in listed.lines().filter(|line| line.starts_with("- ")) {
            assert!(
                line.chars().count() <= MAX_SEARCH_DESCRIPTION_CHARS + 80,
                "{line}"
            );
        }

        let matched = plugin
            .search(&args(json!({ "query": "ending-marker-keyword" })), None)
            .expect("search");
        assert!(matched.contains("Long description"), "{matched}");
    }

    #[test]
    fn repository_skills_are_searched_and_shadow_the_global_store() {
        let global = temp_root();
        let repo = temp_root();
        skills::save(
            global.path(),
            &Skill::draft("Global lint", "Global lint rules", "Global body"),
        )
        .expect("save global");
        skills::save(
            global.path(),
            &Skill::draft("Shared helper", "Global version", "Global shared"),
        )
        .expect("save shared global");
        let repo_skills = skills::repo_skills_dir(repo.path());
        let mut repo_shared =
            Skill::draft("Repo shared helper", "Repository version", "Repo shared");
        repo_shared.id = "shared-helper".to_owned();
        skills::save(&repo_skills, &repo_shared).expect("save shared repo");

        let plugin = SkillsPlugin::new(global.path());
        let listed = plugin
            .search(&args(json!({})), Some(repo.path()))
            .expect("search");
        assert!(listed.contains("Global lint"));
        assert!(listed.contains("Repository version"), "{listed}");
        assert!(!listed.contains("Global version"), "{listed}");

        let shared = plugin
            .get(&args(json!({ "id": "shared-helper" })), Some(repo.path()))
            .expect("get repo");
        assert_eq!(shared, "Repo shared");
        let global_only = plugin
            .get(&args(json!({ "id": "global-lint" })), Some(repo.path()))
            .expect("get global");
        assert_eq!(global_only, "Global body");
    }

    #[test]
    fn disabled_repository_skill_hides_the_global_skill_with_the_same_id() {
        let global = temp_root();
        let repo = temp_root();
        skills::save(
            global.path(),
            &Skill::draft("Shared helper", "Global version", "Global shared"),
        )
        .expect("save global");
        let repo_skills = skills::repo_skills_dir(repo.path());
        skills::save(
            &repo_skills,
            &Skill::draft("Shared helper", "Repo version", "Repo shared"),
        )
        .expect("save repo");
        skills::set_enabled(&repo_skills, "shared-helper", false).expect("disable repo");

        let plugin = SkillsPlugin::new(global.path());
        let listed = plugin
            .search(&args(json!({})), Some(repo.path()))
            .expect("search");
        assert!(!listed.contains("shared-helper"), "{listed}");
        let refused = plugin
            .get(&args(json!({ "id": "shared-helper" })), Some(repo.path()))
            .expect("get");
        assert!(refused.contains("disabled"), "{refused}");
    }

    #[tokio::test]
    async fn skill_save_is_not_a_known_tool() {
        let root = temp_root();
        let plugin = SkillsPlugin::new(root.path());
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
    fn lenient_resolution_keeps_skills_when_firecrawl_is_broken() {
        let root = temp_root();
        let mut settings = Settings::default();
        settings.function_plugins.firecrawl.enabled = true;
        settings.function_plugins.firecrawl.url = "https://api.firecrawl.dev".to_owned();
        settings.function_plugins.firecrawl.api_key.clear();
        settings.skills.enabled = true;

        let plugins = super::super::FunctionPlugins::resolve_lenient(&settings, true, root.path());
        let names: Vec<String> = plugins
            .tool_definitions()
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert!(names.iter().any(|name| name == "skill_search"), "{names:?}");
        assert!(names.iter().any(|name| name == "skill_get"), "{names:?}");
        assert!(!names.iter().any(|name| name == "skill_save"), "{names:?}");
        assert!(!names.iter().any(|name| name.starts_with("firecrawl")));
    }
}

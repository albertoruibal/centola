use git_centola_types::AgentTaskMode;
use serde_json::json;

use crate::agent::harness::common_tool_definitions;
use crate::agent::tools::ToolDefinition;

pub fn tool_definitions(mode: AgentTaskMode) -> Vec<ToolDefinition> {
    let tool = |name: &str, description: &str, parameters: serde_json::Value| ToolDefinition {
        name: name.to_owned(),
        description: description.to_owned(),
        parameters,
    };
    let mut tools = common_tool_definitions();
    if mode.is_read_only()
        && let Some(bash) = tools.iter_mut().find(|tool| tool.name == "bash")
    {
        bash.description = format!(
            "Inspect only in {} mode: builds, tests, installs, and fetches are refused; do not background or poll. Commands start at the repo root.",
            mode.label()
        );
    }
    tools.extend([
        tool(
            "scratch_commit",
            "Commit worktree changes on the scratch branch.",
            json!({
                "type": "object",
                "properties": { "message": { "type": "string" } },
                "required": ["message"]
            }),
        ),
        tool(
            "todo_write",
            "Replace the todo list (1-20 items).",
            json!({
                "type": "object",
                "properties": {
                    "items": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 20,
                        "items": {
                            "type": "object",
                            "properties": {
                                "text": { "type": "string" },
                                "status": { "type": "string", "enum": ["pending", "in_progress", "done"] }
                            },
                            "required": ["text", "status"]
                        }
                    }
                },
                "required": ["items"]
            }),
        ),
        tool(
            "ask_user",
            "Ask the user a single-choice question only when blocked.",
            json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string" },
                    "options": {
                        "type": "array",
                        "minItems": 2,
                        "maxItems": 5,
                        "items": {
                            "type": "object",
                            "properties": {
                                "label": { "type": "string" },
                                "description": { "type": "string" }
                            },
                            "required": ["label"]
                        }
                    },
                    "allow_free_text": { "type": "boolean" }
                },
                "required": ["question", "options"]
            }),
        ),
        tool(
            "rebase_continue",
            "Continue an interrupted rebase after resolving conflicts.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "finish",
            match mode {
                AgentTaskMode::Plan => {
                    "Finish with a concrete implementation plan: affected files, approach, risks, and checks. Does not implement or commit."
                }
                AgentTaskMode::Ask => {
                    "Finish with the answer to the question, citing the files and symbols you relied on. Does not edit or commit."
                }
                AgentTaskMode::Build => {
                    "Finish with what was implemented, checks run, and remaining risk."
                }
            },
            json!({
                "type": "object",
                "properties": { "summary": { "type": "string" } },
                "required": ["summary"]
            }),
        ),
    ]);
    tools
}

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
    if mode == AgentTaskMode::Plan
        && let Some(bash) = tools.iter_mut().find(|tool| tool.name == "bash")
    {
        bash.description = "Inspect the repository in Plan mode. Read-only shell inspection is allowed; \
             builds, tests, installs, and dependency fetches are refused. Every command starts at the \
             repository root; /tmp is scratch. Do not background commands or poll logs."
            .to_owned();
    }
    tools.extend([
        tool(
            "scratch_commit",
            "Commit all worktree changes on the scratch branch. The artifact is only visible to the human after a commit.",
            json!({
                "type": "object",
                "properties": { "message": { "type": "string" } },
                "required": ["message"]
            }),
        ),
        tool(
            "todo_write",
            "Replace the visible todo list (1-20 items). Use it to plan and track multi-step work.",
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
            "Ask the human a single-choice question with options. Ask only when genuinely blocked \
             (ambiguous requirement, a destructive/irreversible choice, missing credential); never ask for \
             permission when the task is already clear. Put the safest/recommended option first.",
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
                    "allow_free_text": { "type": "boolean", "description": "Allow a typed answer (default true)." }
                },
                "required": ["question", "options"]
            }),
        ),
        tool(
            "rebase_continue",
            "Continue an in-progress rebase after resolving and staging the current conflict. Returns the next conflict paths, or reports that the rebase completed.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "finish",
            match mode {
                AgentTaskMode::Plan => {
                    "Finish the plan. Pass a concrete implementation plan: affected files and symbols, intended approach, risks, and the checks to run later. Plan mode does not implement or commit."
                }
                AgentTaskMode::Build => {
                    "Finish the run. State what was implemented, which tests/checks were run and their result, and any remaining risk."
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

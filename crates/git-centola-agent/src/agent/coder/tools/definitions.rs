use git_centola_types::AgentTaskMode;
use serde_json::json;

use crate::agent::harness::common_tool_definitions;
use crate::agent::tools::ToolDefinition;

pub fn tool_definitions_with_git(mode: AgentTaskMode, git_write: bool) -> Vec<ToolDefinition> {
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
    } else if git_write && let Some(bash) = tools.iter_mut().find(|tool| tool.name == "bash") {
        bash.description = "Run a shell command in the persistent sandbox at the repo root. Use for builds, tests, and git, not file reading; git is writable and commits affect the main worktree. /tmp is scratch.".to_owned();
    }
    if !git_write {
        tools.push(tool(
            "scratch_commit",
            "Commit worktree changes on the scratch branch. Use real newline characters in the message, not escaped \\n sequences.",
            json!({
                "type": "object",
                "properties": {
                    "message": {
                        "type": "string",
                        "description": "Commit message with real newlines."
                    }
                },
                "required": ["message"]
            }),
        ));
    }
    tools.extend([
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
            "rebase_continue",
            "Continue an interrupted rebase after resolving conflicts.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "continue_operation",
            "Continue the interrupted cherry-pick, merge, revert, or rebase after resolving and staging every conflict.",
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

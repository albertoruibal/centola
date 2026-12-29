use serde_json::{Value, json};

use crate::agent::tools::ToolDefinition;

pub fn common_tool_definitions() -> Vec<ToolDefinition> {
    let tool = |name: &str, description: &str, parameters: Value| ToolDefinition {
        name: name.to_owned(),
        description: description.to_owned(),
        parameters,
    };
    vec![
        tool(
            "list_files",
            "List worktree files.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" }
                },
                "required": []
            }),
        ),
        tool(
            "read_file",
            "Read a worktree file with 1-based line numbers; pass startLine/endLine for a range. Strip prefixes before edit_file.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "startLine": { "type": "integer" },
                    "endLine": { "type": "integer" }
                },
                "required": ["path"]
            }),
        ),
        tool(
            "search_code",
            "Search worktree text.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" },
                    "glob": { "type": "string" },
                    "ignoreCase": { "type": "boolean" },
                    "fixedStrings": { "type": "boolean" },
                    "word": { "type": "boolean" },
                    "context": { "type": "integer" },
                    "filesOnly": { "type": "boolean" },
                    "maxResults": { "type": "integer" }
                },
                "required": ["pattern"]
            }),
        ),
        tool(
            "git_log",
            "Recent worktree commits.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "max": { "type": "integer" }
                },
                "required": []
            }),
        ),
        tool(
            "show_commit",
            "Show a commit.",
            json!({
                "type": "object",
                "properties": { "sha": { "type": "string" } },
                "required": ["sha"]
            }),
        ),
        tool(
            "write_file",
            "Create or overwrite a worktree file.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["path", "content"]
            }),
        ),
        tool(
            "edit_file",
            "Replace exact text in a worktree file. Pass old_string/new_string for one edit, or edits (1-50 replacements applied atomically) for multiple edits. Copy old_string from the current file; keep it short and unique, and it must match once unless replace_all is true. After a failed edit, re-read the exact current block instead of retrying from memory or git history.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "old_string": { "type": "string" },
                    "new_string": { "type": "string" },
                    "replace_all": { "type": "boolean" },
                    "edits": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 50,
                        "items": {
                            "type": "object",
                            "properties": {
                                "old_string": { "type": "string" },
                                "new_string": { "type": "string" },
                                "replace_all": { "type": "boolean" }
                            },
                            "required": ["old_string", "new_string"]
                        }
                    }
                },
                "required": ["path"]
            }),
        ),
        tool(
            "bash",
            "Run a shell command in the persistent sandbox at the repo root. Use for builds, tests, and git, not file reading; git commit is unavailable. /tmp is scratch.",
            json!({
                "type": "object",
                "properties": { "command": { "type": "string" } },
                "required": ["command"]
            }),
        ),
    ]
}

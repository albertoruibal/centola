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
            "List files in the scratch worktree (tracked and untracked, respecting .gitignore).",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "Optional glob like \"src/**/*.rs\"." }
                },
                "required": []
            }),
        ),
        tool(
            "read_file",
            "Read a text file from the worktree, including uncommitted edits. Output is prefixed with 1-based line numbers; optionally pass startLine/endLine for a range. Long output ends with a continuation hint telling you which startLine to request next; strip line-number prefixes before using edit_file.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Worktree-relative path." },
                    "startLine": { "type": "integer", "description": "First line to return (1-based)." },
                    "endLine": { "type": "integer", "description": "Last line to return (inclusive)." }
                },
                "required": ["path"]
            }),
        ),
        tool(
            "search_code",
            "Search the worktree contents (including untracked files) with git grep.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "Regular expression (or literal with fixedStrings)." },
                    "glob": { "type": "string", "description": "Optional pathspec to limit the search." },
                    "ignoreCase": { "type": "boolean" },
                    "fixedStrings": { "type": "boolean" },
                    "word": { "type": "boolean" },
                    "context": { "type": "integer", "description": "Lines of context (0-10)." },
                    "filesOnly": { "type": "boolean", "description": "Return only matching file names." },
                    "maxResults": { "type": "integer", "description": "Maximum lines to return (default 200)." }
                },
                "required": ["pattern"]
            }),
        ),
        tool(
            "git_log",
            "Recent commit history of the worktree, optionally limited to a path.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "max": { "type": "integer", "description": "Maximum commits (default 20)." }
                },
                "required": []
            }),
        ),
        tool(
            "show_commit",
            "Show a commit message, metadata, and changed files.",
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
            "Replace exact text in a worktree file. By default old_string must match exactly once; \
             set replace_all to replace every occurrence.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "old_string": { "type": "string" },
                    "new_string": { "type": "string" },
                    "replace_all": {
                        "type": "boolean",
                        "description": "Replace every exact occurrence instead of requiring a unique match."
                    }
                },
                "required": ["path", "old_string", "new_string"]
            }),
        ),
        tool(
            "bash",
            "Run a command inside the per-run sandbox container. /workspace is the repo and /tmp is scratch; \
             changes elsewhere in the container filesystem persist in this repository's sandbox image. \
             Every command starts in /workspace (the repo root); use relative paths without prefixing cd /workspace. \
             git is available read-only (use the harness's commit tool, not git commit). \
             Network is disabled unless the session granted it. Do not install anything unless asked.",
            json!({
                "type": "object",
                "properties": { "command": { "type": "string" } },
                "required": ["command"]
            }),
        ),
    ]
}

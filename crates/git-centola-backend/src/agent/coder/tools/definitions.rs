use super::*;

pub fn tool_definitions() -> Vec<ToolDefinition> {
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
            "Read a text file from the worktree, including uncommitted edits. Optionally return a 1-based line range.",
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
            "Run a command inside the per-run docker container. Only /workspace (the repo) and /tmp exist. \
             git is unavailable by default (if this run enabled it, git is read-only — use scratch_commit, \
             not git commit). Network is disabled unless the session granted it. Do not install anything unless asked.",
            json!({
                "type": "object",
                "properties": { "command": { "type": "string" } },
                "required": ["command"]
            }),
        ),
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
            "finish",
            "Finish the run. State what was implemented, which tests/checks were run and their result, and any remaining risk.",
            json!({
                "type": "object",
                "properties": { "summary": { "type": "string" } },
                "required": ["summary"]
            }),
        ),
    ]
}

use serde_json::json;

use crate::agent::harness::common_tool_definitions;
use crate::agent::tools::{ToolDefinition, finish_batch_tool};

/// The reviewer tool catalogue: the shared worktree tools plus review-specific
/// reporting tools. When `suggest_changes` is enabled, `add_comment` also
/// accepts an optional code replacement so the reviewer can propose a forge
/// suggestion.
pub(super) fn tool_definitions(suggest_changes: bool) -> Vec<ToolDefinition> {
    let mut comment_properties = json!({
        "filePath": { "type": "string", "description": "Repository-relative path of a changed file." },
        "body": { "type": "string", "description": "The comment text." },
        "severity": { "type": "string", "enum": ["info", "warning", "error"], "description": "How serious the issue is (default info)." },
        "newLine": { "type": "integer", "description": "1-based new-side line present in the diff; for a suggestion, the last replaced line." },
        "oldLine": { "type": "integer", "description": "1-based old-side line present in the diff." }
    });
    if suggest_changes {
        comment_properties["suggestion"] = json!({
            "type": "string",
            "description": "Exact replacement code for the full new-side range suggestionStartLine..newLine; may span multiple lines; do not wrap it in a code fence."
        });
        comment_properties["suggestionStartLine"] = json!({
            "type": "integer",
            "description": "First new-side line replaced by the suggestion; set for a multi-line range. Defaults to newLine for a single-line replacement. When set, newLine is the last replaced line."
        });
    }
    let mut tools = common_tool_definitions();
    tools.push(ToolDefinition {
        name: "add_comment".to_owned(),
        description: "Report one review comment. The comment is only proposed for approval."
            .to_owned(),
        parameters: json!({
            "type": "object",
            "properties": comment_properties,
            "required": ["filePath", "body"]
        }),
    });
    tools.push(finish_batch_tool("review"));
    tools
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_shared_worktree_tools_and_suggestions_only_when_enabled() {
        let names = |enabled| {
            tool_definitions(enabled)
                .into_iter()
                .map(|tool| tool.name)
                .collect::<Vec<_>>()
        };
        let names_off = names(false);
        for expected in [
            "list_files",
            "read_file",
            "search_code",
            "git_log",
            "show_commit",
            "write_file",
            "edit_file",
            "bash",
            "add_comment",
            "finish_batch",
        ] {
            assert!(names_off.iter().any(|name| name == expected), "{expected}");
        }
        let add_comment = |enabled| {
            tool_definitions(enabled)
                .into_iter()
                .find(|tool| tool.name == "add_comment")
                .expect("add_comment")
        };
        let off = add_comment(false);
        let properties = off.parameters["properties"]
            .as_object()
            .expect("properties");
        assert!(!properties.contains_key("suggestion"));
        assert!(!properties.contains_key("suggestionStartLine"));

        let on = add_comment(true);
        let properties = on.parameters["properties"].as_object().expect("properties");
        assert!(properties.contains_key("suggestion"));
        assert!(properties.contains_key("suggestionStartLine"));
        assert!(
            properties["suggestion"]["description"]
                .as_str()
                .expect("suggestion description")
                .contains("multiple lines")
        );
        assert!(
            properties["suggestionStartLine"]["description"]
                .as_str()
                .expect("start description")
                .contains("multi-line")
        );
        assert!(
            properties["newLine"]["description"]
                .as_str()
                .expect("newLine description")
                .contains("last replaced line")
        );
    }
}

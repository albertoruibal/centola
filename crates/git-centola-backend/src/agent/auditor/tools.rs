use serde_json::json;

use crate::agent::harness::common_tool_definitions;
use crate::agent::tools::ToolDefinition;

/// Audit catalogue: read-only worktree tools plus structured finding reporting.
/// `write_file` and `edit_file` are deliberately absent.
pub fn tool_definitions() -> Vec<ToolDefinition> {
    let mut tools: Vec<ToolDefinition> = common_tool_definitions()
        .into_iter()
        .filter(|tool| !matches!(tool.name.as_str(), "write_file" | "edit_file"))
        .collect();
    tools.push(ToolDefinition {
        name: "report_finding".to_owned(),
        description: "Report one substantiated security finding. Findings are report-only and local."
            .to_owned(),
        parameters: json!({
            "type": "object",
            "properties": {
                "title": { "type": "string" },
                "severity": { "type": "string", "enum": ["critical", "high", "medium", "low", "info"] },
                "category": { "type": "string", "description": "Short category, e.g. injection, authz, secrets, path-traversal." },
                "cwe": { "type": "string", "description": "Optional CWE identifier such as CWE-79." },
                "filePath": { "type": "string", "description": "Worktree-relative path of the affected file." },
                "lineStart": { "type": "integer", "description": "1-based first line." },
                "lineEnd": { "type": "integer", "description": "1-based last line." },
                "evidence": { "type": "string", "description": "Concrete code/configuration evidence; secrets must be redacted." },
                "impact": { "type": "string", "description": "What an attacker or failure mode can achieve." },
                "remediation": { "type": "string", "description": "Specific fix guidance." },
                "confidence": { "type": "string", "enum": ["low", "medium", "high"] }
            },
            "required": ["title", "severity", "category", "filePath", "evidence", "impact", "remediation"]
        }),
    });
    tools.push(ToolDefinition {
        name: "finish_batch".to_owned(),
        description: "Finish this batch of the audit.".to_owned(),
        parameters: json!({
            "type": "object",
            "properties": {},
            "required": []
        }),
    });
    tools
}

pub fn native_tools() -> Vec<serde_json::Value> {
    tool_definitions()
        .into_iter()
        .map(|tool| {
            json!({
                "type": "function",
                "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                }
            })
        })
        .collect()
}

pub fn tools_tokens() -> usize {
    static TOOLS_TOKENS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *TOOLS_TOKENS.get_or_init(|| {
        let tools = serde_json::to_string(&native_tools()).unwrap_or_default();
        crate::agent::tools::estimate_tokens(&tools)
    })
}

pub fn is_read_only_tool(name: &str) -> bool {
    !matches!(name, "write_file" | "edit_file" | "scratch_commit")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_is_read_only_and_reports_findings() {
        let names: Vec<String> = tool_definitions()
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert!(names.iter().any(|name| name == "report_finding"));
        assert!(names.iter().any(|name| name == "finish_batch"));
        assert!(names.iter().any(|name| name == "read_file"));
        assert!(names.iter().any(|name| name == "bash"));
        assert!(!names.iter().any(|name| name == "write_file"));
        assert!(!names.iter().any(|name| name == "edit_file"));
        assert!(!names.iter().any(|name| name == "scratch_commit"));
    }
}

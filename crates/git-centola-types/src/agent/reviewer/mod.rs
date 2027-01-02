use crate::is_false;
use serde::{Deserialize, Serialize};

use crate::settings::{ForgeKind, ReviewSeverity};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewRequest {
    pub iid: u64,
    pub title: String,
    pub author: String,
    pub source_branch: String,
    pub target_branch: String,
    pub state: String,
    pub web_url: String,
    pub updated_at: String,
    pub draft: bool,
    #[serde(default)]
    pub approved: bool,
    #[serde(default)]
    pub approvals: u32,
    #[serde(default)]
    pub approvals_required: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFile {
    pub old_path: String,
    pub new_path: String,
    pub new_file: bool,
    pub deleted_file: bool,
    pub renamed_file: bool,
    pub diff: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_submodule: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffRefs {
    pub base_sha: String,
    pub head_sha: String,
    pub start_sha: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareMode {
    MergeBase,
    Direct,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewCommitInfo {
    pub hash: String,
    pub short_hash: String,
    pub subject: String,
    pub author: String,
    pub timestamp: i64,
    pub base_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewCompareInfo {
    pub base_ref: String,
    pub head_ref: String,
    pub base_sha: String,
    pub head_sha: String,
    pub merge_base_sha: Option<String>,
    pub mode: CompareMode,
    pub ahead: u32,
    pub behind: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewChanges {
    pub forge: ForgeKind,
    pub mr: ReviewRequest,
    pub files: Vec<ReviewFile>,
    pub diff_refs: DiffRefs,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<ReviewCommitInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compare: Option<ReviewCompareInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewCommentStatus {
    Pending,
    Approved,
    Rejected,
    Posted,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewCommentStage {
    Pending,
    Parsed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewComment {
    pub id: String,
    pub file_path: String,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub severity: ReviewSeverity,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion_start_line: Option<u32>,
    pub status: ReviewCommentStatus,
    pub stage: ReviewCommentStage,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    pub discussion_id: Option<String>,
    pub error: Option<String>,
}

impl ReviewComment {
    /// Inclusive new-side line range replaced by the suggestion, anchored at
    /// `new_line`. `None` when the comment has no new-side line anchor.
    pub fn suggestion_range(&self) -> Option<(u32, u32)> {
        let end = self.new_line?;
        let start = self.suggestion_start_line.unwrap_or(end).clamp(1, end);
        Some((start, end))
    }

    /// The comment body with the forge-specific suggested-change fence.
    pub fn body_for(&self, forge: ForgeKind) -> String {
        let Some(suggestion) = self
            .suggestion
            .as_deref()
            .filter(|text| !text.trim().is_empty())
        else {
            return self.body.clone();
        };
        let Some((start, end)) = self.suggestion_range() else {
            return self.body.clone();
        };
        let info = match forge {
            ForgeKind::GitLab => format!("suggestion:-{}+0", end - start),
            ForgeKind::GitHub => "suggestion".to_owned(),
        };
        let fence = "`".repeat(fence_len(suggestion));
        let mut body = self.body.trim_end().to_owned();
        if !body.is_empty() {
            body.push_str("\n\n");
        }
        body.push_str(&fence);
        body.push_str(&info);
        body.push('\n');
        body.push_str(suggestion.trim_end_matches('\n'));
        body.push('\n');
        body.push_str(&fence);
        body
    }
}

fn fence_len(suggestion: &str) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for ch in suggestion.chars() {
        if ch == '`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    (longest + 1).max(3)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewTraceStep {
    pub batch_index: u32,
    pub step: u32,
    pub tool: String,
    pub args: serde_json::Value,
    pub result_summary: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub result: String,
    pub duration_ms: u64,
    /// Wall-clock start of the call in Unix milliseconds. Zero for sessions
    /// recorded before the start time was logged.
    #[serde(default)]
    pub started_at_ms: u64,
}

/// One tool call as kept in memory by the UI and in status polls: only the
/// identifying argument, never the full tool input/output. The full
/// [`ReviewTraceStep`] stays on the backend and is loaded on demand when the
/// user opens the call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeanTraceStep {
    /// Index into the backend's full trace for the same job.
    pub index: u32,
    pub batch_index: u32,
    pub step: u32,
    pub tool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arg: Option<String>,
    pub duration_ms: u64,
    #[serde(default)]
    pub started_at_ms: u64,
    /// Whether the backend captured any output for this call, so the model log
    /// can offer the output dialog without loading the full step.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub has_output: bool,
}

impl LeanTraceStep {
    pub fn from_step(index: usize, step: &ReviewTraceStep) -> Self {
        Self {
            index: u32::try_from(index).unwrap_or(u32::MAX),
            batch_index: step.batch_index,
            step: step.step,
            tool: step.tool.clone(),
            arg: trace_argument_value(&step.tool, &step.args),
            duration_ms: step.duration_ms,
            started_at_ms: step.started_at_ms,
            has_output: !step.result.is_empty() || !step.result_summary.is_empty(),
        }
    }
}

/// The arguments that identify each tool call, in the order they should be
/// tried. It comes from the tool schema rather than serde's field order, so a
/// `read_file` call always shows `path` even when other fields serialize first.
pub fn preferred_arguments(tool: &str) -> &'static [&'static str] {
    match tool {
        "read_file" | "write_file" | "edit_file" => &["path"],
        "list_files" => &["pattern", "ref"],
        "search_code" => &["pattern", "glob", "ref"],
        "git_log" => &["path", "ref"],
        "show_commit" => &["sha"],
        "bash" => &["command", "cmd"],
        "scratch_commit" => &["message"],
        "todo_write" => &["items"],
        "firecrawl_search" => &["query"],
        "firecrawl_scrape" => &["url"],
        "firecrawl_extract" => &["url", "urls", "prompt"],
        "browser_run" => &["url"],
        "add_comment" => &["filePath", "body"],
        "finish" | "finish_batch" => &[],
        _ => &[],
    }
}

/// Render the value that identifies a tool call on one line. Unknown tools and
/// known tools missing their preferred fields fall back to the first usable
/// argument so unexpected input still shows something.
pub fn trace_argument_value(tool: &str, args: &serde_json::Value) -> Option<String> {
    if let serde_json::Value::Object(args) = args {
        for key in preferred_arguments(tool) {
            if let Some(text) = argument_text(args.get(*key)) {
                return Some(text);
            }
        }
        if matches!(tool, "finish" | "finish_batch") {
            return None;
        }
        args.values().find_map(|value| argument_text(Some(value)))
    } else {
        argument_text(Some(args))
    }
}

fn argument_text(value: Option<&serde_json::Value>) -> Option<String> {
    let text = match value? {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Null => return None,
        value => value.to_string(),
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() { None } else { Some(text) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewOutputKind {
    Content,
    Reasoning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewOutputSegment {
    pub kind: ReviewOutputKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewPromptStep {
    pub batch_index: u32,
    pub step: u32,
    pub text: String,
    pub chars: u32,
    pub truncated: bool,
    pub duration_ms: u64,
    /// Wall-clock start of the model call in Unix milliseconds. Zero for
    /// sessions recorded before the start time was logged.
    #[serde(default)]
    pub started_at_ms: u64,
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub usage_estimated: bool,
    pub nudges: u32,
    pub segments: Vec<ReviewOutputSegment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub type ReviewJobState = crate::agent::RunJobState;

/// Complete review model log exported for outside diagnosis, including the
/// full tool-call input and output that status updates strip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewLogExport {
    #[serde(flatten)]
    pub job: ReviewJob,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trace: Vec<ReviewTraceStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewJob {
    pub id: String,
    /// Initial instructions sent when the review started.
    #[serde(default)]
    pub instructions: String,
    pub state: ReviewJobState,
    pub batch_index: u32,
    pub batch_total: u32,
    pub batch_step: u32,
    #[serde(default)]
    pub trace: Vec<LeanTraceStep>,
    #[serde(default)]
    pub prompts: Vec<ReviewPromptStep>,
    pub llm_duration_ms: u64,
    pub comments: Vec<ReviewComment>,
    pub error: Option<String>,
    pub stalled_batch: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_usage: Option<crate::agent::ContextUsage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewSession {
    pub id: String,
    pub iid: u64,
    pub title: String,
    pub state: ReviewJobState,
    pub updated_at: u64,
    pub provider_id: Option<String>,
    pub comment_count: u32,
    pub batch_index: u32,
    pub batch_total: u32,
    pub llm_duration_ms: u64,
    pub forge: ForgeKind,
    pub commit: Option<String>,
    pub compare: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewSessionView {
    pub session: ReviewSession,
    pub changes: ReviewChanges,
    pub job: ReviewJob,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewPostResult {
    pub id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discussion_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comment(suggestion: &str, start: Option<u32>, end: u32) -> ReviewComment {
        ReviewComment {
            id: "c1".to_owned(),
            file_path: "src/a.rs".to_owned(),
            old_line: None,
            new_line: Some(end),
            severity: ReviewSeverity::Warning,
            body: "explain".to_owned(),
            suggestion: Some(suggestion.to_owned()),
            suggestion_start_line: start,
            status: ReviewCommentStatus::Pending,
            stage: ReviewCommentStage::Parsed,
            hidden: false,
            discussion_id: None,
            error: None,
        }
    }

    #[test]
    fn normalizes_suggestion_ranges() {
        assert_eq!(comment("fixed", None, 7).suggestion_range(), Some((7, 7)));
        assert_eq!(
            comment("fixed", Some(5), 7).suggestion_range(),
            Some((5, 7))
        );
        assert_eq!(
            comment("fixed", Some(9), 7).suggestion_range(),
            Some((7, 7))
        );
        let mut no_anchor = comment("fixed", Some(5), 7);
        no_anchor.new_line = None;
        assert_eq!(no_anchor.suggestion_range(), None);
    }

    #[test]
    fn renders_gitlab_suggestions_with_line_offsets() {
        let single = comment("fixed", None, 7);
        assert!(
            single
                .body_for(ForgeKind::GitLab)
                .contains("explain\n\n```suggestion:-0+0\nfixed\n```")
        );
        let multi = comment("fixed\nlines", Some(5), 7);
        assert!(
            multi
                .body_for(ForgeKind::GitLab)
                .contains("explain\n\n```suggestion:-2+0\nfixed\nlines\n```")
        );
    }

    #[test]
    fn renders_github_suggestions_without_offsets() {
        let multi = comment("fixed\nlines", Some(5), 7);
        assert!(
            multi
                .body_for(ForgeKind::GitHub)
                .contains("explain\n\n```suggestion\nfixed\nlines\n```")
        );
    }

    #[test]
    fn uses_a_longer_fence_when_the_replacement_contains_backticks() {
        let comment = comment("let s = \"```\";", None, 7);
        let body = comment.body_for(ForgeKind::GitHub);
        assert!(body.contains("````suggestion\nlet s = \"```\";\n````"));
    }

    #[test]
    fn leaves_the_body_untouched_without_a_suggestion() {
        let mut comment = comment("fixed", None, 7);
        comment.suggestion = None;
        assert_eq!(comment.body_for(ForgeKind::GitLab), "explain");
        assert_eq!(comment.body_for(ForgeKind::GitHub), "explain");
    }
}

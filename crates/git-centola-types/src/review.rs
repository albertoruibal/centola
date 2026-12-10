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
    pub status: ReviewCommentStatus,
    pub stage: ReviewCommentStage,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    pub discussion_id: Option<String>,
    pub error: Option<String>,
}

fn is_false(value: &bool) -> bool {
    !*value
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
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub usage_estimated: bool,
    pub nudges: u32,
    pub segments: Vec<ReviewOutputSegment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewJobState {
    Running,
    Paused,
    Done,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewJob {
    pub id: String,
    pub state: ReviewJobState,
    pub batch_index: u32,
    pub batch_total: u32,
    pub batch_step: u32,
    pub trace: Vec<ReviewTraceStep>,
    #[serde(default)]
    pub prompts: Vec<ReviewPromptStep>,
    pub llm_duration_ms: u64,
    pub comments: Vec<ReviewComment>,
    pub error: Option<String>,
    pub stalled_batch: Option<u32>,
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

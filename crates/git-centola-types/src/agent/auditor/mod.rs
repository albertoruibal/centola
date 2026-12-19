use serde::{Deserialize, Serialize};

use crate::agent::reviewer::{ReviewPromptStep, ReviewTraceStep};
use crate::settings::ForgeKind;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditSeverity {
    #[default]
    Info,
    Low,
    Medium,
    High,
    Critical,
}

impl AuditSeverity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Critical => "Critical",
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Low => "Low",
            Self::Info => "Info",
        }
    }

    pub fn from_wire(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "critical" => Some(Self::Critical),
            "high" => Some(Self::High),
            "medium" | "moderate" => Some(Self::Medium),
            "low" => Some(Self::Low),
            "info" | "informational" => Some(Self::Info),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditConfidence {
    Low,
    #[default]
    Medium,
    High,
}

impl AuditConfidence {
    pub fn from_wire(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "low" => Some(Self::Low),
            "medium" | "moderate" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AuditScope {
    Repository {
        #[serde(default = "default_rev")]
        rev: String,
    },
    Commit {
        hash: String,
    },
    Compare {
        base: String,
        head: String,
    },
    Request {
        iid: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        forge: Option<ForgeKind>,
    },
}

fn default_rev() -> String {
    "HEAD".to_owned()
}

impl Default for AuditScope {
    fn default() -> Self {
        Self::Repository { rev: default_rev() }
    }
}

impl AuditScope {
    pub fn summary(&self) -> String {
        match self {
            Self::Repository { rev } => format!("Repository at {rev}"),
            Self::Commit { hash } => format!("Commit {}", short_hash(hash)),
            Self::Compare { base, head } => format!("Diff {base}..{head}"),
            Self::Request { iid, .. } => format!("Request #{iid}"),
        }
    }

    pub fn is_diff(&self) -> bool {
        !matches!(self, Self::Repository { .. })
    }
}

fn short_hash(hash: &str) -> String {
    hash.chars().take(8).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditFinding {
    pub id: String,
    pub title: String,
    pub severity: AuditSeverity,
    pub category: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwe: Option<String>,
    pub file_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_start: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_end: Option<u32>,
    pub evidence: String,
    pub impact: String,
    pub remediation: String,
    #[serde(default)]
    pub confidence: AuditConfidence,
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub in_diff: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditJobState {
    Running,
    Paused,
    Done,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditJob {
    pub id: String,
    #[serde(default)]
    pub instructions: String,
    pub scope: AuditScope,
    pub state: AuditJobState,
    pub batch_index: u32,
    pub batch_total: u32,
    pub batch_step: u32,
    #[serde(default)]
    pub trace: Vec<ReviewTraceStep>,
    #[serde(default)]
    pub prompts: Vec<ReviewPromptStep>,
    #[serde(default)]
    pub findings: Vec<AuditFinding>,
    pub llm_duration_ms: u64,
    pub error: Option<String>,
    pub stalled_batch: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditSession {
    pub id: String,
    pub title: String,
    pub scope: AuditScope,
    pub state: AuditJobState,
    pub updated_at: u64,
    pub provider_id: Option<String>,
    pub finding_count: u32,
    pub batch_index: u32,
    pub batch_total: u32,
    pub llm_duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditSessionView {
    pub session: AuditSession,
    pub job: AuditJob,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditReportFormat {
    Json,
    Markdown,
    Sarif,
}

pub type AuditPromptStep = ReviewPromptStep;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_defaults_and_summaries() {
        assert_eq!(
            AuditScope::default(),
            AuditScope::Repository {
                rev: "HEAD".to_owned()
            }
        );
        assert_eq!(
            AuditScope::Commit {
                hash: "abcdef123456".to_owned()
            }
            .summary(),
            "Commit abcdef12"
        );
        assert!(
            AuditScope::Compare {
                base: "main".to_owned(),
                head: "feature".to_owned()
            }
            .is_diff()
        );
        assert!(
            !AuditScope::Repository {
                rev: "HEAD".to_owned()
            }
            .is_diff()
        );
    }

    #[test]
    fn severity_round_trips_wire_names() {
        for severity in [
            AuditSeverity::Critical,
            AuditSeverity::High,
            AuditSeverity::Medium,
            AuditSeverity::Low,
            AuditSeverity::Info,
        ] {
            assert_eq!(AuditSeverity::from_wire(severity.label()), Some(severity));
        }
        assert!(AuditSeverity::Critical > AuditSeverity::High);
    }
}

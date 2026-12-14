use std::collections::{HashMap, HashSet};

use git_centola_types::settings::{ReviewRule, ReviewSeverity};
use git_centola_types::{ReviewComment, ReviewCommentStage, ReviewCommentStatus, ReviewFile};
use serde_json::Value;

use crate::agent::tools::matches_any_glob;

#[derive(Debug, Default, Clone)]
struct LineAnchors {
    new_lines: HashSet<u32>,
    old_lines: HashSet<u32>,
}

#[derive(Debug, Default)]
struct AnchorSet {
    files: HashMap<String, LineAnchors>,
}

impl AnchorSet {
    fn from_files(files: &[ReviewFile]) -> Self {
        let mut set = Self::default();
        for file in files {
            let anchors = anchors_for_diff(&file.diff);
            if !file.new_path.is_empty() {
                set.files.insert(file.new_path.clone(), anchors.clone());
            }
            if !file.old_path.is_empty() && file.old_path != file.new_path {
                set.files.insert(file.old_path.clone(), anchors);
            }
        }
        set
    }

    fn get(&self, path: &str) -> Option<&LineAnchors> {
        self.files.get(path)
    }
}

fn parse_hunk_header(line: &str) -> Option<(u32, u32)> {
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(' ')?;
    let rest = rest.strip_prefix('+')?;
    let (new, _) = rest.split_once(' ')?;
    let old = old.split(',').next()?.parse().ok()?;
    let new = new.split(',').next()?.parse().ok()?;
    Some((old, new))
}

fn anchors_for_diff(diff: &str) -> LineAnchors {
    let mut anchors = LineAnchors::default();
    let mut old_no: Option<u32> = None;
    let mut new_no: Option<u32> = None;
    for line in diff.lines() {
        if let Some((old, new)) = parse_hunk_header(line) {
            old_no = Some(old);
            new_no = Some(new);
            continue;
        }
        let (Some(old), Some(new)) = (old_no, new_no) else {
            continue;
        };
        if line.starts_with('+') {
            anchors.new_lines.insert(new);
            new_no = Some(new + 1);
        } else if line.starts_with('-') {
            anchors.old_lines.insert(old);
            old_no = Some(old + 1);
        } else if line.starts_with('\\') {
            continue;
        } else {
            anchors.new_lines.insert(new);
            anchors.old_lines.insert(old);
            old_no = Some(old + 1);
            new_no = Some(new + 1);
        }
    }
    anchors
}

fn severity_rank(severity: ReviewSeverity) -> u8 {
    match severity {
        ReviewSeverity::Info => 0,
        ReviewSeverity::Warning => 1,
        ReviewSeverity::Error => 2,
    }
}

fn coerce_severity(value: Option<&Value>) -> ReviewSeverity {
    match value.and_then(Value::as_str) {
        Some("error") => ReviewSeverity::Error,
        Some("warning") => ReviewSeverity::Warning,
        _ => ReviewSeverity::Info,
    }
}

fn nearest_line(lines: &HashSet<u32>, wanted: u32) -> Option<u32> {
    lines
        .iter()
        .copied()
        .min_by_key(|candidate| (candidate.abs_diff(wanted), *candidate))
}

fn positive_line(value: Option<&Value>) -> Option<u32> {
    value
        .and_then(Value::as_u64)
        .filter(|line| *line > 0)
        .map(|line| line.min(u64::from(u32::MAX)) as u32)
}

/// Prefix a comment body, leaving it untouched when the prefix is blank or
/// already present (for example when a live prefix update re-parses the same
/// model output).
pub fn apply_comment_prefix(prefix: &str, body: &str) -> String {
    if prefix.trim().is_empty() || body.starts_with(prefix) {
        body.to_owned()
    } else {
        format!("{prefix}{body}")
    }
}

#[derive(Debug)]
pub struct ToolComment {
    pub comment: Option<ReviewComment>,
    pub hint: Option<String>,
}

/// Validate one model-produced `add_comment` call against the changed files and
/// the lines actually present in their diffs.
pub fn comment_from_tool(
    raw: &Value,
    rule: &ReviewRule,
    files: &[ReviewFile],
    id: &str,
) -> ToolComment {
    let file_path = raw["filePath"].as_str().unwrap_or_default().trim();
    let body = raw["body"].as_str().unwrap_or_default().trim();
    if file_path.is_empty() || body.is_empty() {
        return ToolComment {
            comment: None,
            hint: Some("filePath and body are required".to_owned()),
        };
    }
    let final_body = apply_comment_prefix(&rule.comment_prefix, body);

    let known: HashSet<&str> = files
        .iter()
        .flat_map(|file| [file.new_path.as_str(), file.old_path.as_str()])
        .filter(|path| !path.is_empty())
        .collect();
    if !known.is_empty() && !known.contains(file_path) {
        return ToolComment {
            comment: None,
            hint: Some(format!("{file_path} is not a changed file")),
        };
    }
    if matches_any_glob(file_path, &rule.ignore_globs) {
        return ToolComment {
            comment: None,
            hint: Some(format!("{file_path} is excluded by the ignore rules")),
        };
    }

    let severity = coerce_severity(raw.get("severity"));
    if severity_rank(severity) < severity_rank(rule.severity_threshold) {
        return ToolComment {
            comment: None,
            hint: Some(format!(
                "severity {severity:?} is below the configured minimum {:?}",
                rule.severity_threshold
            )),
        };
    }

    let anchors = AnchorSet::from_files(files);
    let file_anchors = anchors.get(file_path);
    let mut hints = Vec::new();
    let mut new_line = positive_line(raw.get("newLine"));
    let mut old_line = positive_line(raw.get("oldLine"));
    if let Some(file_anchors) = file_anchors {
        if let Some(line) = new_line
            && !file_anchors.new_lines.contains(&line)
        {
            hints.push(match nearest_line(&file_anchors.new_lines, line) {
                Some(near) => {
                    format!("newLine {line} is not in the diff; nearest new-side line is {near}")
                }
                None => format!("newLine {line} is not in the diff"),
            });
            new_line = None;
        }
        if let Some(line) = old_line
            && !file_anchors.old_lines.contains(&line)
        {
            hints.push(match nearest_line(&file_anchors.old_lines, line) {
                Some(near) => {
                    format!("oldLine {line} is not in the diff; nearest old-side line is {near}")
                }
                None => format!("oldLine {line} is not in the diff"),
            });
            old_line = None;
        }
    }

    let mut suggestion = raw["suggestion"]
        .as_str()
        .filter(|text| !text.trim().is_empty())
        .map(ToOwned::to_owned);
    let mut suggestion_start_line = positive_line(raw.get("suggestionStartLine"));
    if !rule.suggest_changes {
        suggestion = None;
        suggestion_start_line = None;
    }
    if suggestion.is_none() {
        suggestion_start_line = None;
    } else {
        let deleted = files.iter().any(|file| {
            file.deleted_file && (file.new_path == file_path || file.old_path == file_path)
        });
        match new_line {
            None => {
                hints.push(
                    "suggestion requires newLine that is present in the diff; suggestion dropped"
                        .to_owned(),
                );
                suggestion = None;
                suggestion_start_line = None;
            }
            Some(_) if deleted => {
                hints.push("suggestion dropped: deleted files have no new-side lines".to_owned());
                suggestion = None;
                suggestion_start_line = None;
            }
            Some(end) => {
                let start = suggestion_start_line.unwrap_or(end);
                if start > end {
                    hints.push(format!(
                        "suggestionStartLine {start} is after newLine {end}; suggestion dropped"
                    ));
                    suggestion = None;
                    suggestion_start_line = None;
                } else if let Some(anchors) = file_anchors {
                    if anchors.new_lines.contains(&start) {
                        suggestion_start_line = Some(start);
                    } else {
                        hints.push(format!(
                            "suggestionStartLine {start} is not in the diff; suggestion dropped"
                        ));
                        suggestion = None;
                        suggestion_start_line = None;
                    }
                } else {
                    hints.push(
                        "suggestion dropped: the file has no diff lines to anchor to".to_owned(),
                    );
                    suggestion = None;
                    suggestion_start_line = None;
                }
            }
        }
    }

    ToolComment {
        comment: Some(ReviewComment {
            id: id.to_owned(),
            file_path: file_path.to_owned(),
            old_line,
            new_line,
            severity,
            body: final_body,
            suggestion,
            suggestion_start_line,
            status: ReviewCommentStatus::Pending,
            stage: ReviewCommentStage::Parsed,
            hidden: false,
            discussion_id: None,
            error: None,
        }),
        hint: (!hints.is_empty()).then(|| hints.join("; ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(diff: &str) -> ReviewFile {
        ReviewFile {
            old_path: "src/a.rs".to_owned(),
            new_path: "src/a.rs".to_owned(),
            new_file: false,
            deleted_file: false,
            renamed_file: false,
            diff: diff.to_owned(),
            binary: None,
            is_submodule: None,
        }
    }

    fn rule() -> ReviewRule {
        ReviewRule {
            severity_threshold: ReviewSeverity::Warning,
            ..ReviewRule::default()
        }
    }

    fn suggestion_rule() -> ReviewRule {
        ReviewRule {
            suggest_changes: true,
            ..rule()
        }
    }

    fn suggestion_diff() -> Vec<ReviewFile> {
        vec![file(
            "@@ -1,2 +1,4 @@\n context\n-old\n+new\n+added\n context\n",
        )]
    }

    #[test]
    fn builds_line_anchors_from_a_patch() {
        let anchors = anchors_for_diff("@@ -1,2 +1,4 @@\n context\n-old\n+new\n+added\n context\n");
        assert!(anchors.old_lines.contains(&1));
        assert!(anchors.old_lines.contains(&2));
        assert!(anchors.new_lines.contains(&1));
        assert!(anchors.new_lines.contains(&2));
        assert!(anchors.new_lines.contains(&3));
        assert!(anchors.new_lines.contains(&4));
        assert!(!anchors.new_lines.contains(&5));
    }

    #[test]
    fn validates_and_adjusts_comments() {
        let files = vec![file("@@ -1,1 +1,2 @@\n context\n+new\n")];
        let raw = serde_json::json!({
            "filePath": "src/a.rs",
            "body": "looks wrong",
            "severity": "warning",
            "newLine": 2
        });
        let result = comment_from_tool(&raw, &rule(), &files, "c1");
        let comment = result.comment.expect("comment");
        assert_eq!(comment.new_line, Some(2));
        assert_eq!(comment.status, ReviewCommentStatus::Pending);
        assert_eq!(comment.stage, ReviewCommentStage::Parsed);
        assert!(result.hint.is_none());

        let raw = serde_json::json!({
            "filePath": "src/a.rs",
            "body": "wrong anchor",
            "severity": "warning",
            "newLine": 9
        });
        let result = comment_from_tool(&raw, &rule(), &files, "c2");
        let comment = result.comment.expect("comment");
        assert_eq!(comment.new_line, None);
        assert!(
            result
                .hint
                .expect("hint")
                .contains("nearest new-side line is 2")
        );
    }

    #[test]
    fn accepts_single_and_multiline_suggestions() {
        let files = suggestion_diff();
        let single = serde_json::json!({
            "filePath": "src/a.rs",
            "body": "fix it",
            "severity": "warning",
            "newLine": 2,
            "suggestion": "let x = 1;"
        });
        let comment = comment_from_tool(&single, &suggestion_rule(), &files, "c1")
            .comment
            .expect("comment");
        assert_eq!(comment.suggestion.as_deref(), Some("let x = 1;"));
        assert_eq!(comment.suggestion_start_line, Some(2));

        let indented = serde_json::json!({
            "filePath": "src/a.rs",
            "body": "keep indentation",
            "severity": "warning",
            "newLine": 2,
            "suggestion": "    let x = 1;"
        });
        let comment = comment_from_tool(&indented, &suggestion_rule(), &files, "c3")
            .comment
            .expect("comment");
        assert_eq!(comment.suggestion.as_deref(), Some("    let x = 1;"));

        let multi = serde_json::json!({
            "filePath": "src/a.rs",
            "body": "fix both",
            "severity": "warning",
            "newLine": 3,
            "suggestionStartLine": 2,
            "suggestion": "let x = 1;\nlet y = 2;"
        });
        let result = comment_from_tool(&multi, &suggestion_rule(), &files, "c2");
        let comment = result.comment.expect("comment");
        assert_eq!(
            comment.suggestion.as_deref(),
            Some("let x = 1;\nlet y = 2;")
        );
        assert_eq!(comment.suggestion_start_line, Some(2));
        assert!(result.hint.is_none());
    }

    #[test]
    fn drops_suggestions_without_a_valid_new_side_anchor() {
        let files = suggestion_diff();
        let no_anchor = serde_json::json!({
            "filePath": "src/a.rs",
            "body": "fix it",
            "severity": "warning",
            "suggestion": "let x = 1;"
        });
        let comment = comment_from_tool(&no_anchor, &suggestion_rule(), &files, "c1")
            .comment
            .expect("comment");
        assert!(comment.suggestion.is_none());
        assert!(comment.suggestion_start_line.is_none());

        let outside = serde_json::json!({
            "filePath": "src/a.rs",
            "body": "fix it",
            "severity": "warning",
            "newLine": 3,
            "suggestionStartLine": 9,
            "suggestion": "let x = 1;"
        });
        let result = comment_from_tool(&outside, &suggestion_rule(), &files, "c2");
        let comment = result.comment.expect("comment");
        assert!(comment.suggestion.is_none());
        assert!(result.hint.expect("hint").contains("suggestionStartLine 9"));

        let backwards = serde_json::json!({
            "filePath": "src/a.rs",
            "body": "fix it",
            "severity": "warning",
            "newLine": 2,
            "suggestionStartLine": 4,
            "suggestion": "let x = 1;"
        });
        let comment = comment_from_tool(&backwards, &suggestion_rule(), &files, "c3")
            .comment
            .expect("comment");
        assert!(comment.suggestion.is_none());
    }

    #[test]
    fn drops_suggestions_on_deleted_files_and_when_disabled() {
        let mut deleted = suggestion_diff();
        deleted[0].deleted_file = true;
        let raw = serde_json::json!({
            "filePath": "src/a.rs",
            "body": "fix it",
            "severity": "warning",
            "newLine": 2,
            "suggestion": "let x = 1;"
        });
        let comment = comment_from_tool(&raw, &suggestion_rule(), &deleted, "c1")
            .comment
            .expect("comment");
        assert!(comment.suggestion.is_none());

        let comment = comment_from_tool(&raw, &rule(), &suggestion_diff(), "c2")
            .comment
            .expect("comment");
        assert!(comment.suggestion.is_none());
    }

    #[test]
    fn prefixes_comment_bodies_once() {
        assert_eq!(apply_comment_prefix("", "body"), "body");
        assert_eq!(apply_comment_prefix("   ", "body"), "body");
        assert_eq!(apply_comment_prefix("[AI] ", "body"), "[AI] body");
        assert_eq!(apply_comment_prefix("[AI] ", "[AI] body"), "[AI] body");
        let files = vec![file("@@ -1 +1 @@\n-a\n+b\n")];
        let mut prefixed = rule();
        prefixed.comment_prefix = "[AI] ".to_owned();
        let raw = serde_json::json!({
            "filePath": "src/a.rs",
            "body": "looks wrong",
            "severity": "warning",
            "newLine": 1
        });
        let comment = comment_from_tool(&raw, &prefixed, &files, "c")
            .comment
            .expect("comment");
        assert_eq!(comment.body, "[AI] looks wrong");
    }

    #[test]
    fn rejects_unknown_excluded_and_low_severity_comments() {
        let files = vec![file("@@ -1 +1 @@\n-a\n+b\n")];
        let unknown = serde_json::json!({
            "filePath": "other.rs", "body": "x", "severity": "error"
        });
        assert!(
            comment_from_tool(&unknown, &rule(), &files, "c")
                .comment
                .is_none()
        );

        let low = serde_json::json!({
            "filePath": "src/a.rs", "body": "x", "severity": "info"
        });
        assert!(
            comment_from_tool(&low, &rule(), &files, "c")
                .comment
                .is_none()
        );

        let mut excluded = rule();
        excluded.ignore_globs = vec!["src/**".to_owned()];
        let comment = serde_json::json!({
            "filePath": "src/a.rs", "body": "x", "severity": "error"
        });
        assert!(
            comment_from_tool(&comment, &excluded, &files, "c")
                .comment
                .is_none()
        );
    }
}

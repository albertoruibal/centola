use std::collections::{HashMap, HashSet};

use git_centola_types::settings::{ReviewRule, ReviewSeverity};
use git_centola_types::{ReviewComment, ReviewCommentStage, ReviewCommentStatus, ReviewFile};
use serde_json::Value;

use crate::agent::tools::matches_any_glob;
use crate::repo::parse_hunk_header;

/// Full-path sanity floor for rescuing through a unique basename match:
/// truncations and basename-only emissions score far below 0.65 (a
/// basename-only echo of a long path can sit near 0.4), so the floor only
/// vetoes absurd rescues, not the corpus shapes.
const RESCUE_MIN_FULL: f64 = 0.35;
/// Basename similarity (or containment) for a changed file to count as the
/// intended target of a mistyped `filePath`.
const RESCUE_NAME_RATIO: f64 = 0.8;

/// Longest Common Subsequence length between two char sequences, rolling row.
fn lcs_len(a: &[char], b: &[char]) -> usize {
    let mut previous: Vec<usize> = vec![0; b.len() + 1];
    let mut current: Vec<usize> = vec![0; b.len() + 1];
    for &ca in a {
        for (j, &cb) in b.iter().enumerate() {
            current[j + 1] = if ca == cb {
                previous[j] + 1
            } else {
                previous[j + 1].max(current[j])
            };
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

/// `2 * LCS / (len_a + len_b)` over lowercase paths, the ratio the rescue
/// thresholds are calibrated against (`.` is kept: these are copy echoes, and
/// folding `.` away skews mangled extensions).
fn lcs_ratio(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.to_lowercase().chars().collect();
    let b: Vec<char> = b.to_lowercase().chars().collect();
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    2.0 * lcs_len(&a, &b) as f64 / (a.len() + b.len()) as f64
}

/// Lowercased path with `:` folded to `/` — the normalization the rescue
/// thresholds are calibrated against.
fn rescue_norm(path: &str) -> String {
    path.to_lowercase().replace(':', "/")
}

/// Last non-empty `/`-segment of a path (`ScriptController.java`).
fn base_name(path: &str) -> &str {
    path.rsplit('/')
        .find(|segment| !segment.is_empty())
        .unwrap_or(path)
}

/// True when the two basenames plausibly name the same file: containment in
/// either direction or LCS ratio >= `RESCUE_NAME_RATIO` (min length 5 keeps
/// single-letter segments from matching everything).
fn base_names_match(emitted_base: &str, candidate_base: &str) -> bool {
    if emitted_base.chars().count() < 5 || candidate_base.chars().count() < 5 {
        return false;
    }
    let (a, b) = (rescue_norm(emitted_base), rescue_norm(candidate_base));
    a.contains(&b) || b.contains(&a) || lcs_ratio(&a, &b) >= RESCUE_NAME_RATIO
}

/// Attempt to rescue a garbled `add_comment` filePath against the changed
/// files. The rev1a27e0fc62e1 incident rejected every `add_comment` (6/6)
/// because the model's path copies arrived scrambled — exact-match-only
/// validation turned a sampler artifact into a review with zero comments.
/// When exactly ONE changed file matches the basename (containment or LCS
/// at or above `RESCUE_NAME_RATIO`) and the full-path ratio clears
/// `RESCUE_MIN_FULL`, the comment is anchored to that file instead of
/// rejected. Several matches, or none, keep the rejection but say why.
struct PathRescue {
    repaired: Option<String>,
    note: String,
}

fn rescue_changed_path(emitted: &str, files: &[ReviewFile]) -> PathRescue {
    let emitted_base = base_name(emitted);
    let mut matches: Vec<(&str, f64)> = Vec::new();
    let mut all_scored: Vec<(&str, f64)> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for file in files {
        for candidate in [&file.new_path, &file.old_path] {
            if candidate.is_empty() || !seen.insert(candidate) {
                continue;
            }
            let ratio = lcs_ratio(&rescue_norm(emitted), &rescue_norm(candidate));
            all_scored.push((candidate, ratio));
            if base_names_match(emitted_base, base_name(candidate)) {
                matches.push((candidate, ratio));
            }
        }
    }
    if matches.len() == 1 {
        let (candidate, ratio) = matches[0];
        if ratio >= RESCUE_MIN_FULL {
            return PathRescue {
                repaired: Some(candidate.to_owned()),
                note: format!(
                    "; filePath repaired from \"{emitted}\" — copy the path exactly as listed under Changed files"
                ),
            };
        }
    }
    if matches.len() > 1 {
        let mut names: Vec<String> = matches
            .iter()
            .map(|(candidate, _)| (*candidate).to_owned())
            .collect();
        names.truncate(3);
        return PathRescue {
            repaired: None,
            note: format!(
                "; \"{emitted}\" could name more than one changed file ({}): copy the path exactly",
                names.join(", ")
            ),
        };
    }
    // No basename match (or below the sanity floor): nearest changed files
    // for the rejection hint.
    all_scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let near: Vec<String> = all_scored
        .into_iter()
        .take(3)
        .map(|(candidate, _)| (*candidate).to_owned())
        .collect();
    let note = if near.is_empty() {
        String::new()
    } else {
        format!(" (did you mean: {}?)", near.join(", "))
    };
    PathRescue {
        repaired: None,
        note,
    }
}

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
    let line = match value? {
        Value::Number(number) => number.as_u64()?,
        Value::String(text) => text.trim().parse::<u64>().ok()?,
        _ => return None,
    };
    (line > 0).then(|| line.min(u64::from(u32::MAX)) as u32)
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
    let mut hints: Vec<String> = Vec::new();
    let file_path = if known.contains(file_path) {
        file_path.to_owned()
    } else {
        let rescue = rescue_changed_path(file_path, files);
        match rescue.repaired {
            Some(repaired) => {
                hints.push(rescue.note.trim_start_matches("; ").to_owned());
                repaired
            }
            None => {
                return ToolComment {
                    comment: None,
                    hint: Some(format!("{file_path} is not a changed file{}", rescue.note)),
                };
            }
        }
    };
    let file_path = file_path.as_str();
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
                    if !anchors.new_lines.contains(&start) {
                        hints.push(format!(
                            "suggestionStartLine {start} is not in the diff; suggestion dropped"
                        ));
                        suggestion = None;
                        suggestion_start_line = None;
                    } else {
                        let anchor_count =
                            u32::try_from(anchors.new_lines.len()).unwrap_or(u32::MAX);
                        let too_long = end.saturating_sub(start) >= anchor_count;
                        let scan_end = start.saturating_add(anchor_count).min(end);
                        let missing =
                            (start..=scan_end).find(|line| !anchors.new_lines.contains(line));
                        if too_long || missing.is_some() {
                            let detail = match missing {
                                Some(line) => {
                                    format!("includes line {line} that is not in the diff")
                                }
                                None => "extends past the diff lines".to_owned(),
                            };
                            hints.push(format!(
                                "suggestion range {start}..{end} {detail}; set suggestionStartLine to the first replaced line and newLine to the last; suggestion dropped"
                            ));
                            suggestion = None;
                            suggestion_start_line = None;
                        } else {
                            suggestion_start_line = Some(start);
                        }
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

        let quoted = serde_json::json!({
            "filePath": "src/a.rs",
            "body": "quoted lines",
            "severity": "warning",
            "newLine": "3",
            "suggestionStartLine": "2",
            "suggestion": "let x = 1;\nlet y = 2;"
        });
        let comment = comment_from_tool(&quoted, &suggestion_rule(), &files, "c4")
            .comment
            .expect("comment");
        assert_eq!(comment.new_line, Some(3));
        assert_eq!(comment.suggestion_start_line, Some(2));
        assert_eq!(
            comment.suggestion.as_deref(),
            Some("let x = 1;\nlet y = 2;")
        );
    }

    #[test]
    fn drops_suggestion_ranges_that_include_lines_outside_the_diff() {
        let files = vec![file(
            "@@ -1 +1 @@\n-old\n+new\n@@ -10 +10 @@\n-old2\n+new2\n",
        )];
        let raw = serde_json::json!({
            "filePath": "src/a.rs",
            "body": "fix both",
            "severity": "warning",
            "newLine": 10,
            "suggestionStartLine": 1,
            "suggestion": "replacement"
        });
        let result = comment_from_tool(&raw, &suggestion_rule(), &files, "c1");
        let comment = result.comment.expect("comment");
        assert!(comment.suggestion.is_none());
        assert!(comment.suggestion_start_line.is_none());
        let hint = result.hint.expect("hint");
        assert!(hint.contains("suggestion range 1..10"));
        assert!(hint.contains("includes line 2"));
        assert!(hint.contains("newLine to the last"));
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

    #[test]
    fn rescues_a_single_basename_match_of_a_garbled_path() {
        // rev1a27e0fc62e1 shape: the copy echoed `ScriptApiController.java`
        // as `scriptApicontroller.Java` inside a mangled directory chain.
        let mut files = vec![file(
            "backend/src/main/javascirptApi/criptApiControllerJa.a\n",
        )];
        files[0].old_path =
            "backend/src/main/java/space/alen/mcs/scriptApi/ScriptApiController.java".to_owned();
        files[0].new_path = files[0].old_path.clone();
        let raw = serde_json::json!({
            "filePath": "backend/src/main/javascirptApi/criptApiControllerJa.a",
            "body": "x",
            "severity": "warning"
        });
        let result = comment_from_tool(&raw, &rule(), &files, "c");
        let comment = result
            .comment
            .expect("single basename match must be rescued");
        assert_eq!(
            comment.file_path,
            "backend/src/main/java/space/alen/mcs/scriptApi/ScriptApiController.java"
        );
        let hint = result.hint.expect("repair must be explained to the model");
        assert!(
            hint.contains("repaired"),
            "hint should say the path was repaired: {hint}"
        );
    }

    #[test]
    fn refuses_an_ambiguous_garbled_path_with_a_disambiguation_hint() {
        let mut first = file("@@ -1 +1 @@\n-a\n+b\n");
        first.old_path =
            "runner/src/main/java/space/alen/mcs/runner/ScriptInterpreter.java".to_owned();
        first.new_path = first.old_path.clone();
        let mut second = file("@@ -1 +1 @@\n-a\n+b\n");
        second.old_path =
            "runner/src/test/java/space/alen/mcs/runner/ScriptInterpreterTest.java".to_owned();
        second.new_path = second.old_path.clone();
        // rev1a27e0fc62e1 replay shape: a truncated basename with no
        // extension containment-matches BOTH sibling files.
        let raw = serde_json::json!({
            "filePath": "runner/src/test/java/space/alen/mcs/runner/ScriptInterpreter",
            "body": "x",
            "severity": "warning"
        });
        let result = comment_from_tool(&raw, &rule(), &[first, second], "c");
        assert!(
            result.comment.is_none(),
            "ambiguous paths must not be anchored"
        );
        let hint = result.hint.expect("ambiguity must be explained");
        assert!(
            hint.contains("more than one changed file"),
            "hint should disambiguate: {hint}"
        );
        assert!(
            hint.contains("ScriptInterpreterTest.java"),
            "hint should list the candidates: {hint}"
        );
    }

    #[test]
    fn refuses_an_unrescuable_path_with_nearest_changed_files() {
        let files = vec![file("@@ -1 +1 @@\n-a\n+b\n")];
        let raw = serde_json::json!({
            "filePath": "backend/src/main/java/",
            "body": "x",
            "severity": "warning"
        });
        let result = comment_from_tool(&raw, &rule(), &files, "c");
        assert!(
            result.comment.is_none(),
            "no basename match must be refused"
        );
        let hint = result.hint.expect("rejection should carry nearest paths");
        assert!(
            hint.starts_with("backend/src/main/java/ is not a changed file"),
            "keep the stable refusal prefix: {hint}"
        );
        assert!(
            hint.contains("did you mean") || hint.contains("src/a.rs"),
            "hint should suggest the closest changed file: {hint}"
        );
    }
}

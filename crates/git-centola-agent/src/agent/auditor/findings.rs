use super::*;

use crate::agent::harness::non_empty_string;
use crate::agent::tools::safe_repo_path;

/// Redact credential-looking values from evidence before they are persisted
/// in session files or exported reports.
pub fn redact_secrets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for (line_index, line) in input.lines().enumerate() {
        if line_index > 0 {
            out.push('\n');
        }
        let mut first = true;
        let mut redact_next = false;
        let mut pending_separator = false;
        for token in line.split_whitespace() {
            if !first {
                out.push(' ');
            }
            first = false;
            let trimmed = token.trim_matches(|ch: char| {
                matches!(
                    ch,
                    '"' | '\'' | ',' | ';' | ')' | ']' | '}' | '(' | '[' | '{'
                )
            });
            let lower = trimmed.to_ascii_lowercase();
            if redact_next {
                out.push_str("<redacted>");
                redact_next = matches!(
                    lower.as_str(),
                    "bearer" | "basic" | "token" | "digest" | "negotiate"
                );
                pending_separator = false;
                continue;
            }
            if pending_separator {
                if token == ":" || token == "=" {
                    out.push_str(token);
                    redact_next = true;
                } else {
                    out.push_str("<redacted>");
                }
                pending_separator = false;
                continue;
            }
            let sensitive_key = lower.starts_with("password")
                || lower.starts_with("passwd")
                || lower.starts_with("secret")
                || lower.starts_with("token")
                || lower.starts_with("api_key")
                || lower.starts_with("apikey")
                || lower.starts_with("authorization");
            let sensitive_value = trimmed.starts_with("ghp_")
                || trimmed.starts_with("gho_")
                || trimmed.starts_with("github_pat_")
                || trimmed.starts_with("glpat-")
                || trimmed.starts_with("sk-")
                || trimmed.starts_with("AKIA")
                || (trimmed.len() >= 32
                    && trimmed.chars().all(|ch| {
                        ch.is_ascii_alphanumeric() || matches!(ch, '+' | '/' | '=' | '-' | '_')
                    }));
            if sensitive_key || sensitive_value {
                if let Some((key, value)) = token.split_once('=') {
                    out.push_str(key);
                    out.push_str("=<redacted>");
                    if value.is_empty() {
                        redact_next = true;
                    }
                } else if let Some((key, value)) = token.split_once(':') {
                    if value.is_empty() {
                        out.push_str(key);
                        out.push(':');
                        redact_next = true;
                    } else {
                        out.push_str(key);
                        out.push_str(": <redacted>");
                    }
                } else if sensitive_key {
                    out.push_str(token);
                    pending_separator = true;
                } else {
                    out.push_str("<redacted>");
                }
            } else if let Some((key, _)) = token.split_once('=')
                && key.to_ascii_lowercase().contains("secret")
            {
                out.push_str(key);
                out.push_str("=<redacted>");
            } else {
                out.push_str(token);
            }
        }
    }
    out
}

fn fingerprint(finding: &AuditFinding) -> String {
    let key = format!(
        "{}|{}|{}|{}|{}",
        finding.severity.label(),
        finding.category,
        finding.file_path,
        finding.line_start.unwrap_or_default(),
        finding.title
    );
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn line_count(text: &str) -> u32 {
    text.lines().count().max(1) as u32
}

pub fn finding_from_tool(
    worktree: &AgentWorkspace,
    changes: Option<&ReviewChanges>,
    args: &Value,
) -> Result<AuditFinding, String> {
    let title = non_empty_string(args, "title")
        .map_err(|error| error.to_string())?
        .to_owned();
    let file_path = non_empty_string(args, "filePath")
        .map_err(|error| error.to_string())?
        .to_owned();
    let category = non_empty_string(args, "category")
        .map_err(|error| error.to_string())?
        .to_owned();
    let evidence = non_empty_string(args, "evidence")
        .map_err(|error| error.to_string())?
        .to_owned();
    let impact = non_empty_string(args, "impact")
        .map_err(|error| error.to_string())?
        .to_owned();
    let remediation = non_empty_string(args, "remediation")
        .map_err(|error| error.to_string())?
        .to_owned();
    let severity = args
        .get("severity")
        .and_then(Value::as_str)
        .and_then(AuditSeverity::from_wire)
        .ok_or_else(|| "severity must be critical, high, medium, low, or info".to_owned())?;
    let confidence = match args.get("confidence").and_then(Value::as_str) {
        Some(value) => AuditConfidence::from_wire(value)
            .ok_or_else(|| "confidence must be low, medium, or high".to_owned())?,
        None => AuditConfidence::default(),
    };
    let cwe = args
        .get("cwe")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    let line_start = match args.get("lineStart").and_then(Value::as_u64) {
        Some(value) => {
            Some(u32::try_from(value).map_err(|_| "lineStart is out of range".to_owned())?)
        }
        None => None,
    };
    let line_end = match args.get("lineEnd").and_then(Value::as_u64) {
        Some(value) => {
            Some(u32::try_from(value).map_err(|_| "lineEnd is out of range".to_owned())?)
        }
        None => None,
    };

    let safe = safe_repo_path(&file_path).map_err(|error| error.to_string())?;
    let full = worktree.root.join(&safe);
    let metadata = std::fs::metadata(&full)
        .map_err(|_| format!("{safe} does not exist in the audit worktree"))?;
    if !metadata.is_file() {
        return Err(format!("{safe} is not a regular file"));
    }
    let contents = std::fs::read_to_string(&full).unwrap_or_default();
    let max_line = line_count(&contents);
    if line_start.is_none() && line_end.is_some() {
        return Err("lineEnd requires lineStart".to_owned());
    }
    if let Some(start) = line_start
        && (start == 0 || start > max_line)
    {
        return Err(format!(
            "lineStart {start} is outside {safe} (1..={max_line})"
        ));
    }
    if let Some(end) = line_end {
        let start = line_start.unwrap_or(1);
        if end < start || end > max_line {
            return Err(format!(
                "lineEnd {end} is outside {safe} (start {start}, max {max_line})"
            ));
        }
    }
    if let (Some(start), Some(end)) = (line_start, line_end)
        && end < start
    {
        return Err("lineEnd precedes lineStart".to_owned());
    }
    let in_diff = changes.is_some_and(|changes| {
        changes
            .files
            .iter()
            .any(|file| file.new_path == safe || file.old_path == safe)
    });
    let mut finding = AuditFinding {
        id: String::new(),
        title: redact_secrets(&title),
        severity,
        category: redact_secrets(&category),
        cwe,
        file_path: safe,
        line_start,
        line_end,
        evidence: redact_secrets(&evidence),
        impact: redact_secrets(&impact),
        remediation: redact_secrets(&remediation),
        confidence,
        fingerprint: String::new(),
        in_diff,
    };
    finding.fingerprint = fingerprint(&finding);
    Ok(finding)
}

fn severity_level(severity: AuditSeverity) -> &'static str {
    match severity {
        AuditSeverity::Critical | AuditSeverity::High => "error",
        AuditSeverity::Medium => "warning",
        AuditSeverity::Low | AuditSeverity::Info => "note",
    }
}

pub fn export_report(
    session: &StoredAuditSession,
    format: AuditReportFormat,
) -> Result<String, BackendError> {
    let job = lean_job(&session.job);
    match format {
        AuditReportFormat::Json => {
            let mut value = serde_json::to_value(&job)?;
            if let Some(object) = value.as_object_mut() {
                object.insert("sessionId".to_owned(), Value::String(session.id.clone()));
                object.insert(
                    "repoPath".to_owned(),
                    Value::String(session.repo_path.to_string_lossy().into_owned()),
                );
            }
            Ok(serde_json::to_string_pretty(&value)?)
        }
        AuditReportFormat::Markdown => {
            let mut out = String::new();
            out.push_str("# Security Audit Report\n\n");
            out.push_str(&format!("- Session: `{}`\n", session.id));
            out.push_str(&format!("- Scope: {}\n", session.scope.summary()));
            out.push_str(&format!("- State: {:?}\n", job.state));
            out.push_str(&format!("- Findings: {}\n\n", job.findings.len()));
            if job.findings.is_empty() {
                out.push_str("No findings were reported.\n");
            }
            for finding in &job.findings {
                out.push_str(&format!(
                    "## [{}] {} ({})\n\n",
                    finding.severity.label(),
                    finding.title,
                    finding.category
                ));
                if let Some(cwe) = &finding.cwe {
                    out.push_str(&format!("- CWE: {cwe}\n"));
                }
                out.push_str(&format!(
                    "- Location: `{}{}`\n",
                    finding.file_path,
                    finding
                        .line_start
                        .map(|line| match finding.line_end {
                            Some(end) if end != line => format!(":{line}-{end}"),
                            _ => format!(":{line}"),
                        })
                        .unwrap_or_default()
                ));
                out.push_str(&format!("- Confidence: {:?}\n", finding.confidence));
                out.push_str(&format!("\n**Evidence**\n\n{}\n", finding.evidence));
                out.push_str(&format!("\n**Impact**\n\n{}\n", finding.impact));
                out.push_str(&format!("\n**Remediation**\n\n{}\n\n", finding.remediation));
            }
            Ok(out)
        }
        AuditReportFormat::Sarif => {
            let mut rules: Vec<Value> = Vec::new();
            let mut seen = HashSet::new();
            let mut results = Vec::new();
            for finding in &job.findings {
                let rule_id = if finding.category.trim().is_empty() {
                    "security".to_owned()
                } else {
                    finding.category.clone()
                };
                if seen.insert(rule_id.clone()) {
                    rules.push(json!({
                        "id": rule_id,
                        "name": rule_id,
                        "shortDescription": { "text": finding.title },
                    }));
                }
                let mut result = json!({
                    "ruleId": rule_id,
                    "level": severity_level(finding.severity),
                    "message": {
                        "text": format!(
                            "{}: {}\n\nImpact: {}\n\nRemediation: {}",
                            finding.title, finding.evidence, finding.impact, finding.remediation
                        )
                    },
                    "locations": [{
                        "physicalLocation": {
                            "artifactLocation": { "uri": finding.file_path },
                            "region": {
                                "startLine": finding.line_start.unwrap_or(1),
                                "endLine": finding.line_end.or(finding.line_start).unwrap_or(1),
                            }
                        }
                    }],
                    "properties": {
                        "severity": finding.severity.label(),
                        "confidence": format!("{:?}", finding.confidence),
                        "fingerprint": finding.fingerprint,
                    }
                });
                if let Some(cwe) = &finding.cwe {
                    result["properties"]["cwe"] = Value::String(cwe.clone());
                }
                results.push(result);
            }
            let sarif = json!({
                "version": "2.1.0",
                "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
                "runs": [{
                    "tool": {
                        "driver": {
                            "name": "Centola Auditor",
                            "informationUri": "https://github.com/albertoruibal/centola",
                            "rules": rules,
                        }
                    },
                    "results": results,
                }]
            });
            Ok(serde_json::to_string_pretty(&sarif)?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_common_secret_shapes() {
        let text = "token=ghp_abcdefghijklmnopqrstuvwxyz0123456789 password: hunter2";
        let redacted = redact_secrets(text);
        assert!(!redacted.contains("ghp_"));
        assert!(!redacted.contains("hunter2"));
        assert!(redacted.contains("<redacted>"));
    }

    #[test]
    fn redacts_multi_token_authorization_values() {
        let text = "Authorization: Bearer super-secret-value\ntoken = another-secret";
        let redacted = redact_secrets(text);
        assert!(!redacted.contains("super-secret-value"), "{redacted}");
        assert!(!redacted.contains("another-secret"), "{redacted}");
    }
}

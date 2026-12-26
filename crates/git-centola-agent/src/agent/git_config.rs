use std::collections::HashSet;
use std::path::{Path, PathBuf};

use tokio_util::sync::CancellationToken;

use crate::agent::workspace::path_arg;
use crate::error::BackendError;
use crate::exec::run_git;

const SENSITIVE_KEY_PATTERNS: &[&str] = &[
    "token",
    "password",
    "passwd",
    "secret",
    "api_key",
    "apikey",
    "private_key",
    "authorization",
    "private-token",
];

const TOKEN_PREFIXES: &[&str] = &[
    "glpat-",
    "glptt-",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "x-access-token:",
    "authorization:",
    "private-token",
    "bearer ",
    "oauth2:",
];

const TOKEN_QUERY_PARAMS: &[&str] = &[
    "token=",
    "access_token=",
    "private_token=",
    "password=",
    "passwd=",
    "secret=",
    "api_key=",
    "apikey=",
];

/// Refuse to expose a git config containing credential material to the sandbox.
pub(crate) async fn ensure_no_git_config_secrets(
    git_dir: &Path,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let findings = scan_git_config_secrets(git_dir, cancel).await?;
    if findings.is_empty() {
        Ok(())
    } else {
        Err(BackendError::SecretsInGitConfig(findings))
    }
}

pub(crate) async fn scan_git_config_secrets(
    git_dir: &Path,
    cancel: &CancellationToken,
) -> Result<Vec<String>, BackendError> {
    let mut files = Vec::new();
    discover_config_files(git_dir, 0, &mut files);
    files.sort();

    let mut findings = Vec::new();
    let mut seen = HashSet::new();
    for file in files {
        scan_config_file(git_dir, &file, cancel, &mut seen, &mut findings).await?;
    }
    Ok(findings)
}

async fn scan_config_file(
    git_dir: &Path,
    file: &Path,
    cancel: &CancellationToken,
    seen: &mut HashSet<PathBuf>,
    findings: &mut Vec<String>,
) -> Result<(), BackendError> {
    let Ok(canonical) = file.canonicalize() else {
        return Ok(());
    };
    if !seen.insert(canonical.clone()) {
        return Ok(());
    }

    let file_arg = config_path_arg(&canonical)?;
    let args = vec![
        "config".to_owned(),
        "--file".to_owned(),
        file_arg,
        "--no-includes".to_owned(),
        "--list".to_owned(),
        "--null".to_owned(),
    ];
    let output = run_git(git_dir, &args, cancel).await?;
    if !output.status.success() {
        return Err(BackendError::InvalidInput(format!(
            "could not parse git config {}",
            display_config_path(git_dir, &canonical)
        )));
    }

    let mut includes = Vec::new();
    for entry in output.stdout.split('\0').filter(|entry| !entry.is_empty()) {
        let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
        if let Some(reason) = secret_reason(key, value) {
            findings.push(format!("{}: {reason}", redact_userinfo(key)));
        }
        if is_include_path(key) && !value.trim().is_empty() {
            includes.push(value.to_owned());
        }
    }

    for include in includes {
        if let Some(path) = resolve_include(git_dir, &canonical, &include) {
            Box::pin(scan_config_file(git_dir, &path, cancel, seen, findings)).await?;
        }
    }
    Ok(())
}

fn discover_config_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 8 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.is_dir() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if matches!(
                name.as_ref(),
                "objects" | "logs" | "refs" | "hooks" | "lfs" | "rr-cache"
            ) {
                continue;
            }
            discover_config_files(&path, depth + 1, out);
        } else if metadata.is_file() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == "config" || name == "config.worktree" {
                out.push(path);
            }
        }
    }
}

fn is_include_path(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key == "include.path" || (key.starts_with("includeif.") && key.ends_with(".path"))
}

fn resolve_include(git_dir: &Path, config: &Path, include: &str) -> Option<PathBuf> {
    let include = include.trim();
    if include.is_empty() || include.starts_with('~') {
        return None;
    }
    let candidate = Path::new(include);
    let path = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        config.parent()?.join(candidate)
    };
    let resolved = path.canonicalize().ok()?;
    let root = git_dir.canonicalize().ok()?;
    resolved.starts_with(&root).then_some(resolved)
}

fn secret_reason(key: &str, value: &str) -> Option<&'static str> {
    let key_lower = key.to_ascii_lowercase();
    let value_lower = value.to_ascii_lowercase();

    if key_lower.contains("extraheader") && !value.trim().is_empty() {
        return Some("authorization header stored in config");
    }
    if key_lower.contains("://") && url_has_userinfo(&key_lower) {
        return Some("config section URL contains embedded credentials");
    }
    if SENSITIVE_KEY_PATTERNS
        .iter()
        .any(|pattern| sensitive_key_name(&key_lower).contains(pattern))
        && !value.trim().is_empty()
    {
        return Some("sensitive value stored in config");
    }
    if url_has_userinfo(&value_lower) {
        return Some("URL contains embedded credentials");
    }
    if TOKEN_PREFIXES
        .iter()
        .any(|pattern| value_lower.contains(pattern))
    {
        return Some("token-like value in config");
    }
    if TOKEN_QUERY_PARAMS
        .iter()
        .any(|pattern| value_lower.contains(pattern))
    {
        return Some("token-like query parameter in URL");
    }
    None
}

fn sensitive_key_name(key: &str) -> String {
    match (key.find('.'), key.rfind('.')) {
        (Some(first), Some(last)) if last > first => {
            format!("{}.{}", &key[..first], &key[last + 1..])
        }
        _ => key.to_owned(),
    }
}

fn url_has_userinfo(value: &str) -> bool {
    let bytes = value.as_bytes();
    let lower = value.to_ascii_lowercase();
    let mut offset = 0usize;
    while let Some(relative) = lower[offset..].find("http") {
        let start = offset + relative;
        let after = &lower[start..];
        let scheme_end = if after.starts_with("https://") {
            start + "https://".len()
        } else if after.starts_with("http://") {
            start + "http://".len()
        } else {
            offset = start + "http".len();
            continue;
        };
        let tail = &value[scheme_end..];
        let tail_lower = &lower[scheme_end..];
        let end = tail_lower
            .find(|ch: char| ch == '/' || ch == '?' || ch == '#' || ch.is_whitespace() || ch == '"')
            .unwrap_or(tail.len());
        if tail[..end].contains('@') {
            return true;
        }
        offset = scheme_end + end.max(1);
        if offset >= bytes.len() {
            break;
        }
    }
    false
}

fn redact_userinfo(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find("://") {
        let (prefix, tail) = rest.split_at(index + 3);
        result.push_str(prefix);
        let end = tail
            .find(|ch: char| ch == '/' || ch == '?' || ch == '#' || ch.is_whitespace() || ch == '"')
            .unwrap_or(tail.len());
        let authority = &tail[..end];
        if let Some(at) = authority.rfind('@') {
            result.push_str("<redacted>");
            result.push_str(&tail[at..]);
        } else {
            result.push_str(authority);
        }
        rest = &tail[end..];
    }
    result.push_str(rest);
    result
}

fn config_path_arg(path: &Path) -> Result<String, BackendError> {
    Ok(strip_verbatim_prefix(path_arg(path)?))
}

fn strip_verbatim_prefix(text: String) -> String {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        text
    }
}

fn display_config_path(git_dir: &Path, file: &Path) -> String {
    file.strip_prefix(git_dir)
        .unwrap_or(file)
        .display()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_config(dir: &Path, name: &str, text: &str) -> PathBuf {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("config parent");
        }
        std::fs::write(&path, text).expect("config");
        path
    }

    fn git_dir() -> tempfile::TempDir {
        tempfile::tempdir().expect("git dir")
    }

    #[test]
    fn strips_windows_verbatim_prefix_before_passing_paths_to_git() {
        assert_eq!(
            strip_verbatim_prefix(r"\\?\C:\repo\.git\config".to_owned()),
            r"C:\repo\.git\config"
        );
        assert_eq!(
            strip_verbatim_prefix(r"\\?\UNC\server\share\config".to_owned()),
            r"\\server\share\config"
        );
        assert_eq!(
            strip_verbatim_prefix("/tmp/repo/.git/config".to_owned()),
            "/tmp/repo/.git/config"
        );
    }

    #[tokio::test]
    async fn flags_credential_urls_and_never_reports_the_secret() {
        let dir = git_dir();
        write_config(
            dir.path(),
            "config",
            "[remote \"origin\"]\n\turl = https://oauth2:glpat-supersecret@gitlab.com/org/repo.git\n",
        );
        let findings = scan_git_config_secrets(dir.path(), &CancellationToken::new())
            .await
            .expect("scan");
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(findings[0].contains("remote.origin.url"), "{findings:?}");
        assert!(!findings[0].contains("glpat-supersecret"), "{findings:?}");
        let error = ensure_no_git_config_secrets(dir.path(), &CancellationToken::new())
            .await
            .expect_err("secret config");
        assert!(matches!(error, BackendError::SecretsInGitConfig(_)));
        assert!(!error.to_string().contains("glpat-supersecret"));
    }

    #[tokio::test]
    async fn flags_extra_header_tokens_and_worktree_config() {
        let dir = git_dir();
        write_config(
            dir.path(),
            "config",
            "[http \"https://github.com\"]\n\textraHeader = Authorization: Bearer topsecret\n",
        );
        write_config(
            dir.path(),
            "worktrees/other/config.worktree",
            "[remote \"origin\"]\n\turl = https://github.com/org/repo.git?private_token=abc123\n",
        );
        let findings = scan_git_config_secrets(dir.path(), &CancellationToken::new())
            .await
            .expect("scan");
        assert_eq!(findings.len(), 2, "{findings:?}");
        assert!(
            findings
                .iter()
                .any(|f| f.to_ascii_lowercase().contains("extraheader"))
        );
        assert!(findings.iter().any(|f| f.contains("remote.origin.url")));
    }

    #[tokio::test]
    async fn allows_branch_names_that_look_sensitive() {
        let dir = git_dir();
        write_config(
            dir.path(),
            "config",
            "[branch \"679-gs-router-broker-password\"]\n\tremote = origin\n\tmerge = refs/heads/679-gs-router-broker-password\n\tvscode-merge-base = origin/main\n[branch \"fix-secret-token\"]\n\tremote = origin\n\tmerge = refs/heads/fix-secret-token\n",
        );
        let findings = scan_git_config_secrets(dir.path(), &CancellationToken::new())
            .await
            .expect("scan");
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[tokio::test]
    async fn flags_sensitive_config_variables() {
        let dir = git_dir();
        write_config(
            dir.path(),
            "config",
            "[remote \"origin\"]\n\tpassword = hunter2\n[credential \"https://github.com\"]\n\ttoken = abc123\n",
        );
        let findings = scan_git_config_secrets(dir.path(), &CancellationToken::new())
            .await
            .expect("scan");
        assert_eq!(findings.len(), 2, "{findings:?}");
        assert!(
            findings
                .iter()
                .any(|f| f.contains("remote.origin.password"))
        );
        assert!(
            findings
                .iter()
                .any(|f| f.contains("credential.https://github.com.token"))
        );
    }

    #[tokio::test]
    async fn allows_clean_urls_and_credential_helpers() {
        let dir = git_dir();
        write_config(
            dir.path(),
            "config",
            "[remote \"ssh\"]\n\turl = git@github.com:org/repo.git\n[remote \"https\"]\n\turl = https://github.com/org/repo.git\n[credential]\n\thelper = store\n",
        );
        let findings = scan_git_config_secrets(dir.path(), &CancellationToken::new())
            .await
            .expect("scan");
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[tokio::test]
    async fn scans_only_repo_local_includes() {
        let dir = git_dir();
        write_config(
            dir.path(),
            "extra.conf",
            "[remote \"origin\"]\n\turl = https://token@github.com/org/repo.git\n",
        );
        write_config(
            dir.path(),
            "config",
            "[include]\n\tpath = extra.conf\n[include]\n\tpath = ../outside.conf\n",
        );
        let outside = dir.path().parent().expect("parent").join("outside.conf");
        let _ = std::fs::write(&outside, "[http]\n\textraHeader = Bearer outside\n");

        let findings = scan_git_config_secrets(dir.path(), &CancellationToken::new())
            .await
            .expect("scan");
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(findings[0].contains("remote.origin.url"), "{findings:?}");
        let _ = std::fs::remove_file(outside);
    }
}

use std::collections::HashMap;
use std::path::Path;

use git_centola_types::{
    CompareMode, DiffRefs, FileContents, ForgeKind, ReviewChanges, ReviewCommitInfo,
    ReviewCompareInfo, ReviewFile, ReviewRequest,
};
use tokio_util::sync::CancellationToken;

use crate::error::BackendError;
use crate::exec::{run_git, run_git_checked};
use crate::repo::{FULL_DIFF_CONTEXT, validate_ref_name};

const FULL_SHA_RE_LEN: usize = 40;

pub fn is_full_commit_hash(value: &str) -> bool {
    let value = value.trim();
    value.len() == FULL_SHA_RE_LEN && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareTarget {
    pub base_sha: String,
    pub head_sha: String,
    pub diff_base_sha: String,
    pub merge_base_sha: Option<String>,
    pub ahead: u32,
    pub behind: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CommitFile {
    path: String,
    old_path: Option<String>,
    status: char,
    binary: bool,
    is_submodule: bool,
}

fn parse_name_status(output: &str) -> Vec<(char, String, Option<String>)> {
    let tokens: Vec<&str> = output.split('\0').collect();
    let mut entries = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        if token.is_empty() {
            index += 1;
            continue;
        }
        let status = token.chars().next().unwrap_or('?');
        if status == 'R' || status == 'C' {
            let old_path = tokens.get(index + 1).copied().unwrap_or_default();
            let path = tokens.get(index + 2).copied().unwrap_or_default();
            index += 3;
            if !path.is_empty() {
                entries.push((status, path.to_owned(), Some(old_path.to_owned())));
            }
        } else {
            let path = tokens.get(index + 1).copied().unwrap_or_default();
            index += 2;
            if !path.is_empty() {
                entries.push((status, path.to_owned(), None));
            }
        }
    }
    entries
}

fn parse_numstat(output: &str) -> Vec<bool> {
    let tokens: Vec<&str> = output.split('\0').collect();
    let mut entries = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        index += 1;
        if token.is_empty() {
            continue;
        }
        let mut fields = token.splitn(3, '\t');
        let Some(additions) = fields.next() else {
            continue;
        };
        let Some(deletions) = fields.next() else {
            continue;
        };
        let path = fields.next().unwrap_or_default();
        if path.is_empty() {
            index += 2;
        }
        entries.push(additions == "-" && deletions == "-");
    }
    entries
}

fn parse_raw_modes(output: &str) -> HashMap<String, String> {
    let tokens: Vec<&str> = output.split('\0').collect();
    let mut modes = HashMap::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        index += 1;
        let Some(meta) = token.strip_prefix(':') else {
            continue;
        };
        let fields: Vec<&str> = meta.split_whitespace().collect();
        let new_mode = fields.get(1).copied().unwrap_or_default();
        let status = fields.get(4).and_then(|value| value.chars().next());
        let mut path = tokens.get(index).copied().unwrap_or_default();
        index += 1;
        if matches!(status, Some('R' | 'C')) {
            path = tokens.get(index).copied().unwrap_or(path);
            index += 1;
        }
        if !path.is_empty() && !new_mode.is_empty() {
            modes.insert(path.to_owned(), new_mode.to_owned());
        }
    }
    modes
}

fn zip_files(name_status: &str, numstat: &str, raw: &str) -> Vec<CommitFile> {
    let names = parse_name_status(name_status);
    let stats = parse_numstat(numstat);
    let modes = parse_raw_modes(raw);
    names
        .into_iter()
        .enumerate()
        .map(|(index, (status, path, old_path))| CommitFile {
            binary: stats.get(index).copied().unwrap_or(false),
            is_submodule: modes.get(&path).is_some_and(|mode| mode == "160000"),
            path,
            old_path,
            status,
        })
        .collect()
}

async fn show_files(
    path: &Path,
    hash: &str,
    first_parent: bool,
    cancel: &CancellationToken,
) -> Result<Vec<CommitFile>, BackendError> {
    let mut common = vec![
        "show".to_owned(),
        "-z".to_owned(),
        "--find-renames".to_owned(),
    ];
    if first_parent {
        common.push("--first-parent".to_owned());
    }
    let mut name_args = common.clone();
    name_args.push("--name-status".to_owned());
    name_args.push("--format=".to_owned());
    name_args.push(hash.to_owned());
    let mut stat_args = common.clone();
    stat_args.push("--numstat".to_owned());
    stat_args.push("--format=".to_owned());
    stat_args.push(hash.to_owned());
    let mut raw_args = common;
    raw_args.push("--raw".to_owned());
    raw_args.push("--format=".to_owned());
    raw_args.push(hash.to_owned());

    let name_status = run_git_checked(path, &name_args, cancel).await?;
    let numstat = run_git_checked(path, &stat_args, cancel).await?;
    let raw = run_git_checked(path, &raw_args, cancel).await?;
    Ok(zip_files(&name_status.stdout, &numstat.stdout, &raw.stdout))
}

async fn diff_files(
    path: &Path,
    base: &str,
    head: &str,
    cancel: &CancellationToken,
) -> Result<Vec<CommitFile>, BackendError> {
    let make = |kind: &str| {
        vec![
            "diff".to_owned(),
            "-z".to_owned(),
            "--find-renames".to_owned(),
            kind.to_owned(),
            base.to_owned(),
            head.to_owned(),
        ]
    };
    let name_status = run_git_checked(path, &make("--name-status"), cancel).await?;
    let numstat = run_git_checked(path, &make("--numstat"), cancel).await?;
    let raw = run_git_checked(path, &make("--raw"), cancel).await?;
    Ok(zip_files(&name_status.stdout, &numstat.stdout, &raw.stdout))
}

async fn commit_patch(
    path: &Path,
    hash: &str,
    file_path: &str,
    old_path: Option<&str>,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let mut args = vec![
        "show".to_owned(),
        "--format=".to_owned(),
        "--no-color".to_owned(),
        "--find-renames".to_owned(),
        "--first-parent".to_owned(),
        FULL_DIFF_CONTEXT.to_owned(),
        hash.to_owned(),
        "--".to_owned(),
        file_path.to_owned(),
    ];
    if let Some(old_path) = old_path.filter(|old| *old != file_path) {
        args.push(old_path.to_owned());
    }
    let output = run_git_checked(path, &args, cancel).await?;
    Ok(output.stdout.trim().to_owned())
}

async fn compare_patch(
    path: &Path,
    target: &CompareTarget,
    file_path: &str,
    old_path: Option<&str>,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let mut args = vec![
        "diff".to_owned(),
        "--no-color".to_owned(),
        "--find-renames".to_owned(),
        FULL_DIFF_CONTEXT.to_owned(),
        target.diff_base_sha.clone(),
        target.head_sha.clone(),
        "--".to_owned(),
        file_path.to_owned(),
    ];
    if let Some(old_path) = old_path.filter(|old| *old != file_path) {
        args.push(old_path.to_owned());
    }
    let output = run_git_checked(path, &args, cancel).await?;
    Ok(output.stdout.trim().to_owned())
}

async fn resolve_commit_ref(
    path: &Path,
    reference: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let name = reference.trim();
    validate_ref_name(name)
        .map_err(|_| BackendError::InvalidInput(format!("Cannot resolve \"{name}\" locally")))?;
    let output = run_git(
        path,
        &[
            "rev-parse".to_owned(),
            "--verify".to_owned(),
            "--end-of-options".to_owned(),
            format!("{name}^{{commit}}"),
        ],
        cancel,
    )
    .await?;
    let sha = output.stdout.trim();
    if output.status.success() && !sha.is_empty() {
        Ok(sha.to_owned())
    } else {
        Err(BackendError::InvalidInput(format!(
            "Cannot resolve \"{name}\" locally — fetch or pull it first."
        )))
    }
}

pub async fn resolve_compare_target(
    path: impl AsRef<Path>,
    base_ref: &str,
    head_ref: &str,
    merge_base: bool,
    cancel: &CancellationToken,
) -> Result<CompareTarget, BackendError> {
    let path = path.as_ref();
    let base_sha = resolve_commit_ref(path, base_ref, cancel).await?;
    let head_sha = resolve_commit_ref(path, head_ref, cancel).await?;
    let (merge_base_sha, diff_base_sha) = if merge_base {
        let output = run_git(
            path,
            &["merge-base".to_owned(), base_sha.clone(), head_sha.clone()],
            cancel,
        )
        .await?;
        let sha = output.stdout.trim();
        if !output.status.success() || sha.is_empty() {
            return Err(BackendError::InvalidInput(format!(
                "No common ancestor between {} and {}",
                base_ref.trim(),
                head_ref.trim()
            )));
        }
        (Some(sha.to_owned()), sha.to_owned())
    } else {
        (None, base_sha.clone())
    };

    let counts = run_git(
        path,
        &[
            "rev-list".to_owned(),
            "--left-right".to_owned(),
            "--count".to_owned(),
            format!("{base_sha}...{head_sha}"),
        ],
        cancel,
    )
    .await?;
    let mut behind = 0;
    let mut ahead = 0;
    if counts.status.success() {
        let mut values = counts.stdout.split_whitespace();
        behind = values
            .next()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        ahead = values
            .next()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
    }

    Ok(CompareTarget {
        base_sha,
        head_sha,
        diff_base_sha,
        merge_base_sha,
        ahead,
        behind,
    })
}

pub async fn review_changes_for_commit(
    path: impl AsRef<Path>,
    hash: &str,
    forge: ForgeKind,
    cancel: &CancellationToken,
) -> Result<ReviewChanges, BackendError> {
    let path = path.as_ref();
    let requested = hash.trim();
    if !is_full_commit_hash(requested) {
        return Err(BackendError::InvalidInput("Invalid commit hash".to_owned()));
    }
    let verify = run_git(
        path,
        &[
            "rev-parse".to_owned(),
            "--verify".to_owned(),
            format!("{requested}^{{commit}}"),
        ],
        cancel,
    )
    .await?;
    let sha = verify.stdout.trim();
    if !verify.status.success() || sha.is_empty() {
        return Err(BackendError::InvalidInput(format!(
            "Commit {} is not available locally",
            &requested[..requested.len().min(10)]
        )));
    }
    let sha = sha.to_owned();

    let meta = run_git_checked(
        path,
        &[
            "show".to_owned(),
            "-s".to_owned(),
            "--format=%s%x00%an%x00%at".to_owned(),
            sha.clone(),
        ],
        cancel,
    )
    .await?;
    let mut parts = meta.stdout.split('\0');
    let subject = parts.next().unwrap_or_default().trim_end().to_owned();
    let author = parts.next().unwrap_or_default().trim_end().to_owned();
    let timestamp: i64 = parts
        .next()
        .unwrap_or_default()
        .trim()
        .parse()
        .unwrap_or_default();

    let base = run_git(
        path,
        &[
            "rev-parse".to_owned(),
            "--verify".to_owned(),
            format!("{sha}^"),
        ],
        cancel,
    )
    .await
    .ok()
    .filter(|output| output.status.success())
    .map(|output| output.stdout.trim().to_owned())
    .filter(|value| !value.is_empty());

    let files = show_files(path, &sha, true, cancel).await?;
    let mut review_files = Vec::with_capacity(files.len());
    for file in files {
        let old_path = file.old_path.clone().unwrap_or_else(|| file.path.clone());
        let diff = if file.binary || file.is_submodule {
            String::new()
        } else {
            commit_patch(path, &sha, &file.path, file.old_path.as_deref(), cancel)
                .await
                .unwrap_or_default()
        };
        review_files.push(ReviewFile {
            old_path,
            new_path: file.path.clone(),
            new_file: file.status == 'A',
            deleted_file: file.status == 'D',
            renamed_file: file.status == 'R' || file.status == 'C',
            diff,
            binary: None,
            is_submodule: None,
        });
    }

    let short_hash = sha.chars().take(8).collect::<String>();
    let commit = ReviewCommitInfo {
        hash: sha.clone(),
        short_hash: short_hash.clone(),
        subject: subject.clone(),
        author: author.clone(),
        timestamp,
        base_hash: base.clone(),
    };
    Ok(ReviewChanges {
        forge,
        mr: ReviewRequest {
            iid: 0,
            title: subject,
            author,
            source_branch: short_hash,
            target_branch: base
                .as_deref()
                .map(|value| value.chars().take(8).collect())
                .unwrap_or_default(),
            state: "commit".to_owned(),
            web_url: String::new(),
            updated_at: if timestamp > 0 {
                timestamp_to_iso(timestamp)
            } else {
                String::new()
            },
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        },
        files: review_files,
        diff_refs: DiffRefs {
            base_sha: base.clone().unwrap_or_default(),
            head_sha: sha,
            start_sha: base.unwrap_or_default(),
        },
        commit: Some(commit),
        compare: None,
    })
}

pub async fn review_changes_for_compare(
    path: impl AsRef<Path>,
    base_ref: &str,
    head_ref: &str,
    merge_base: bool,
    forge: ForgeKind,
    cancel: &CancellationToken,
) -> Result<ReviewChanges, BackendError> {
    let path = path.as_ref();
    let target = resolve_compare_target(path, base_ref, head_ref, merge_base, cancel).await?;
    let files = diff_files(path, &target.diff_base_sha, &target.head_sha, cancel).await?;
    let mut review_files = Vec::with_capacity(files.len());
    for file in files {
        let old_path = file.old_path.clone().unwrap_or_else(|| file.path.clone());
        let diff = if file.binary || file.is_submodule {
            String::new()
        } else {
            compare_patch(path, &target, &file.path, file.old_path.as_deref(), cancel)
                .await
                .unwrap_or_default()
        };
        review_files.push(ReviewFile {
            old_path,
            new_path: file.path.clone(),
            new_file: file.status == 'A',
            deleted_file: file.status == 'D',
            renamed_file: file.status == 'R' || file.status == 'C',
            diff,
            binary: Some(file.binary),
            is_submodule: Some(file.is_submodule),
        });
    }

    let compare = ReviewCompareInfo {
        base_ref: base_ref.trim().to_owned(),
        head_ref: head_ref.trim().to_owned(),
        base_sha: target.base_sha.clone(),
        head_sha: target.head_sha.clone(),
        merge_base_sha: target.merge_base_sha.clone(),
        mode: if merge_base {
            CompareMode::MergeBase
        } else {
            CompareMode::Direct
        },
        ahead: target.ahead,
        behind: target.behind,
    };

    Ok(ReviewChanges {
        forge,
        mr: ReviewRequest {
            iid: 0,
            title: format!("{} → {}", base_ref.trim(), head_ref.trim()),
            author: String::new(),
            source_branch: head_ref.trim().to_owned(),
            target_branch: base_ref.trim().to_owned(),
            state: "compare".to_owned(),
            web_url: String::new(),
            updated_at: String::new(),
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        },
        files: review_files,
        diff_refs: DiffRefs {
            base_sha: target
                .merge_base_sha
                .clone()
                .unwrap_or_else(|| target.base_sha.clone()),
            head_sha: target.head_sha.clone(),
            start_sha: target.base_sha,
        },
        commit: None,
        compare: Some(compare),
    })
}

pub async fn file_contents_between(
    path: impl AsRef<Path>,
    base_ref: &str,
    head_ref: &str,
    file_path: &str,
    old_path: Option<&str>,
    cancel: &CancellationToken,
) -> Result<FileContents, BackendError> {
    let path = path.as_ref();
    let head = resolve_content_ref(path, head_ref, cancel).await?;
    let head = head.ok_or_else(|| {
        BackendError::InvalidInput("The reviewed head commit is not available locally".to_owned())
    })?;
    let wants_base = !base_ref.trim().is_empty();
    let base = resolve_content_ref(path, base_ref, cancel).await?;
    if wants_base && base.is_none() {
        return Err(BackendError::InvalidInput(
            "The reviewed base commit is not available locally".to_owned(),
        ));
    }
    let source = old_path
        .filter(|old| *old != file_path)
        .unwrap_or(file_path);
    let original = match &base {
        Some(base) => read_blob(path, base, source, cancel).await,
        None => None,
    };
    let modified = read_blob(path, &head, file_path, cancel).await;
    let binary = [&original, &modified]
        .into_iter()
        .flatten()
        .any(|text| text.as_bytes().iter().take(8000).any(|byte| *byte == 0));
    Ok(FileContents {
        path: file_path.to_owned(),
        original: if binary { None } else { original },
        modified: if binary { None } else { modified },
        binary,
    })
}

async fn resolve_content_ref(
    path: &Path,
    reference: &str,
    cancel: &CancellationToken,
) -> Result<Option<String>, BackendError> {
    let reference = reference.trim();
    if reference.is_empty() {
        return Ok(None);
    }
    let output = run_git(
        path,
        &[
            "rev-parse".to_owned(),
            "--verify".to_owned(),
            format!("{reference}^{{commit}}"),
        ],
        cancel,
    )
    .await?;
    let sha = output.stdout.trim();
    Ok((output.status.success() && !sha.is_empty()).then(|| sha.to_owned()))
}

async fn read_blob(
    path: &Path,
    sha: &str,
    file_path: &str,
    cancel: &CancellationToken,
) -> Option<String> {
    run_git(
        path,
        &["show".to_owned(), format!("{sha}:{file_path}")],
        cancel,
    )
    .await
    .ok()
    .filter(|output| output.status.success())
    .map(|output| output.stdout)
}

fn timestamp_to_iso(timestamp: i64) -> String {
    use std::time::{Duration, UNIX_EPOCH};
    UNIX_EPOCH
        .checked_add(Duration::from_secs(timestamp.max(0) as u64))
        .and_then(|time| {
            let secs = time.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
            Some(format_timestamp(secs))
        })
        .unwrap_or_default()
}

fn format_timestamp(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let remainder = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        remainder / 3600,
        (remainder % 3600) / 60,
        remainder % 60
    )
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use std::process::Command as ProcessCommand;

    use super::*;

    fn git(cwd: &Path, args: &[&str]) {
        let output = ProcessCommand::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
            .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00+0000")
            .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00+0000")
            .output()
            .expect("git");
        assert!(
            output.status.success(),
            "git {:?}: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn recognizes_full_commit_hashes() {
        assert!(is_full_commit_hash(
            "0123456789abcdef0123456789abcdef01234567"
        ));
        assert!(!is_full_commit_hash("abc123"));
        assert!(!is_full_commit_hash(
            "0123456789abcdef0123456789abcdef0123456g"
        ));
    }

    #[tokio::test]
    async fn builds_commit_and_compare_review_targets() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path();
        git(root, &["init", "--initial-branch=main"]);
        std::fs::write(root.join("a.txt"), "one\n").expect("write");
        git(root, &["add", "a.txt"]);
        git(root, &["commit", "-m", "Initial"]);
        let base = git_output(root, &["rev-parse", "HEAD"]);
        std::fs::write(root.join("a.txt"), "one\ntwo\n").expect("write");
        git(root, &["commit", "-am", "Second"]);
        let head = git_output(root, &["rev-parse", "HEAD"]);

        let cancel = CancellationToken::new();
        let commit = review_changes_for_commit(root, &head, ForgeKind::GitLab, &cancel)
            .await
            .expect("commit review");
        assert_eq!(commit.files.len(), 1);
        assert!(commit.files[0].diff.contains("+two"));
        assert_eq!(
            commit.commit.as_ref().map(|info| info.base_hash.clone()),
            Some(Some(base.clone()))
        );

        let compare =
            review_changes_for_compare(root, &base, &head, false, ForgeKind::GitHub, &cancel)
                .await
                .expect("compare review");
        assert_eq!(compare.forge, ForgeKind::GitHub);
        assert_eq!(
            compare.compare.as_ref().map(|info| info.mode),
            Some(CompareMode::Direct)
        );
        assert!(compare.files[0].diff.contains("+two"));

        let contents = file_contents_between(root, &base, &head, "a.txt", None, &cancel)
            .await
            .expect("contents");
        assert_eq!(contents.original.as_deref(), Some("one\n"));
        assert_eq!(contents.modified.as_deref(), Some("one\ntwo\n"));
    }

    fn git_output(cwd: &Path, args: &[&str]) -> String {
        let output = ProcessCommand::new("git")
            .args(args)
            .current_dir(cwd)
            .output()
            .expect("git");
        assert!(output.status.success());
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }
}

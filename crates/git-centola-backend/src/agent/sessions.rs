use crate::LockExt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use git_centola_types::{SessionKind, SessionState, StoredSession};
use serde_json::Value;

use crate::agent::model_log::remove_prompt_journal;
use crate::error::BackendError;

pub const MAX_SESSIONS_PER_REPO: usize = 12;

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

fn session_file(dir: &Path, id: &str) -> Option<PathBuf> {
    is_valid_id(id).then(|| dir.join(format!("{id}.json")))
}

pub fn read(dir: &Path, id: &str) -> Option<StoredSession> {
    let file = session_file(dir, id)?;
    let bytes = fs::read(file).ok()?;
    serde_json::from_slice(&bytes).ok()
}

const RESERVED_KEYS: [&str; 4] = ["id", "repoPath", "createdAt", "updatedAt"];

fn is_review_session(session: &StoredSession) -> bool {
    session.kind() == Some(SessionKind::Reviewer)
}

fn is_agent_session(session: &StoredSession) -> bool {
    session.kind() == Some(SessionKind::Coder)
}

fn is_audit_session(session: &StoredSession) -> bool {
    session.kind() == Some(SessionKind::Auditor)
}

fn agent_resumable(session: &StoredSession) -> bool {
    session.content.get("state").and_then(Value::as_str) == Some("paused")
        && session
            .content
            .get("checkpoint")
            .is_some_and(|checkpoint| !checkpoint.is_null())
}

pub fn write(dir: &Path, session: &StoredSession) -> Result<(), BackendError> {
    let file = session_file(dir, &session.id).ok_or_else(|| {
        BackendError::InvalidInput(format!("{} is not a valid session id", session.id))
    })?;
    if let Some(key) = RESERVED_KEYS
        .iter()
        .find(|key| session.content.contains_key(**key))
    {
        return Err(BackendError::InvalidInput(format!(
            "session content may not contain the reserved key {key}"
        )));
    }
    fs::create_dir_all(dir)?;
    crate::paths::restrict_permissions(dir, 0o700)?;

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
    static WRITE_LOCK: Mutex<()> = Mutex::new(());
    let existed = file.exists();
    let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_path = file.with_extension(format!("json.tmp.{}.{unique}", std::process::id()));
    let bytes = serde_json::to_vec(session)?;
    {
        let _guard = WRITE_LOCK.lock_or_recover();
        fs::write(&temp_path, bytes)?;
        crate::paths::restrict_permissions(&temp_path, 0o600)?;
        fs::rename(&temp_path, &file)?;
    }
    if !existed {
        prune(dir, &session.repo_path);
    }
    Ok(())
}

pub fn delete(dir: &Path, id: &str) -> bool {
    let removed = session_file(dir, id)
        .and_then(|file| fs::remove_file(file).ok())
        .is_some();
    if removed {
        remove_prompt_journal(dir, id);
    }
    removed
}

pub fn list(dir: &Path, repo_path: &Path) -> Vec<StoredSession> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut sessions = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        let Some(session) = read(dir, id) else {
            continue;
        };
        if session.repo_path == repo_path {
            sessions.push(session);
        }
    }
    sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
    sessions
}

pub fn prune(dir: &Path, repo_path: &Path) {
    let mut reviews = 0usize;
    let mut agents = 0usize;
    let mut audits = 0usize;
    let mut others = 0usize;
    for session in list(dir, repo_path) {
        let bucket = if is_review_session(&session) {
            &mut reviews
        } else if is_agent_session(&session) {
            &mut agents
        } else if is_audit_session(&session) {
            &mut audits
        } else {
            &mut others
        };
        *bucket += 1;
        if *bucket > MAX_SESSIONS_PER_REPO {
            // A paused agent checkpoint is the resume surface: never drop it
            // just because the bucket is full.
            if is_agent_session(&session) && agent_resumable(&session) {
                continue;
            }
            if (is_review_session(&session) || is_audit_session(&session))
                && let Some(worktree) = session.content.get("worktree").and_then(|value| {
                    serde_json::from_value::<crate::agent::workspace::AgentWorkspace>(value.clone())
                        .ok()
                })
            {
                worktree.discard_blocking();
            }
            if is_agent_session(&session)
                && let Some(config) = session.content.get("config").and_then(|value| {
                    serde_json::from_value::<crate::agent::coder::AgentRunConfig>(value.clone())
                        .ok()
                })
                && !config.live
                && !config.main_worktree
            {
                // A live session runs in the user's own checkout, so pruned
                // saved entries must not remove any worktree or branch.
                let workspace = crate::agent::workspace::AgentWorkspace {
                    root: crate::agent::workspace::worktree_root_for_restore(
                        &config.repo,
                        &config.job_id,
                        config.worktree_root.as_deref(),
                    ),
                    repo: config.repo,
                    base_ref: config.base_ref,
                    branch: crate::agent::workspace::branch_name(&config.job_id),
                    run_id: config.job_id,
                };
                workspace.discard_blocking();
            }
            delete(dir, &session.id);
        }
    }
}

/// Reopen sessions left `running` by a previous process as `paused`.
pub fn mark_interrupted(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        let Some(mut session) = read(dir, id) else {
            continue;
        };
        if is_agent_session(&session) {
            let state = session.content.get("state").and_then(Value::as_str);
            if matches!(state, Some("running" | "awaiting_input")) {
                session
                    .content
                    .insert("state".to_owned(), Value::String("paused".to_owned()));
                let _ = write(dir, &session);
            }
            continue;
        }
        if session.job_state() != Some(SessionState::Running) {
            continue;
        }
        session.set_job_state(SessionState::Paused);
        session.clear_job_error();
        let _ = write(dir, &session);
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn session(id: &str, repo: &Path, updated_at: u64) -> StoredSession {
        let mut content = serde_json::Map::new();
        content.insert(
            "job".to_owned(),
            json!({ "state": "done", "error": "stale" }),
        );
        StoredSession {
            id: id.to_owned(),
            repo_path: repo.to_path_buf(),
            created_at: 1,
            updated_at,
            content,
        }
    }

    #[test]
    fn round_trips_and_deletes_sessions() {
        let directory = tempfile::tempdir().expect("tempdir");
        let repo = directory.path().join("repo");
        let sessions = directory.path().join("sessions");
        let value = session("s1", &repo, 10);

        write(&sessions, &value).expect("write");
        assert_eq!(read(&sessions, "s1"), Some(value));
        assert_eq!(list(&sessions, &repo).len(), 1);
        assert!(delete(&sessions, "s1"));
        assert!(read(&sessions, "s1").is_none());
        assert!(!delete(&sessions, "s1"));
    }

    #[test]
    fn rejects_unsafe_session_ids() {
        let directory = tempfile::tempdir().expect("tempdir");
        let sessions = directory.path().join("sessions");
        let value = session("../escape", directory.path(), 10);
        assert!(write(&sessions, &value).is_err());
        assert!(read(&sessions, "../escape").is_none());
    }

    #[test]
    fn keeps_only_the_newest_sessions_per_repo() {
        let directory = tempfile::tempdir().expect("tempdir");
        let repo = directory.path().join("repo");
        let sessions = directory.path().join("sessions");
        let other = directory.path().join("other");

        for index in 0..15 {
            write(&sessions, &session(&format!("s{index}"), &repo, index)).expect("write");
        }
        write(&sessions, &session("other", &other, 1)).expect("write other");

        let kept = list(&sessions, &repo);
        assert_eq!(kept.len(), MAX_SESSIONS_PER_REPO);
        assert_eq!(kept[0].id, "s14");
        assert_eq!(kept.last().expect("last").id, "s3");
        assert_eq!(list(&sessions, &other).len(), 1);
    }

    #[test]
    fn reopens_running_sessions_as_paused() {
        let directory = tempfile::tempdir().expect("tempdir");
        let repo = directory.path().join("repo");
        let sessions = directory.path().join("sessions");

        let mut running = session("running", &repo, 10);
        running.set_job_state(SessionState::Running);
        write(&sessions, &running).expect("write");
        let done = session("done", &repo, 11);
        write(&sessions, &done).expect("write");

        mark_interrupted(&sessions);

        let reopened = read(&sessions, "running").expect("read");
        assert_eq!(reopened.job_state(), Some(SessionState::Paused));
        assert_eq!(reopened.updated_at, 10);
        assert_eq!(reopened.content["job"]["error"], serde_json::Value::Null);

        let untouched = read(&sessions, "done").expect("read");
        assert_eq!(untouched.job_state(), Some(SessionState::Done));
        assert_eq!(untouched.updated_at, 11);
    }

    #[test]
    fn review_and_chat_sessions_have_separate_budgets() {
        let directory = tempfile::tempdir().expect("tempdir");
        let repo = directory.path().join("repo");
        let sessions = directory.path().join("sessions");

        for index in 0..15 {
            write(&sessions, &session(&format!("chat{index}"), &repo, index)).expect("chat");
            let mut review = session(&format!("review{index}"), &repo, index);
            review
                .content
                .insert("changes".to_owned(), serde_json::json!({}));
            write(&sessions, &review).expect("review");
        }

        let kept = list(&sessions, &repo);
        let reviews = kept
            .iter()
            .filter(|session| session.id.starts_with("review"))
            .count();
        let chats = kept
            .iter()
            .filter(|session| session.id.starts_with("chat"))
            .count();
        assert_eq!(reviews, MAX_SESSIONS_PER_REPO);
        assert_eq!(chats, MAX_SESSIONS_PER_REPO);
    }

    #[test]
    fn classifies_explicit_and_legacy_session_kinds() {
        let directory = tempfile::tempdir().expect("tempdir");
        let repo = directory.path().join("repo");

        let mut legacy_review = session("legacy", &repo, 1);
        legacy_review
            .content
            .insert("changes".to_owned(), serde_json::json!({}));
        assert_eq!(legacy_review.kind(), Some(SessionKind::Reviewer));

        let mut explicit_review = legacy_review.clone();
        explicit_review.id = "review".to_owned();
        explicit_review
            .content
            .insert("kind".to_owned(), serde_json::json!("review"));
        assert_eq!(explicit_review.kind(), Some(SessionKind::Reviewer));

        let mut agent = session("agent", &repo, 2);
        agent
            .content
            .insert("kind".to_owned(), serde_json::json!("agent"));
        assert_eq!(agent.kind(), Some(SessionKind::Coder));

        let other = session("chat", &repo, 3);
        assert_eq!(other.kind(), None);
    }

    #[test]
    fn deletes_the_prompt_journal_with_the_session() {
        let directory = tempfile::tempdir().expect("tempdir");
        let repo = directory.path().join("repo");
        let sessions = directory.path().join("sessions");
        write(&sessions, &session("s1", &repo, 10)).expect("write");
        let journal = sessions.join("s1.prompts.jsonl");
        fs::write(&journal, "{}\n").expect("journal");
        assert!(delete(&sessions, "s1"));
        assert!(!journal.exists());
    }

    #[test]
    fn rejects_reserved_content_keys() {
        let directory = tempfile::tempdir().expect("tempdir");
        let sessions = directory.path().join("sessions");
        let mut value = session("s1", directory.path(), 1);
        value
            .content
            .insert("id".to_owned(), serde_json::json!("other"));
        let error = write(&sessions, &value).expect_err("reserved key must be rejected");
        assert!(error.to_string().contains("reserved key"), "{error}");
    }

    #[test]
    fn concurrent_persists_leave_a_parseable_file() {
        let directory = tempfile::tempdir().expect("tempdir");
        let repo = directory.path().join("repo");
        let sessions = directory.path().join("sessions");

        let mut handles = Vec::new();
        for index in 0..16 {
            let sessions = sessions.clone();
            let repo = repo.clone();
            handles.push(std::thread::spawn(move || {
                let mut value = session("shared", &repo, index);
                value.content.insert(
                    "payload".to_owned(),
                    serde_json::json!("x".repeat(64 * 1024)),
                );
                write(&sessions, &value).expect("write");
            }));
        }
        for handle in handles {
            handle.join().expect("thread");
        }

        assert!(read(&sessions, "shared").is_some(), "session must parse");
        let leftover = fs::read_dir(&sessions)
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp"))
            .count();
        assert_eq!(leftover, 0, "temp files must be cleaned up");
    }

    #[cfg(unix)]
    #[test]
    fn restricts_session_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().expect("tempdir");
        let sessions = directory.path().join("sessions");
        write(&sessions, &session("s1", directory.path(), 10)).expect("write");

        let file_mode = fs::metadata(sessions.join("s1.json"))
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        let dir_mode = fs::metadata(&sessions)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600);
        assert_eq!(dir_mode, 0o700);
    }
}

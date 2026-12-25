use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use git_centola_types::{RunJobState, SessionSummary};

use crate::LockExt;
use crate::agent::engine::budget::provider_context_window;
use crate::agent::engine::guards::MAX_LIVE_JOBS;
use crate::agent::engine::run::{RunHandle, RunSession};
use crate::agent::model_log::load_prompt_journal;
use crate::agent::sessions;
use crate::error::BackendError;

pub(crate) type Jobs<S> = Mutex<HashMap<String, Arc<RunHandle<S>>>>;

pub(crate) fn live<S: RunSession>(jobs: &Jobs<S>, id: &str) -> Option<Arc<RunHandle<S>>> {
    jobs.lock_or_recover().get(id).cloned()
}

pub(crate) fn insert<S: RunSession>(jobs: &Jobs<S>, handle: Arc<RunHandle<S>>) {
    let id = handle.with_record(|record| record.id().to_owned());
    let mut jobs = jobs.lock_or_recover();
    jobs.insert(id, handle);
    if jobs.len() > MAX_LIVE_JOBS {
        let removable = jobs.iter().find_map(|(key, value)| {
            let state = value.with_record(|record| record.job_state());
            (!matches!(state, RunJobState::Running | RunJobState::Paused)).then(|| key.clone())
        });
        if let Some(key) = removable {
            jobs.remove(&key);
        }
    }
}

pub(crate) fn load_handle<S: RunSession>(
    sessions_dir: &Path,
    jobs: &Jobs<S>,
    id: &str,
) -> Option<Arc<RunHandle<S>>> {
    if let Some(handle) = live(jobs, id) {
        return Some(handle);
    }
    let stored = sessions::read(sessions_dir, id)?;
    let session = S::from_stored(&stored)?;
    let journal = load_prompt_journal(sessions_dir, id);
    let handle = Arc::new(RunHandle::new(session, sessions_dir.to_path_buf(), journal));
    insert(jobs, handle.clone());
    Some(handle)
}

pub(crate) fn sessions_for_repo<S: RunSession>(
    sessions_dir: &Path,
    jobs: &Jobs<S>,
    repo_path: &Path,
) -> Vec<S> {
    let mut sessions: Vec<S> = Vec::new();
    let mut seen = HashSet::new();
    for stored in sessions::list(sessions_dir, repo_path) {
        let Some(session) = S::from_stored(&stored) else {
            continue;
        };
        if session.repo_path() == repo_path {
            seen.insert(session.id().to_owned());
            sessions.push(session);
        }
    }
    for handle in jobs.lock_or_recover().values() {
        let session = handle.snapshot();
        if session.repo_path() == repo_path && seen.insert(session.id().to_owned()) {
            sessions.push(session);
        }
    }
    sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_at()));
    sessions
}

pub(crate) fn summaries_for_repo<S: RunSession>(
    sessions_dir: &Path,
    jobs: &Jobs<S>,
    repo_path: &Path,
) -> Vec<SessionSummary> {
    let mut out: Vec<SessionSummary> = sessions_for_repo(sessions_dir, jobs, repo_path)
        .iter()
        .map(RunSession::session_summary)
        .collect();
    out.sort_by(|left, right| {
        right
            .updated_at
            .cmp(&left.updated_at)
            .then_with(|| left.id.cmp(&right.id))
    });
    out
}

pub(crate) async fn delete_session<S: RunSession>(
    sessions_dir: &Path,
    jobs: &Jobs<S>,
    repo_path: &Path,
    id: &str,
) -> bool {
    let live = live(jobs, id);
    let session = match &live {
        Some(handle) => {
            let session = handle.snapshot();
            if session.repo_path() != repo_path || session.job_state() == RunJobState::Running {
                return false;
            }
            Some(session)
        }
        None => sessions::read(sessions_dir, id)
            .filter(|stored| stored.repo_path == repo_path)
            .and_then(|stored| S::from_stored(&stored)),
    };
    let stored_matches = live.is_some() || session.is_some();
    if !stored_matches || !sessions::delete(sessions_dir, id) {
        return false;
    }
    if live.is_some() {
        jobs.lock_or_recover().remove(id);
    }
    if let Some(worktree) = session.and_then(|session| session.worktree().cloned()) {
        let _ = worktree.discard().await;
    }
    true
}

pub(crate) fn repo_of<S: RunSession>(
    sessions_dir: &Path,
    jobs: &Jobs<S>,
    id: &str,
) -> Option<PathBuf> {
    if let Some(handle) = live(jobs, id) {
        return Some(handle.with_record(|record| record.repo_path().to_path_buf()));
    }
    sessions::read(sessions_dir, id).map(|stored| stored.repo_path)
}

/// True when any live job for `repo_path` is still running, so closing the
/// repository must wait for it or the user must cancel it first.
pub(crate) fn has_running_for_repo<S: RunSession>(jobs: &Jobs<S>, repo_path: &Path) -> bool {
    jobs.lock_or_recover().values().any(|handle| {
        handle.with_record(|record| {
            record.job_state() == RunJobState::Running && record.repo_path() == repo_path
        })
    })
}

pub(crate) fn shutdown<S: RunSession>(jobs: &Jobs<S>) {
    for handle in jobs.lock_or_recover().values() {
        handle.token().cancel();
    }
}

/// Stop and forget every live job for `repo_path` so closing a repository does
/// not leave a harness running against it. Session files stay on disk.
pub(crate) fn close_for_repo<S: RunSession>(jobs: &Jobs<S>, repo_path: &Path) -> usize {
    let mut jobs = jobs.lock_or_recover();
    let ids: Vec<String> = jobs
        .iter()
        .filter(|(_, handle)| handle.with_record(|record| record.repo_path() == repo_path))
        .map(|(id, _)| id.clone())
        .collect();
    for id in &ids {
        if let Some(handle) = jobs.remove(id) {
            handle.control.bump_generation();
            handle.stop(true);
        }
    }
    ids.len()
}

pub(crate) fn new_session_id<S: RunSession>(
    sessions_dir: &Path,
    jobs: &Jobs<S>,
    prefix: &str,
) -> String {
    for index in 1.. {
        let id = format!("{prefix}{:x}{:x}", sessions::now_ms(), index);
        if sessions::read(sessions_dir, &id).is_none() && !jobs.lock_or_recover().contains_key(&id)
        {
            return id;
        }
    }
    unreachable!("session id space exhausted")
}

pub(crate) fn restore<S: RunSession>(
    sessions_dir: &Path,
    jobs: &Jobs<S>,
) -> Result<(), BackendError> {
    let Ok(entries) = std::fs::read_dir(sessions_dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        let Some(stored) = sessions::read(sessions_dir, id) else {
            continue;
        };
        let Some(mut session) = S::from_stored(&stored) else {
            continue;
        };
        session.restore_interrupted();
        let journal = load_prompt_journal(sessions_dir, id);
        let handle = Arc::new(RunHandle::new(session, sessions_dir.to_path_buf(), journal));
        jobs.lock_or_recover().insert(id.to_owned(), handle);
    }
    Ok(())
}

pub(crate) fn pause<S: RunSession>(handle: &RunHandle<S>) -> bool {
    if !handle.running() {
        return false;
    }
    handle.control.bump_generation();
    {
        let mut record = handle.record.lock_or_recover();
        record.set_job_state(RunJobState::Paused);
    }
    handle.stop(false);
    handle.persist();
    true
}

pub(crate) fn cancel<S: RunSession>(handle: &RunHandle<S>, allow_paused: bool) -> bool {
    let state = handle.with_record(|record| record.job_state());
    let allowed = state == RunJobState::Running || (allow_paused && state == RunJobState::Paused);
    if !allowed {
        return false;
    }
    handle.control.bump_generation();
    {
        let mut record = handle.record.lock_or_recover();
        record.set_job_state(RunJobState::Cancelled);
        record.set_checkpoint(None);
    }
    handle.stop(true);
    handle.persist();
    true
}

pub(crate) fn prepare_resume<S: RunSession>(
    handle: &RunHandle<S>,
    provider: &crate::config::StoredProvider,
) {
    handle.control.reset_for_resume();
    handle.control.bump_generation();
    let mut record = handle.record.lock_or_recover();
    record.set_job_state(RunJobState::Running);
    record.set_job_error(None);
    record.ensure_provider_id(&provider.id);
    record.set_context_window(provider_context_window(provider));
}

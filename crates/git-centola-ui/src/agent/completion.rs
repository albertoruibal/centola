use std::collections::HashMap;

use git_centola_types::{AgentJobState, AuditJobState, RepoId, ReviewJobState};

use super::AgentWindowState;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum AgentJobKey {
    Coder { repo: RepoId, job_id: String },
    Reviewer { repo: RepoId, job_id: String },
    Auditor { repo: RepoId, job_id: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JobPhase {
    Active,
    Waiting,
    Finished,
    Stopped,
}

#[derive(Debug, Default)]
pub(crate) struct AgentCompletionWatcher {
    phases: HashMap<AgentJobKey, JobPhase>,
}

impl AgentCompletionWatcher {
    pub(crate) fn observe(
        &mut self,
        observations: impl IntoIterator<Item = (AgentJobKey, JobPhase)>,
    ) -> bool {
        let mut next = HashMap::new();
        let mut finished = false;
        for (key, phase) in observations {
            if self.phases.get(&key) == Some(&JobPhase::Active) && phase == JobPhase::Finished {
                finished = true;
            }
            next.insert(key, phase);
        }
        self.phases = next;
        finished
    }

    pub(crate) fn observe_windows(
        &mut self,
        coder: &AgentWindowState,
        reviewer: &AgentWindowState,
        auditor: &AgentWindowState,
    ) -> bool {
        let mut observations = Vec::new();
        for session in &coder.sessions {
            let Some(agent) = session.coder.as_ref() else {
                continue;
            };
            for job in &agent.jobs {
                observations.push((
                    AgentJobKey::Coder {
                        repo: session.repo,
                        job_id: job.id.clone(),
                    },
                    coder_phase(&job.state),
                ));
            }
        }
        for session in &reviewer.sessions {
            let Some(job) = session.job.as_ref() else {
                continue;
            };
            observations.push((
                AgentJobKey::Reviewer {
                    repo: session.repo,
                    job_id: job.id.clone(),
                },
                review_phase(job.state),
            ));
        }
        for session in &auditor.sessions {
            let Some(job) = session
                .auditor
                .as_ref()
                .and_then(|auditor| auditor.job.as_ref())
            else {
                continue;
            };
            observations.push((
                AgentJobKey::Auditor {
                    repo: session.repo,
                    job_id: job.id.clone(),
                },
                audit_phase(job.state),
            ));
        }
        self.observe(observations)
    }
}

fn coder_phase(state: &AgentJobState) -> JobPhase {
    match state {
        AgentJobState::Running => JobPhase::Active,
        AgentJobState::AwaitingInput { .. } | AgentJobState::Paused { .. } => JobPhase::Waiting,
        AgentJobState::Done { .. } => JobPhase::Finished,
        AgentJobState::Cancelled { .. } | AgentJobState::Failed { .. } => JobPhase::Stopped,
    }
}

fn review_phase(state: ReviewJobState) -> JobPhase {
    match state {
        ReviewJobState::Running => JobPhase::Active,
        ReviewJobState::Paused => JobPhase::Waiting,
        ReviewJobState::Done => JobPhase::Finished,
        ReviewJobState::Error | ReviewJobState::Cancelled => JobPhase::Stopped,
    }
}

fn audit_phase(state: AuditJobState) -> JobPhase {
    match state {
        AuditJobState::Running => JobPhase::Active,
        AuditJobState::Paused => JobPhase::Waiting,
        AuditJobState::Done => JobPhase::Finished,
        AuditJobState::Error | AuditJobState::Cancelled => JobPhase::Stopped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str) -> AgentJobKey {
        AgentJobKey::Coder {
            repo: RepoId(1),
            job_id: id.to_owned(),
        }
    }

    #[test]
    fn first_sighting_of_a_finished_job_is_silent() {
        let mut watcher = AgentCompletionWatcher::default();
        assert!(!watcher.observe([(key("done"), JobPhase::Finished)]));
    }

    #[test]
    fn active_to_finished_notifies_once() {
        let mut watcher = AgentCompletionWatcher::default();
        assert!(!watcher.observe([(key("job"), JobPhase::Active)]));
        assert!(watcher.observe([(key("job"), JobPhase::Finished)]));
        assert!(!watcher.observe([(key("job"), JobPhase::Finished)]));
    }

    #[test]
    fn waiting_stopped_and_restarted_jobs_do_not_notify() {
        let mut watcher = AgentCompletionWatcher::default();
        assert!(!watcher.observe([(key("waiting"), JobPhase::Active)]));
        assert!(!watcher.observe([(key("waiting"), JobPhase::Waiting)]));
        assert!(!watcher.observe([(key("waiting"), JobPhase::Finished)]));
        assert!(!watcher.observe([(key("stopped"), JobPhase::Active)]));
        assert!(!watcher.observe([(key("stopped"), JobPhase::Stopped)]));
    }

    #[test]
    fn multiple_jobs_ending_together_notify_once() {
        let mut watcher = AgentCompletionWatcher::default();
        assert!(!watcher.observe([
            (key("one"), JobPhase::Active),
            (key("two"), JobPhase::Active),
        ]));
        assert!(watcher.observe([
            (key("one"), JobPhase::Finished),
            (key("two"), JobPhase::Finished),
        ]));
    }
}

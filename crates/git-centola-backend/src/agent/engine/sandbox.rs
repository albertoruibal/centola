use std::path::PathBuf;

use git_centola_types::AgentSettings;
use serde::{Deserialize, Serialize};

use crate::agent::sandbox::SandboxRuntime;

/// Frozen sandbox settings for a scratch-worktree run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSandboxConfig {
    pub enabled: bool,
    pub dockerfile: String,
    pub runtime: SandboxRuntime,
    pub network_allowed: bool,
    pub exec_timeout_ms: u64,
    pub worktree_root: Option<PathBuf>,
}

impl RunSandboxConfig {
    pub fn from_settings(settings: &AgentSettings, runtime: SandboxRuntime) -> Self {
        Self {
            enabled: true,
            dockerfile: settings.dockerfile.clone(),
            runtime,
            network_allowed: settings.docker_network,
            exec_timeout_ms: settings.exec_timeout_ms,
            worktree_root: settings.worktree_root.clone(),
        }
    }

    #[cfg(test)]
    pub fn disabled(root: Option<PathBuf>) -> Self {
        Self {
            enabled: false,
            dockerfile: String::new(),
            runtime: SandboxRuntime::Docker,
            network_allowed: false,
            exec_timeout_ms: 120_000,
            worktree_root: root,
        }
    }

    pub fn worktree_root(&self) -> Option<&std::path::Path> {
        self.worktree_root.as_deref()
    }
}

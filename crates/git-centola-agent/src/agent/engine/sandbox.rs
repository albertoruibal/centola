use std::path::PathBuf;

use git_centola_types::AgentSettings;
use serde::{Deserialize, Serialize};

use crate::agent::sandbox::{ImageBuildPolicy, Sandbox, SandboxRuntime, ensure_image_for_repo};
use crate::agent::workspace::AgentWorkspace;
use crate::error::BackendError;

/// Frozen sandbox settings for a scratch-worktree run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSandboxConfig {
    pub enabled: bool,
    pub dockerfile: String,
    pub runtime: SandboxRuntime,
    pub network_allowed: bool,
    #[serde(default)]
    pub memory_mb: u64,
    #[serde(default)]
    pub cpus: u32,
    #[serde(default)]
    pub tmpfs_mb: u64,
    #[serde(default)]
    pub gpu: bool,
    /// Allow Docker commands inside the sandbox by mounting the host Docker
    /// socket.
    #[serde(default)]
    pub docker_in_docker: bool,
    pub exec_timeout_ms: u64,
    pub worktree_root: Option<PathBuf>,
    #[serde(default)]
    pub git_write: bool,
    /// Publish a VNC server from the sandbox container and expose its loopback
    /// port to the VNC viewer tab.
    #[serde(default)]
    pub vnc_enabled: bool,
}

impl RunSandboxConfig {
    #[allow(clippy::too_many_arguments)]
    pub fn from_settings(
        settings: &AgentSettings,
        dockerfile: &str,
        runtime: SandboxRuntime,
        network_allowed: bool,
        memory_mb: u64,
        cpus: u32,
        tmpfs_mb: u64,
        gpu: bool,
        docker_in_docker: bool,
    ) -> Self {
        Self {
            enabled: true,
            dockerfile: dockerfile.to_owned(),
            runtime,
            network_allowed,
            memory_mb,
            cpus,
            tmpfs_mb,
            gpu,
            docker_in_docker,
            exec_timeout_ms: settings.exec_timeout_ms,
            worktree_root: settings.worktree_root.clone(),
            git_write: false,
            vnc_enabled: false,
        }
    }

    #[cfg(test)]
    pub fn disabled(root: Option<PathBuf>) -> Self {
        Self {
            enabled: false,
            dockerfile: String::new(),
            runtime: SandboxRuntime::Docker,
            network_allowed: false,
            memory_mb: git_centola_types::DEFAULT_SANDBOX_MEMORY_MB,
            cpus: git_centola_types::DEFAULT_SANDBOX_CPUS,
            tmpfs_mb: git_centola_types::DEFAULT_SANDBOX_TMPFS_MB,
            gpu: false,
            docker_in_docker: false,
            exec_timeout_ms: git_centola_types::DEFAULT_EXEC_TIMEOUT_MS,
            worktree_root: root,
            git_write: false,
            vnc_enabled: false,
        }
    }

    pub fn worktree_root(&self) -> Option<&std::path::Path> {
        self.worktree_root.as_deref()
    }
}

/// Start the configured scratch-worktree sandbox for any harness.
pub(crate) async fn start_run_sandbox(
    id: &str,
    repo_path: &std::path::Path,
    worktree: &AgentWorkspace,
    config: &RunSandboxConfig,
) -> Result<Option<Sandbox>, BackendError> {
    if !config.enabled {
        return Ok(None);
    }
    let image = ensure_image_for_repo(
        config.runtime,
        repo_path,
        &config.dockerfile,
        ImageBuildPolicy::Cached,
    )
    .await?;
    let git_dir = repo_path.join(".git");
    Sandbox::start_from_image(
        config.runtime,
        id,
        &worktree.root,
        &git_dir,
        &image.tag,
        config.network_allowed,
        config.memory_mb,
        config.cpus,
        config.tmpfs_mb,
        config.gpu,
        config.docker_in_docker,
        config.git_write,
        config.vnc_enabled,
    )
    .await
    .map(Some)
}

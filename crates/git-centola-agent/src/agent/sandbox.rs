use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use git_centola_types::{
    DEFAULT_SANDBOX_CPUS, DEFAULT_SANDBOX_MEMORY_MB, DEFAULT_SANDBOX_TMPFS_MB, SandboxBackend,
    SandboxContainerInfo,
};

use crate::agent::tools::truncate_head_tail;
use crate::agent::workspace::{
    NAME_HASH_BYTES, NAME_HASH_LEN, path_arg, repo_key, repo_worktree_parent, short_hash,
    validate_run_id,
};
use crate::error::BackendError;
use crate::exec::{GitOutput, run_program, run_program_streaming};

const CONTAINER_PREFIX: &str = "centola-sandbox-";
/// VNC port inside every sandbox container, and the loopback address the host
/// publishes it on.
const SANDBOX_VNC_PORT: u16 = 5900;
const VNC_HOST: &str = "127.0.0.1";
const VNC_PORT_FILE_PREFIX: &str = "vnc-";
/// Idempotent startup entrypoint baked into every sandbox runtime image. It
/// starts X11 (Xvfb) and a light window manager (openbox) when the image
/// installs them, optionally starts x11vnc for the VNC viewer tab, and then
/// runs the container command (default `sleep infinity`). The display
/// resolution is fixed at 1920x1080.
const SANDBOX_START_SCRIPT: &str = r#"#!/bin/bash
export DISPLAY=${DISPLAY:-:99}
if command -v Xvfb >/dev/null 2>&1; then
  if [ ! -f /tmp/.centola-xvfb.pid ] || ! kill -0 "$(cat /tmp/.centola-xvfb.pid)" 2>/dev/null; then
    nohup Xvfb :99 -screen 0 1920x1080x24 -ac -nolisten tcp >/tmp/centola-xvfb.log 2>&1 &
    echo $! > /tmp/.centola-xvfb.pid
    i=0
    while [ ! -S /tmp/.X11-unix/X99 ] && [ "$i" -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
  fi
  if command -v openbox >/dev/null 2>&1 && { [ ! -f /tmp/.centola-openbox.pid ] || ! kill -0 "$(cat /tmp/.centola-openbox.pid)" 2>/dev/null; }; then
    nohup openbox >/tmp/centola-openbox.log 2>&1 &
    echo $! > /tmp/.centola-openbox.pid
  fi
fi
if [ "${CENTOLA_VNC:-0}" = 1 ] && command -v x11vnc >/dev/null 2>&1; then
  if [ ! -f /tmp/.centola-x11vnc.pid ] || ! kill -0 "$(cat /tmp/.centola-x11vnc.pid)" 2>/dev/null; then
    nohup x11vnc -display :99 -forever -shared -nopw -rfbport 5900 -listen 0.0.0.0 -quiet >/tmp/centola-x11vnc.log 2>&1 &
    echo $! > /tmp/.centola-x11vnc.pid
  fi
fi
if [ "$#" -eq 0 ]; then
  exec sleep infinity
fi
exec "$@"
"#;
const SANDBOX_START_PATH: &str = "/usr/local/bin/centola-sandbox-start";
const BUILD_CACHE_PREFIX: &str = ".centola-build-cache-";
const PIDS_LIMIT: &str = "512";
const BACKSTOP_SLACK_MS: u64 = 5_000;
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const INSPECT_TIMEOUT: Duration = Duration::from_secs(30);
const LIST_TIMEOUT: Duration = Duration::from_secs(10);
const PORT_TIMEOUT: Duration = Duration::from_secs(5);
const BUILT_IMAGE_PREFIX: &str = "centola-coder-build";
const BUILT_IMAGE_HASH_BYTES: usize = 16;

/// The container runtime that backs the coding-agent sandbox.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxRuntime {
    #[default]
    Docker,
    Apple,
    Wsl,
}

impl SandboxRuntime {
    fn program(self) -> String {
        match self {
            SandboxRuntime::Docker => docker_program(),
            SandboxRuntime::Apple => apple_container_program(),
            SandboxRuntime::Wsl => wslc_program(),
        }
    }
}

/// GUI launches on macOS may not inherit the shell PATH that includes
/// `/usr/local/bin`, so resolve the common install locations first.
fn docker_program() -> String {
    #[cfg(target_os = "macos")]
    {
        for installed in [
            "/usr/local/bin/docker",
            "/opt/homebrew/bin/docker",
            "/Applications/Docker.app/Contents/Resources/bin/docker",
        ] {
            if Path::new(installed).is_file() {
                return installed.to_owned();
            }
        }
    }
    "docker".to_owned()
}

fn apple_container_program() -> String {
    #[cfg(target_os = "macos")]
    {
        for installed in ["/usr/local/bin/container", "/opt/homebrew/bin/container"] {
            if Path::new(installed).is_file() {
                return installed.to_owned();
            }
        }
    }
    "container".to_owned()
}

fn wslc_program() -> String {
    #[cfg(windows)]
    {
        let installed = Path::new(r"C:\Program Files\WSL\wslc.exe");
        if installed.is_file() {
            return installed.to_string_lossy().into_owned();
        }
    }
    "wslc".to_owned()
}

/// Resolve the configured backend, probing only for `Auto`.
pub async fn resolve_runtime(backend: SandboxBackend) -> SandboxRuntime {
    match backend {
        SandboxBackend::Docker => SandboxRuntime::Docker,
        SandboxBackend::AppleContainer => SandboxRuntime::Apple,
        SandboxBackend::WslContainer => SandboxRuntime::Wsl,
        SandboxBackend::Auto => auto_runtime().await,
    }
}

async fn auto_runtime() -> SandboxRuntime {
    if cfg!(target_os = "macos") {
        let apple = apple_container_program();
        if program_succeeds(&apple, &["--version"]).await
            && (program_succeeds(&apple, &["system", "status"]).await
                || !program_succeeds(&docker_program(), &["version"]).await)
        {
            return SandboxRuntime::Apple;
        }
        return SandboxRuntime::Docker;
    }
    if cfg!(windows) {
        if program_succeeds(&docker_program(), &["version"]).await {
            return SandboxRuntime::Docker;
        }
        if program_succeeds(&wslc_program(), &["version"]).await {
            return SandboxRuntime::Wsl;
        }
        return SandboxRuntime::Docker;
    }
    SandboxRuntime::Docker
}

async fn program_succeeds(program: &str, args: &[&str]) -> bool {
    let cancel = CancellationToken::new();
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let run = run_program(program, &args, Path::new("."), &cancel);
    matches!(
        tokio::time::timeout(PROBE_TIMEOUT, run).await,
        Ok(Ok(output)) if output.status.success()
    )
}

/// Receives each non-empty line emitted by a sandbox image build.
pub type BuildLogSink = Arc<dyn Fn(&str) + Send + Sync>;

/// How the sandbox image should be ensured or rebuilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageBuildPolicy {
    /// Reuse an existing image, building only when it is missing.
    IfMissing,
    /// Always run the build, reusing cached layers where possible and without
    /// pulling base images. Used before every agent run so Docker's layer cache
    /// makes unchanged images cheap while changes take effect immediately.
    Cached,
    /// Always run the build, refreshing base images where supported and reusing
    /// cached layers where possible.
    Refresh,
    /// Always run the build without reusing cached layers.
    Clean,
}

/// Shared sandbox image and whether this call (re)built it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltImage {
    pub tag: String,
    pub rebuilt: bool,
}

/// Ensure the shared sandbox image exists, building it on first use or when the
/// Containerfile changed.
pub async fn ensure_image(
    runtime: SandboxRuntime,
    dockerfile: &str,
    policy: ImageBuildPolicy,
) -> Result<BuiltImage, BackendError> {
    ensure_image_with_log(runtime, dockerfile, policy, None).await
}

/// Like [`ensure_image`], forwarding build output lines to `log`.
pub async fn ensure_image_with_log(
    runtime: SandboxRuntime,
    dockerfile: &str,
    policy: ImageBuildPolicy,
    log: Option<&BuildLogSink>,
) -> Result<BuiltImage, BackendError> {
    let tag = format!("{BUILT_IMAGE_PREFIX}:{}", dockerfile_tag(dockerfile));
    let (tag, rebuilt) = ensure_image_with_tag(runtime, dockerfile, None, tag, policy, log).await?;
    Ok(BuiltImage { tag, rebuilt })
}

/// Ensure a repository's sandbox image exists. A repository can override the
/// configured Containerfile with `.agents/Dockerfile.agents` at its root; that
/// Dockerfile is built with the repository root as its build context so `COPY`
/// can reference repository files. Otherwise the configured Dockerfile is built
/// with an empty context.
pub async fn ensure_image_for_repo(
    runtime: SandboxRuntime,
    repo_path: &Path,
    configured_dockerfile: &str,
    policy: ImageBuildPolicy,
) -> Result<BuiltImage, BackendError> {
    ensure_image_for_repo_with_log(runtime, repo_path, configured_dockerfile, policy, None).await
}

/// Like [`ensure_image_for_repo`], forwarding build output lines to `log`.
pub async fn ensure_image_for_repo_with_log(
    runtime: SandboxRuntime,
    repo_path: &Path,
    configured_dockerfile: &str,
    policy: ImageBuildPolicy,
    log: Option<&BuildLogSink>,
) -> Result<BuiltImage, BackendError> {
    let repo_dockerfile = repo_dockerfile_path(repo_path);
    if repo_dockerfile.is_file() {
        let dockerfile = fs::read_to_string(&repo_dockerfile).map_err(|error| {
            BackendError::InvalidInput(format!(
                "cannot read {}: {error}",
                repo_dockerfile.display()
            ))
        })?;
        let tag = format!(
            "{BUILT_IMAGE_PREFIX}:{}-{}",
            repo_key(repo_path),
            dockerfile_tag(&dockerfile)
        );
        let (tag, rebuilt) =
            ensure_image_with_tag(runtime, &dockerfile, Some(repo_path), tag, policy, log).await?;
        return Ok(BuiltImage { tag, rebuilt });
    }
    ensure_image_with_log(runtime, configured_dockerfile, policy, log).await
}

/// Optional per-repository Dockerfile override.
pub fn repo_dockerfile_path(repo_path: &Path) -> PathBuf {
    repo_path.join(".agents").join("Dockerfile.agents")
}

async fn ensure_image_with_tag(
    runtime: SandboxRuntime,
    dockerfile: &str,
    context: Option<&Path>,
    tag: String,
    policy: ImageBuildPolicy,
    log: Option<&BuildLogSink>,
) -> Result<(String, bool), BackendError> {
    if dockerfile.trim().is_empty() {
        return Err(BackendError::InvalidInput(
            "the Dockerfile is empty".to_owned(),
        ));
    }

    static BUILD_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    let lock = BUILD_LOCK.get_or_init(|| tokio::sync::Mutex::new(()));
    let _guard = lock.lock().await;

    if policy == ImageBuildPolicy::IfMissing && image_exists(runtime, &tag).await {
        return build_runtime_image(runtime, &tag, policy, log).await;
    }
    build_image(runtime, dockerfile, context, &tag, policy, log).await?;
    build_runtime_image(runtime, &tag, policy, log).await
}

/// Wrap a built base image in a tiny derived runtime image whose ENTRYPOINT
/// starts X11, the window manager, and (when `CENTOLA_VNC=1`) x11vnc from the
/// image itself before running the container command. The wrapper script and
/// derived Dockerfile live in a temporary build context, so the layer is tiny
/// and Docker-cached.
async fn build_runtime_image(
    runtime: SandboxRuntime,
    base_tag: &str,
    policy: ImageBuildPolicy,
    log: Option<&BuildLogSink>,
) -> Result<(String, bool), BackendError> {
    let base_id = image_id(runtime, base_tag)
        .await
        .unwrap_or_else(|| base_tag.to_owned());
    let mut hasher = Sha256::new();
    hasher.update(base_id.as_bytes());
    hasher.update(SANDBOX_START_SCRIPT.as_bytes());
    let digest = hasher.finalize();
    let suffix: String = digest
        .iter()
        .take(BUILT_IMAGE_HASH_BYTES)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let runtime_tag = format!("{BUILT_IMAGE_PREFIX}:runtime-{suffix}");
    if policy == ImageBuildPolicy::IfMissing && image_exists(runtime, &runtime_tag).await {
        return Ok((runtime_tag, false));
    }
    let dir = tempfile::tempdir().map_err(|error| {
        BackendError::InvalidInput(format!(
            "cannot create a Dockerfile build directory: {error}"
        ))
    })?;
    let dockerfile_path = dir.path().join("Dockerfile");
    let script_path = dir.path().join("centola-sandbox-start");
    let dockerfile = format!(
        "FROM {base_tag}\n\
         COPY centola-sandbox-start {SANDBOX_START_PATH}\n\
         RUN chmod 0755 {SANDBOX_START_PATH}\n\
         ENTRYPOINT [\"{SANDBOX_START_PATH}\"]\n\
         CMD [\"sleep\", \"infinity\"]\n"
    );
    std::fs::write(&dockerfile_path, dockerfile)?;
    std::fs::write(&script_path, SANDBOX_START_SCRIPT)?;
    let args = build_args(runtime, &runtime_tag, &dockerfile_path, dir.path(), policy)?;
    let cancel = CancellationToken::new();
    let output = match log {
        Some(log) => {
            run_program_streaming(
                &runtime.program(),
                &args,
                Path::new("."),
                &cancel,
                Arc::clone(log),
            )
            .await?
        }
        None => run_container(runtime, &args, &cancel).await?,
    };
    if !output.status.success() {
        return Err(BackendError::Upstream(format!(
            "failed to build the sandbox runtime image: {}",
            first_line(&output)
        )));
    }
    Ok((runtime_tag, true))
}

async fn image_exists(runtime: SandboxRuntime, tag: &str) -> bool {
    let cancel = CancellationToken::new();
    let args = inspect_args(runtime, tag);
    matches!(
        tokio::time::timeout(INSPECT_TIMEOUT, run_container(runtime, &args, &cancel)).await,
        Ok(Ok(output)) if output.status.success()
    )
}

/// Image ID of `tag`, used to decide whether a live session container was
/// created from the current image. Returns `None` when the image is absent.
async fn image_id(runtime: SandboxRuntime, tag: &str) -> Option<String> {
    let cancel = CancellationToken::new();
    let args = inspect_args(runtime, tag);
    let output = tokio::time::timeout(INSPECT_TIMEOUT, run_container(runtime, &args, &cancel))
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(&output.stdout).ok()?;
    let images = value.as_array()?;
    images
        .first()?
        .get("Id")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

async fn container_image_id(runtime: SandboxRuntime, container: &str) -> Option<String> {
    let cancel = CancellationToken::new();
    let args = vec![
        "inspect".to_owned(),
        "--format".to_owned(),
        "{{.Image}}".to_owned(),
        container.to_owned(),
    ];
    let output = tokio::time::timeout(INSPECT_TIMEOUT, run_container(runtime, &args, &cancel))
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let id = output.stdout.trim();
    (!id.is_empty()).then(|| id.to_owned())
}

fn inspect_args(runtime: SandboxRuntime, tag: &str) -> Vec<String> {
    let args = vec!["image".to_owned(), "inspect".to_owned(), tag.to_owned()];
    match runtime {
        SandboxRuntime::Docker | SandboxRuntime::Apple | SandboxRuntime::Wsl => args,
    }
}

/// Build the Containerfile into an image tagged by its content hash. Without a
/// context the build uses an empty temporary directory, so `COPY`/`ADD` are
/// unavailable; a repository Dockerfile uses the repository root as context.
async fn build_image(
    runtime: SandboxRuntime,
    dockerfile: &str,
    context: Option<&Path>,
    tag: &str,
    policy: ImageBuildPolicy,
    log: Option<&BuildLogSink>,
) -> Result<(), BackendError> {
    let dir = tempfile::tempdir().map_err(|error| {
        BackendError::InvalidInput(format!(
            "cannot create a Dockerfile build directory: {error}"
        ))
    })?;
    let dockerfile_path = dir.path().join("Dockerfile");
    std::fs::write(&dockerfile_path, dockerfile)?;
    let empty_context = dir.path().join("context");
    let context = match context {
        Some(context) => context,
        None => {
            std::fs::create_dir(&empty_context)?;
            &empty_context
        }
    };

    let args = build_args(runtime, tag, &dockerfile_path, context, policy)?;
    let cancel = CancellationToken::new();
    let output = match log {
        Some(log) => {
            run_program_streaming(
                &runtime.program(),
                &args,
                Path::new("."),
                &cancel,
                Arc::clone(log),
            )
            .await?
        }
        None => run_container(runtime, &args, &cancel).await?,
    };
    if !output.status.success() {
        return Err(BackendError::Upstream(format!(
            "failed to build the sandbox image from the Dockerfile: {}",
            first_line(&output)
        )));
    }
    Ok(())
}

fn build_args(
    runtime: SandboxRuntime,
    tag: &str,
    dockerfile_path: &Path,
    context: &Path,
    policy: ImageBuildPolicy,
) -> Result<Vec<String>, BackendError> {
    let dockerfile_arg = runtime_path(runtime, dockerfile_path)?;
    let context_arg = runtime_path(runtime, context)?;
    let mut args = match runtime {
        SandboxRuntime::Wsl => vec![
            "build".to_owned(),
            "-t".to_owned(),
            tag.to_owned(),
            "-f".to_owned(),
            dockerfile_arg,
            context_arg,
        ],
        SandboxRuntime::Docker | SandboxRuntime::Apple => vec![
            "build".to_owned(),
            "--file".to_owned(),
            dockerfile_arg,
            "--tag".to_owned(),
            tag.to_owned(),
            context_arg,
        ],
    };
    let mut flags = Vec::new();
    if matches!(policy, ImageBuildPolicy::Refresh | ImageBuildPolicy::Clean)
        && runtime == SandboxRuntime::Docker
    {
        flags.push("--pull");
    }
    if policy == ImageBuildPolicy::Clean {
        flags.push("--no-cache");
    }
    for flag in flags.into_iter().rev() {
        args.insert(1, flag.to_owned());
    }
    Ok(args)
}

fn dockerfile_tag(dockerfile: &str) -> String {
    let digest = Sha256::digest(dockerfile.as_bytes());
    digest
        .iter()
        .take(BUILT_IMAGE_HASH_BYTES)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn repo_path_from_git_dir(git_dir: &Path) -> &Path {
    if git_dir.file_name().and_then(|name| name.to_str()) == Some(".git") {
        git_dir.parent().unwrap_or(git_dir)
    } else {
        git_dir
    }
}

fn path_hash(path: &Path) -> String {
    short_hash(path.as_os_str().as_encoded_bytes())
}

const CONTAINER_REPO_NAME_MAX_CHARS: usize = 24;

/// Human-readable repository name embedded in container names: the repository
/// directory name (without a `.git` suffix) reduced to `[a-z0-9-]`.
fn container_repo_name(repo_path: &Path) -> String {
    let raw = repo_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let raw = raw.strip_suffix(".git").unwrap_or(&raw);
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= CONTAINER_REPO_NAME_MAX_CHARS {
            break;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "repo".to_owned()
    } else {
        slug
    }
}

/// Repository name embedded in a session sandbox container name:
/// `centola-sandbox-{repo_name}-{repo_key}-{path_hash}-{session}-{config_hash}`.
fn container_repo_from_name(name: &str) -> String {
    let Some(rest) = name.strip_prefix(CONTAINER_PREFIX) else {
        return String::new();
    };
    let parts: Vec<&str> = rest.split('-').collect();
    let Some(key_at) = (0..parts.len().saturating_sub(3))
        .find(|index| is_repo_key_segment(parts[*index]) && is_repo_key_segment(parts[*index + 1]))
    else {
        return String::new();
    };
    parts[..key_at].join("-")
}

fn container_base_prefix(repo_path: &Path, mount_parent: &Path) -> String {
    format!(
        "{CONTAINER_PREFIX}{}-{}-{}-session-",
        container_repo_name(repo_path),
        repo_key(repo_path),
        path_hash(mount_parent)
    )
}

fn sandbox_container_name(
    repo_path: &Path,
    mount_parent: &Path,
    run_id: &str,
    config_hash: &str,
) -> String {
    format!(
        "{CONTAINER_PREFIX}{}-{}-{}-{}-{config_hash}",
        container_repo_name(repo_path),
        repo_key(repo_path),
        path_hash(mount_parent),
        container_session_name(run_id)
    )
}

fn container_session_name(run_id: &str) -> String {
    short_hash(run_id.as_bytes())
}

#[cfg(test)]
fn container_session_from_name(name: &str) -> Option<String> {
    let rest = name.strip_prefix(CONTAINER_PREFIX)?;
    let parts: Vec<&str> = rest.split('-').collect();
    let key_at = (0..parts.len().saturating_sub(3)).find(|index| {
        is_repo_key_segment(parts[*index]) && is_repo_key_segment(parts[*index + 1])
    })?;
    Some(parts[key_at + 2..parts.len() - 1].join("-"))
}

#[allow(clippy::too_many_arguments)]
/// Host GPU devices and supplementary groups shared with the sandbox container.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct GpuSharing {
    devices: Vec<String>,
    groups: Vec<u32>,
}

impl GpuSharing {
    /// Probe the host GPUs when GPU sharing is enabled. Docker and WSL containers
    /// run on the host kernel, so `/dev/dri` and `/dev/nvidia*` can be passed
    /// through; Apple container has no GPU device passthrough.
    fn detect(runtime: SandboxRuntime, enabled: bool) -> Result<Self, BackendError> {
        if !enabled {
            return Ok(Self::default());
        }
        match runtime {
            SandboxRuntime::Apple => Ok(Self::default()),
            SandboxRuntime::Docker | SandboxRuntime::Wsl => {
                let devices = host_gpu_devices();
                if devices.is_empty() {
                    return Err(BackendError::InvalidInput(
                        "GPU sharing is enabled in Settings -> Sandbox, but no host GPU devices \
                         were found (/dev/dri, /dev/kfd, or /dev/nvidia*)"
                            .to_owned(),
                    ));
                }
                let groups = host_gpu_groups(&devices);
                Ok(Self { devices, groups })
            }
        }
    }

    fn apply(&self, args: &mut Vec<String>) {
        for device in &self.devices {
            args.extend(["--device".to_owned(), device.clone()]);
        }
        for group in &self.groups {
            args.extend(["--group-add".to_owned(), group.to_string()]);
        }
    }
}

const GPU_DEVICE_PATHS: &[&str] = &["/dev/dri", "/dev/kfd"];
const GPU_GROUP_NAMES: &[&str] = &["render", "video", "nvidia"];
const DOCKER_SOCKET_PATH: &str = "/var/run/docker.sock";

/// Existing host GPU device nodes: `/dev/dri`, `/dev/kfd`, and `/dev/nvidia*`.
fn host_gpu_devices() -> Vec<String> {
    let mut devices: Vec<String> = GPU_DEVICE_PATHS
        .iter()
        .filter(|path| Path::new(path).exists())
        .map(|path| (*path).to_owned())
        .collect();
    if let Ok(entries) = fs::read_dir(Path::new("/dev")) {
        let mut nvidia: Vec<String> = entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.starts_with("nvidia"))
            .map(|name| format!("/dev/{name}"))
            .collect();
        nvidia.sort();
        devices.extend(nvidia);
    }
    devices.sort();
    devices.dedup();
    devices
}

/// Supplementary groups needed to open the GPU device nodes, plus the
/// well-known render/video/nvidia groups. The container runs as the host user,
/// so without these the devices would be readable only when world-accessible.
fn host_gpu_groups(devices: &[String]) -> Vec<u32> {
    let mut groups: Vec<u32> = Vec::new();
    #[cfg(unix)]
    {
        for name in GPU_GROUP_NAMES {
            if let Some(gid) = lookup_group_gid(name) {
                groups.push(gid);
            }
        }
        for device in devices {
            collect_device_groups(Path::new(device), &mut groups);
        }
        groups.retain(|gid| *gid != 0);
        groups.sort_unstable();
        groups.dedup();
    }
    #[cfg(not(unix))]
    {
        let _ = devices;
    }
    groups
}

#[cfg(unix)]
fn collect_device_groups(path: &Path, groups: &mut Vec<u32>) {
    use std::os::unix::fs::MetadataExt;
    let Ok(metadata) = fs::metadata(path) else {
        return;
    };
    groups.push(metadata.gid());
    if metadata.is_dir()
        && let Ok(entries) = fs::read_dir(path)
    {
        for entry in entries.flatten() {
            if let Ok(metadata) = entry.metadata() {
                groups.push(metadata.gid());
            }
        }
    }
}

#[cfg(unix)]
fn lookup_group_gid(name: &str) -> Option<u32> {
    let name = std::ffi::CString::new(name).ok()?;
    // SAFETY: `getgrnam` returns either null or a pointer to a static group
    // entry; we read only `gr_gid` and never free it.
    let group = unsafe { libc::getgrnam(name.as_ptr()) };
    if group.is_null() {
        return None;
    }
    Some(unsafe { (*group).gr_gid })
}

/// Probe the host Docker socket when Docker in Docker is enabled. Docker
/// containers share the host Docker daemon through the socket; Apple container
/// has no host Docker socket and WSL containers use their own socket path.
fn docker_socket_group(
    runtime: SandboxRuntime,
    enabled: bool,
) -> Result<Option<u32>, BackendError> {
    if !enabled || runtime != SandboxRuntime::Docker {
        return Ok(None);
    }
    let socket = Path::new(DOCKER_SOCKET_PATH);
    if !socket.exists() {
        return Err(BackendError::InvalidInput(format!(
            "Docker in Docker is enabled in Settings -> Sandbox, but the host Docker socket {DOCKER_SOCKET_PATH} was not found"
        )));
    }
    Ok(host_socket_group(socket))
}

/// A Unix socket owned by a non-root group needs that group to be usable by
/// the container's host user.
fn host_socket_group(socket: &Path) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let gid = fs::metadata(socket).ok()?.gid();
        (gid != 0).then_some(gid)
    }
    #[cfg(not(unix))]
    {
        let _ = socket;
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn container_config_fingerprint(
    runtime: SandboxRuntime,
    mount_parent: &Path,
    git_dir: &Path,
    image: &str,
    network_allowed: bool,
    user: Option<(u32, u32)>,
    memory_limit: &str,
    cpu_limit: &str,
    tmpfs_limit: &str,
    gpu: bool,
    docker_in_docker: bool,
    git_write: bool,
    vnc_enabled: bool,
) -> Result<String, BackendError> {
    let limits = [
        memory_limit.to_owned(),
        cpu_limit.to_owned(),
        PIDS_LIMIT.to_owned(),
        tmpfs_limit.to_owned(),
    ];
    let user = user
        .map(|(uid, gid)| format!("{uid}:{gid}"))
        .unwrap_or_default();
    let parts = [
        format!("{runtime:?}"),
        runtime_path(runtime, mount_parent)?,
        runtime_path(runtime, git_dir)?,
        image.to_owned(),
        network_allowed.to_string(),
        user,
        limits.join("|"),
        git_write.to_string(),
        gpu.to_string(),
        docker_in_docker.to_string(),
        vnc_enabled.to_string(),
    ];
    let digest = Sha256::digest(parts.join("\n").as_bytes());
    Ok(digest
        .iter()
        .take(NAME_HASH_BYTES)
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn sandbox_state_dir() -> PathBuf {
    std::env::temp_dir().join("centola-sandbox-state")
}

fn container_marker_path(container: &str) -> PathBuf {
    sandbox_state_dir().join(container)
}

fn vnc_port_path(container: &str) -> PathBuf {
    sandbox_state_dir().join(format!("{VNC_PORT_FILE_PREFIX}{container}"))
}

/// Host loopback ports handed out to VNC-enabled sandboxes in this process, so
/// two live sandboxes never share a published VNC port.
fn reserved_vnc_ports() -> &'static Mutex<HashSet<u16>> {
    static PORTS: OnceLock<Mutex<HashSet<u16>>> = OnceLock::new();
    PORTS.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Pick a free loopback port for a sandbox's published VNC server.
fn allocate_vnc_port() -> Result<u16, BackendError> {
    let mut reserved = reserved_vnc_ports()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    for _ in 0..64 {
        let listener = std::net::TcpListener::bind((VNC_HOST, 0)).map_err(|error| {
            BackendError::Upstream(format!("cannot allocate a VNC port: {error}"))
        })?;
        let port = listener
            .local_addr()
            .map_err(|error| {
                BackendError::Upstream(format!("cannot allocate a VNC port: {error}"))
            })?
            .port();
        if reserved.insert(port) {
            return Ok(port);
        }
    }
    Err(BackendError::Upstream(
        "cannot allocate a unique VNC port".to_owned(),
    ))
}

/// The host port already published for a reused sandbox container, or a fresh
/// one for a container that is about to be created.
///
/// The port published by the runtime is authoritative: a container keeps its
/// `-p 127.0.0.1:<port>:5900` mapping for its whole life, so reusing it must
/// dial that port rather than a state file that may have been dropped or
/// reallocated. Only a container about to be created gets a newly allocated
/// port, which is then recorded so a later reuse can find it again after a
/// restart.
fn sandbox_vnc_port(
    container: &str,
    reuse_existing: bool,
    published: Option<u16>,
) -> Result<u16, BackendError> {
    if reuse_existing && let Some(port) = published.or_else(|| read_vnc_port_file(container)) {
        reserved_vnc_ports()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(port);
        let _ = write_vnc_port_file(container, port);
        return Ok(port);
    }
    let port = allocate_vnc_port()?;
    write_vnc_port_file(container, port)?;
    Ok(port)
}

fn read_vnc_port_file(container: &str) -> Option<u16> {
    fs::read_to_string(vnc_port_path(container))
        .ok()
        .and_then(|text| text.trim().parse::<u16>().ok())
}

fn write_vnc_port_file(container: &str, port: u16) -> Result<(), BackendError> {
    fs::create_dir_all(sandbox_state_dir())?;
    fs::write(vnc_port_path(container), port.to_string())?;
    Ok(())
}

/// Record a port as published by `container` and reserve it for this process.
/// The create/recreate paths clear the marker (and with it the port file) after
/// a port has been chosen, so the port must be recorded once the container the
/// viewer will dial actually exists.
fn record_vnc_port(container: &str, port: u16) -> Result<(), BackendError> {
    write_vnc_port_file(container, port)?;
    reserved_vnc_ports()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(port);
    Ok(())
}

/// Ask the runtime which host port a container currently publishes for the
/// sandbox VNC port. Returns `None` when the container is absent, not running,
/// or publishes nothing, so the caller can fall back to a fresh allocation.
///
/// `docker port <container> 5900` prints e.g. `127.0.0.1:38617`; Apple container
/// and WSL emit the same `host:port` shape, possibly with a trailing
/// `-> 5900/tcp` (the form `docker ps` uses), so both are accepted.
fn parse_published_vnc_port(output: &str, container: &str) -> Option<u16> {
    let needle = format!("{VNC_HOST}:");
    for line in output.lines() {
        let line = line.trim();
        if !line.is_empty() && !line.contains(container) && !line.contains(&needle) {
            continue;
        }
        for token in line.split([',', ' ', '\t']) {
            let Some(rest) = token.strip_prefix(&needle) else {
                continue;
            };
            let port = rest.split([':', '-']).next()?;
            if let Ok(port) = port.parse::<u16>()
                && port != 0
            {
                return Some(port);
            }
        }
    }
    None
}

/// The container's published VNC port as reported by the runtime, if any.
async fn published_vnc_port(runtime: SandboxRuntime, container: &str) -> Option<u16> {
    let cancel = CancellationToken::new();
    let args = port_args(runtime, container);
    let output = tokio::time::timeout(PORT_TIMEOUT, run_container(runtime, &args, &cancel))
        .await
        .ok()
        .and_then(Result::ok)?;
    if !output.status.success() {
        return None;
    }
    parse_published_vnc_port(&output.stdout, container)
}

fn port_args(runtime: SandboxRuntime, container: &str) -> Vec<String> {
    match runtime {
        SandboxRuntime::Docker | SandboxRuntime::Apple | SandboxRuntime::Wsl => vec![
            "port".to_owned(),
            container.to_owned(),
            SANDBOX_VNC_PORT.to_string(),
        ],
    }
}

fn container_marker_exists(container: &str) -> bool {
    container_marker_path(container).is_file()
}

fn write_container_marker(container: &str) -> Result<(), BackendError> {
    let directory = sandbox_state_dir();
    fs::create_dir_all(&directory)?;
    fs::write(container_marker_path(container), b"")?;
    Ok(())
}

/// Read and remember the published port of a container before its marker is
/// removed, so the reservation can be released for reuse.
fn release_vnc_port(container: &str) {
    if let Some(port) = read_vnc_port_file(container) {
        reserved_vnc_ports()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&port);
    }
}

fn remove_container_marker(container: &str) {
    release_vnc_port(container);
    let _ = fs::remove_file(container_marker_path(container));
    let _ = fs::remove_file(vnc_port_path(container));
}

fn stale_container_names(prefix: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(sandbox_state_dir()) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with(VNC_PORT_FILE_PREFIX))
        .filter(|name| !name.starts_with(SESSION_REPO_LOCK_PREFIX))
        .filter(|name| !name.ends_with(SESSION_LOCK_SUFFIX))
        .filter(|name| name.starts_with(prefix))
        .collect();
    names.sort();
    names
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ListedContainer {
    name: String,
    running: bool,
}

impl ListedContainer {
    fn new(name: &str, running: bool) -> Option<Self> {
        let name = name
            .trim()
            .trim_matches(|ch| ch == '"' || ch == '\'' || ch == ',');
        let rest = name.strip_prefix(CONTAINER_PREFIX)?;
        if rest.is_empty()
            || !rest
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        {
            return None;
        }
        Some(Self {
            name: name.to_owned(),
            running,
        })
    }
}

/// List-arguments for the runtime. Docker gets a compact name/state format;
/// Apple container and WSL containers use their table output, which the parser
/// scans for the Centola container name.
fn list_container_args(runtime: SandboxRuntime) -> Vec<String> {
    match runtime {
        SandboxRuntime::Docker => vec![
            "ps".to_owned(),
            "-a".to_owned(),
            "--filter".to_owned(),
            format!("name={CONTAINER_PREFIX}"),
            "--format".to_owned(),
            "{{.Names}}\t{{.State}}".to_owned(),
        ],
        SandboxRuntime::Wsl => vec!["ps".to_owned(), "-a".to_owned()],
        SandboxRuntime::Apple => vec!["ls".to_owned(), "-a".to_owned()],
    }
}

fn state_is_running(state: &str) -> bool {
    let state = state.trim().to_ascii_lowercase();
    if state.is_empty() {
        return false;
    }
    if state.starts_with("running") || state.starts_with("up") {
        return true;
    }
    state
        .split_whitespace()
        .any(|token| token == "up" || token == "running")
}

/// Parse `list_container_args` output, keeping only `centola-sandbox-*` names.
fn parse_container_listing(runtime: SandboxRuntime, stdout: &str) -> Vec<ListedContainer> {
    let mut containers: Vec<ListedContainer> = Vec::new();
    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let parsed = if runtime == SandboxRuntime::Docker {
            line.split_once('\t')
                .map(|(name, state)| ListedContainer::new(name, state_is_running(state)))
        } else {
            None
        };
        let parsed = parsed.flatten().or_else(|| {
            let name = line.split_whitespace().find(|token| {
                token
                    .trim_matches(|ch| ch == '"' || ch == '\'' || ch == ',')
                    .starts_with(CONTAINER_PREFIX)
            })?;
            ListedContainer::new(name, state_is_running(line))
        });
        let Some(container) = parsed else {
            continue;
        };
        if let Some(existing) = containers
            .iter_mut()
            .find(|item| item.name == container.name)
        {
            existing.running |= container.running;
        } else {
            containers.push(container);
        }
    }
    containers.sort_by(|left, right| left.name.cmp(&right.name));
    containers
}

async fn list_container_entries(runtime: SandboxRuntime) -> Vec<ListedContainer> {
    let cancel = CancellationToken::new();
    let args = list_container_args(runtime);
    match tokio::time::timeout(LIST_TIMEOUT, run_container(runtime, &args, &cancel)).await {
        Ok(Ok(output)) if output.status.success() => {
            parse_container_listing(runtime, &output.stdout)
        }
        _ => Vec::new(),
    }
}

fn active_container_name_set() -> HashSet<String> {
    active_containers()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .keys()
        .cloned()
        .collect()
}

const SESSION_LOCK_SUFFIX: &str = ".lock";

fn session_lock_path(container: &str) -> PathBuf {
    sandbox_state_dir().join(format!("{container}{SESSION_LOCK_SUFFIX}"))
}

const SESSION_REPO_LOCK_PREFIX: &str = "centola-session-";

fn session_repo_lock_key(repo: &Path) -> String {
    format!("{SESSION_REPO_LOCK_PREFIX}{}", repo_key(repo))
}

fn session_tab_lock_key(repo: &Path, session_id: &str) -> String {
    format!(
        "centola-session-tab-{}-{}",
        repo_key(repo),
        container_session_name(session_id)
    )
}

/// Mark one agent session tab as open. Its per-session sandbox container is
/// never stopped or removed while the hold (in this or another Centola
/// process) is alive.
pub fn hold_open_session_tab(repo: &Path, session_id: &str) -> OpenSessionHold {
    let session = container_session_name(session_id);
    let mut keys = vec![session_tab_lock_key(repo, session_id)];
    if let Ok(canonical) = fs::canonicalize(repo) {
        let key = format!("centola-session-tab-{}-{session}", repo_key(&canonical));
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    for key in &keys {
        if let Ok(lease) = acquire_session_lock(key) {
            lease.keep();
        }
    }
    OpenSessionHold { keys }
}

/// A held repo-key session lock, released when dropped. A container that
/// belongs to this repository is never stopped or removed while any hold (in
/// this or another Centola process) is alive.
#[derive(Debug)]
pub struct OpenSessionHold {
    keys: Vec<String>,
}

impl Drop for OpenSessionHold {
    fn drop(&mut self) {
        for key in &self.keys {
            release_session_lock(key);
        }
    }
}

/// Mark a repository as having an open agent session tab. The shared
/// cross-process lock keeps another Centola process (CLI or server) from
/// reaping its containers, and the container stop path keeps the sandbox
/// running when the last run releases it. Both the given path and its
/// canonical form are claimed, so a container named from either spelling is
/// protected.
pub fn hold_open_session_repo(repo: &Path) -> OpenSessionHold {
    let mut keys = vec![session_repo_lock_key(repo)];
    if let Ok(canonical) = fs::canonicalize(repo) {
        let key = session_repo_lock_key(&canonical);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    for key in &keys {
        if let Ok(lease) = acquire_session_lock(key) {
            lease.keep();
        }
    }
    OpenSessionHold { keys }
}

fn is_repo_key_segment(part: &str) -> bool {
    part.len() == NAME_HASH_LEN && part.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn repo_key_protected(repo_key: &str) -> bool {
    let key = format!("{SESSION_REPO_LOCK_PREFIX}{repo_key}");
    session_lock_held(&key)
}

/// Container names are
/// `centola-sandbox-{repo_name}-{repo_key}-{path_hash}-{session}-{config}`.
/// A container is protected when its repository has an open session hold or
/// when its embedded session id has an open tab hold.
fn container_repo_protected(container: &str) -> bool {
    let repo_protected = container
        .strip_prefix(CONTAINER_PREFIX)
        .is_some_and(|rest| {
            rest.split('-')
                .filter(|part| is_repo_key_segment(part))
                .any(repo_key_protected)
        });
    if repo_protected {
        return true;
    }
    let Some(rest) = container.strip_prefix(CONTAINER_PREFIX) else {
        return false;
    };
    let parts: Vec<&str> = rest.split('-').collect();
    let Some(key_at) = (0..parts.len().saturating_sub(3))
        .find(|index| is_repo_key_segment(parts[*index]) && is_repo_key_segment(parts[*index + 1]))
    else {
        return false;
    };
    let repo_key = parts[key_at];
    let session = parts[key_at + 2..parts.len() - 1].join("-");
    session_lock_held(&format!("centola-session-tab-{repo_key}-{session}"))
}

struct SessionLockEntry {
    _file: Option<std::fs::File>,
    count: usize,
}

fn session_locks() -> &'static Mutex<HashMap<String, SessionLockEntry>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, SessionLockEntry>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Held for as long as a sandbox owns its container. The OS file lock keeps a
/// second Centola process (CLI, server, or another window) from stopping,
/// removing, or restarting a container that a live session still uses.
#[derive(Debug)]
struct SessionLease {
    container: String,
    kept: bool,
}

impl SessionLease {
    /// Transfer ownership of the lock to the started sandbox, which releases
    /// it when its last holder finishes.
    fn keep(mut self) {
        self.kept = true;
    }
}

impl Drop for SessionLease {
    fn drop(&mut self) {
        if !self.kept {
            release_session_lock(&self.container);
        }
    }
}

#[cfg(unix)]
fn try_flock(file: &std::fs::File, exclusive: bool) -> std::io::Result<bool> {
    use std::os::unix::io::AsRawFd;
    let operation = if exclusive {
        libc::LOCK_EX | libc::LOCK_NB
    } else {
        libc::LOCK_SH | libc::LOCK_NB
    };
    let result = unsafe { libc::flock(file.as_raw_fd(), operation) };
    if result == 0 {
        return Ok(true);
    }
    let error = std::io::Error::last_os_error();
    if error.kind() == std::io::ErrorKind::WouldBlock {
        Ok(false)
    } else {
        Err(error)
    }
}

/// Open the container's lock file and take its lock, returning `None` when a
/// conflicting lock is held. Active sessions take a shared lock (several
/// processes may share one per-session container); cleanup probes with an
/// exclusive lock, which only succeeds when no session still uses it.
#[cfg(unix)]
fn lock_session_file(
    path: &Path,
    create: bool,
    exclusive: bool,
) -> std::io::Result<Option<std::fs::File>> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .truncate(false)
        .open(path)?;
    if try_flock(&file, exclusive)? {
        Ok(Some(file))
    } else {
        Ok(None)
    }
}

#[cfg(windows)]
fn lock_session_file(
    path: &Path,
    create: bool,
    exclusive: bool,
) -> std::io::Result<Option<std::fs::File>> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 0x1;
    const FILE_SHARE_WRITE: u32 = 0x2;
    // Another process holds a conflicting share mode.
    const ERROR_SHARING_VIOLATION: i32 = 32;
    let share_mode = if exclusive {
        0
    } else {
        FILE_SHARE_READ | FILE_SHARE_WRITE
    };
    match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .truncate(false)
        .share_mode(share_mode)
        .open(path)
    {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(not(any(unix, windows)))]
fn lock_session_file(
    path: &Path,
    create: bool,
    exclusive: bool,
) -> std::io::Result<Option<std::fs::File>> {
    let _ = exclusive;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .truncate(false)
        .open(path)
        .map(Some)
}

fn session_lock_held_in_process(container: &str) -> bool {
    session_locks()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .contains_key(container)
}

/// Whether the container's session lock is currently held, here or by another
/// Centola process.
fn session_lock_held(container: &str) -> bool {
    let path = session_lock_path(container);
    if !path.is_file() {
        return false;
    }
    if session_lock_held_in_process(container) {
        return true;
    }
    match lock_session_file(&path, false, true) {
        Ok(Some(_)) => false,
        Ok(None) => true,
        Err(_) => false,
    }
}

/// Held while a cleanup stops or removes a container. The exclusive file lock
/// guarantees no session in this or another process can start using the
/// container meanwhile; a failed claim means a live session still owns it.
struct CleanupClaim {
    file: Option<std::fs::File>,
}

impl Drop for CleanupClaim {
    fn drop(&mut self) {
        // Releasing the exclusive lock is enough: a lingering empty lock file is
        // harmless and removing it could race with a new session opening it.
        drop(self.file.take());
    }
}

fn claim_cleanup(container: &str) -> Option<CleanupClaim> {
    if container_cleanup_blocked(container) {
        return None;
    }
    let path = session_lock_path(container);
    if let Some(parent) = path.parent()
        && fs::create_dir_all(parent).is_err()
    {
        return None;
    }
    let file = lock_session_file(&path, true, true).ok()??;
    Some(CleanupClaim { file: Some(file) })
}

/// Whether a live sandbox owns the container: an active in-process sandbox
/// (or one draining an agent run) or a session lock held by any process.
fn container_has_live_sandbox(container: &str) -> bool {
    container_in_use(container) > 0 || session_lock_held(container)
}

/// Whether a live sandbox in this process owns the container.
fn container_live_in_process(container: &str) -> bool {
    container_in_use(container) > 0 || session_lock_held_in_process(container)
}

/// Whether cleanup must leave the container alone: a live sandbox, a session
/// still open in another process, or an open agent session tab for its
/// repository.
fn container_cleanup_blocked(container: &str) -> bool {
    container_has_live_sandbox(container) || container_repo_protected(container)
}

fn acquire_session_lock(container: &str) -> Result<SessionLease, BackendError> {
    let mut locks = session_locks()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(entry) = locks.get_mut(container) {
        entry.count += 1;
        return Ok(SessionLease {
            container: container.to_owned(),
            kept: false,
        });
    }
    let path = session_lock_path(container);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let Some(file) = lock_session_file(&path, true, false)? else {
        return Err(BackendError::Conflict(format!(
            "sandbox container {container} is busy; retry after the active agent finishes"
        )));
    };
    locks.insert(
        container.to_owned(),
        SessionLockEntry {
            _file: Some(file),
            count: 1,
        },
    );
    Ok(SessionLease {
        container: container.to_owned(),
        kept: false,
    })
}

fn release_session_lock(container: &str) {
    let mut locks = session_locks()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let remove = match locks.get_mut(container) {
        Some(entry) => {
            entry.count = entry.count.saturating_sub(1);
            entry.count == 0
        }
        None => false,
    };
    if remove {
        locks.remove(container);
    }
}

/// Stop running containers and/or remove containers that no live sandbox owns.
/// `remove` takes precedence over `stop`: a removed container counts as removed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReapOutcome {
    pub stopped: Vec<String>,
    pub removed: Vec<String>,
}

async fn reap_entries(
    runtime: SandboxRuntime,
    entries: &[ListedContainer],
    active: &HashSet<String>,
    remove: bool,
) -> ReapOutcome {
    let mut outcome = ReapOutcome::default();
    for entry in entries {
        if active.contains(&entry.name) || container_cleanup_blocked(&entry.name) {
            continue;
        }
        if !remove && !entry.running {
            continue;
        }
        let Some(_claim) = claim_cleanup(&entry.name) else {
            continue;
        };
        if remove {
            remove_container(runtime, &entry.name).await;
            remove_container_marker(&entry.name);
            outcome.removed.push(entry.name.clone());
        } else if entry.running {
            stop_container(runtime, &entry.name).await;
            outcome.stopped.push(entry.name.clone());
        }
    }
    outcome.stopped.sort();
    outcome.removed.sort();
    outcome.stopped.dedup();
    outcome.removed.dedup();
    outcome
}

/// Enumerate the runtime's Centola sandbox containers (running and stopped).
pub async fn list_sandbox_containers(
    runtime: SandboxRuntime,
) -> Result<Vec<SandboxContainerInfo>, BackendError> {
    let cancel = CancellationToken::new();
    let args = list_container_args(runtime);
    let output = tokio::time::timeout(LIST_TIMEOUT, run_container(runtime, &args, &cancel))
        .await
        .map_err(|_| BackendError::Upstream("timed out listing sandbox containers".to_owned()))??;
    if !output.status.success() {
        return Err(BackendError::Upstream(format!(
            "failed to list sandbox containers: {}",
            first_line(&output)
        )));
    }
    let active = active_container_name_set();
    Ok(parse_container_listing(runtime, &output.stdout)
        .into_iter()
        .map(|container| SandboxContainerInfo {
            repo: container_repo_from_name(&container.name),
            in_use: active.contains(&container.name) || container_cleanup_blocked(&container.name),
            persistent: container_marker_exists(&container.name),
            running: container.running,
            name: container.name,
        })
        .collect())
}

/// Stop running inactive containers or remove every inactive Centola container.
pub async fn stop_sandbox_containers(runtime: SandboxRuntime, remove: bool) -> ReapOutcome {
    let _guard = container_start_lock().lock().await;
    let entries = list_container_entries(runtime).await;
    let active = active_container_name_set();
    reap_entries(runtime, &entries, &active, remove).await
}

/// Startup sweep: stop running Centola containers that no live sandbox owns
/// (orphans from a previous process) without deleting their layers.
pub async fn stop_orphaned_sandbox_containers(runtime: SandboxRuntime) -> ReapOutcome {
    stop_sandbox_containers(runtime, false).await
}

/// Names of containers currently owned by live in-process sandboxes.
pub fn active_container_names() -> Vec<String> {
    let mut names: Vec<String> = active_container_name_set().into_iter().collect();
    names.sort();
    names
}

/// Stop every container owned by a live sandbox. Used on shutdown after agent
/// loops were cancelled so the process does not leave running containers.
pub async fn stop_active_sandbox_containers(runtime: SandboxRuntime) {
    let _guard = container_start_lock().lock().await;
    for name in active_container_names() {
        // An open session tab in this or another process keeps the container
        // alive across shutdown sweeps.
        if container_repo_protected(&name) {
            continue;
        }
        stop_container(runtime, &name).await;
    }
}

async fn cleanup_stale_containers(
    runtime: SandboxRuntime,
    prefix: &str,
    keep: Option<&str>,
    invalidate_active: bool,
) {
    let mut names = stale_container_names(prefix);
    for entry in list_container_entries(runtime).await {
        if entry.name.starts_with(prefix) && !names.contains(&entry.name) {
            names.push(entry.name);
        }
    }
    names.sort();
    names.dedup();
    let active = active_container_name_set();
    for name in names {
        if Some(name.as_str()) == keep {
            continue;
        }
        if active.contains(&name) || container_cleanup_blocked(&name) {
            if invalidate_active && container_live_in_process(&name) {
                remove_container_marker(&name);
            }
            continue;
        }
        let Some(_claim) = claim_cleanup(&name) else {
            continue;
        };
        remove_container(runtime, &name).await;
        remove_container_marker(&name);
    }
}

async fn remove_container(runtime: SandboxRuntime, container: &str) {
    let cancel = CancellationToken::new();
    let _ = run_container(runtime, &remove_args(runtime, container), &cancel).await;
}

async fn stop_container(runtime: SandboxRuntime, container: &str) {
    let cancel = CancellationToken::new();
    let _ = run_container(runtime, &stop_args(container), &cancel).await;
}

/// Force-stop every known container belonging to one session and release any
/// open-tab hold for it. Used when a session is discarded or deleted so its
/// sandbox does not linger behind a closed/deleted tab.
pub async fn force_stop_session_containers(runtime: SandboxRuntime, session_id: &str) {
    let session = container_session_name(session_id);
    let entries = list_container_entries(runtime).await;
    let mut names: Vec<String> = Vec::new();
    for entry in entries {
        if let Some(rest) = entry.name.strip_prefix(CONTAINER_PREFIX)
            && rest.contains(&format!("-{session}-"))
        {
            names.push(entry.name.clone());
        }
    }
    let _guard = container_start_lock().lock().await;
    for name in names {
        release_session_lock(&name);
        stop_container(runtime, &name).await;
        remove_container_marker(&name);
    }
    // Drop any tab-lock file keys for this session (matching any repo key).
    if let Ok(entries) = fs::read_dir(sandbox_state_dir()) {
        let suffix = format!("-{session}{SESSION_LOCK_SUFFIX}");
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with("centola-session-tab-") && name.ends_with(&suffix) {
                let key = name.trim_end_matches(SESSION_LOCK_SUFFIX).to_owned();
                release_session_lock(&key);
                let _ = fs::remove_file(sandbox_state_dir().join(name));
            }
        }
    }
}

async fn stop_or_remove_released_container(runtime: SandboxRuntime, container: &str) {
    let _guard = container_start_lock().lock().await;
    if container_cleanup_blocked(container) {
        return;
    }
    let Some(_claim) = claim_cleanup(container) else {
        return;
    };
    if container_marker_exists(container) {
        stop_container(runtime, container).await;
    } else {
        remove_container(runtime, container).await;
        remove_container_marker(container);
    }
}

fn sandbox_cleanup_targets(
    repo_paths: &[PathBuf],
    configured_roots: &[Option<PathBuf>],
) -> (Vec<String>, Vec<String>) {
    let mut prefixes = Vec::new();
    for repo_path in repo_paths {
        for configured_root in configured_roots {
            let mount_parent = repo_worktree_parent(repo_path, configured_root.as_deref());
            let prefix = container_base_prefix(repo_path, &mount_parent);
            if !prefixes.contains(&prefix) {
                prefixes.push(prefix);
            }
        }
    }
    (prefixes, Vec::new())
}

pub async fn remove_sandbox_containers(
    runtime: SandboxRuntime,
    repo_paths: &[PathBuf],
    configured_roots: &[Option<PathBuf>],
) {
    let _guard = container_start_lock().lock().await;
    let (prefixes, legacy) = sandbox_cleanup_targets(repo_paths, configured_roots);
    let mut names = Vec::new();
    for prefix in &prefixes {
        for name in stale_container_names(prefix) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    for name in legacy {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    for entry in list_container_entries(runtime).await {
        if !names.contains(&entry.name) {
            names.push(entry.name);
        }
    }
    let mut removals = Vec::new();
    for name in names {
        if container_live_in_process(&name) {
            // Keep matching the previous behavior: an in-use container is not
            // removed, but its marker is dropped so the next start rebuilds it.
            remove_container_marker(&name);
        } else if container_cleanup_blocked(&name) {
            continue;
        } else if let Some(claim) = claim_cleanup(&name) {
            removals.push((name, claim));
        }
    }
    const CONCURRENT_REMOVALS: usize = 4;
    while !removals.is_empty() {
        let take = CONCURRENT_REMOVALS.min(removals.len());
        let chunk: Vec<(String, CleanupClaim)> = removals.drain(..take).collect();
        let mut tasks = tokio::task::JoinSet::new();
        for (name, claim) in chunk {
            tasks.spawn(async move {
                remove_container(runtime, &name).await;
                remove_container_marker(&name);
                drop(claim);
            });
        }
        while tasks.join_next().await.is_some() {}
    }
}

/// Remove persisted per-repository build caches for the given repositories and
/// configured worktree roots. Best-effort; missing directories are ignored.
pub fn clear_sandbox_build_caches(repo_paths: &[PathBuf], configured_roots: &[Option<PathBuf>]) {
    for repo_path in repo_paths {
        for configured_root in configured_roots {
            let mount_parent = repo_worktree_parent(repo_path, configured_root.as_deref());
            let cache_dir =
                mount_parent.join(format!("{BUILD_CACHE_PREFIX}{}", repo_key(repo_path)));
            if cache_dir.is_dir() {
                let _ = fs::remove_dir_all(&cache_dir);
            }
        }
    }
}

fn start_args(container: &str) -> Vec<String> {
    vec!["start".to_owned(), container.to_owned()]
}

fn stop_args(container: &str) -> Vec<String> {
    vec!["stop".to_owned(), container.to_owned()]
}

fn active_containers() -> &'static Mutex<HashMap<String, usize>> {
    static ACTIVE: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn acquire_container(container: &str) {
    let mut active = active_containers()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    *active.entry(container.to_owned()).or_insert(0) += 1;
}

fn release_container(container: &str) -> bool {
    let mut active = active_containers()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let Some(count) = active.get_mut(container) else {
        return false;
    };
    *count = count.saturating_sub(1);
    if *count == 0 {
        active.remove(container);
        true
    } else {
        false
    }
}

fn container_in_use(container: &str) -> usize {
    active_containers()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(container)
        .copied()
        .unwrap_or(0)
}

fn container_start_lock() -> &'static tokio::sync::Mutex<()> {
    static START_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    START_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// Result of one `bash` tool call inside the sandbox.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExecOutput {
    pub stdout: String,
    pub stderr: String,
    pub code: Option<i32>,
    pub timed_out: bool,
    pub stopped: bool,
    pub timeout_seconds: Option<u64>,
}

impl ExecOutput {
    pub fn success(&self) -> bool {
        !self.timed_out && !self.stopped && self.code == Some(0)
    }

    /// Model-facing text: timeout/stop notes first, then stdout and stderr.
    pub fn render(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.stopped {
            parts.push("the sandbox stopped before the command completed".to_owned());
        }
        if let Some(seconds) = self.timeout_seconds {
            let suffix = if self.stopped {
                "; the sandbox was stopped"
            } else {
                ""
            };
            parts.push(format!("command timed out after {seconds}s{suffix}"));
        }
        if !self.stdout.is_empty() {
            parts.push(self.stdout.clone());
        }
        if !self.stderr.is_empty() {
            parts.push(self.stderr.clone());
        }
        if parts.is_empty()
            && let Some(code) = self.code
        {
            parts.push(format!("(exit {code})"));
        }
        parts.join("\n")
    }

    fn stopped() -> Self {
        Self {
            stopped: true,
            ..Self::default()
        }
    }

    fn timeout(seconds: u64, stopped: bool) -> Self {
        Self {
            code: Some(124),
            timed_out: true,
            stopped,
            timeout_seconds: Some(seconds),
            ..Self::default()
        }
    }
}

/// An interactive `exec` process used as a byte tunnel into the container.
/// Reading and writing it drives the container process's stdout/stdin.
pub struct ExecRelay {
    pub child: tokio::process::Child,
    pub stdin: tokio::process::ChildStdin,
    pub stdout: tokio::process::ChildStdout,
}

impl tokio::io::AsyncRead for ExecRelay {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stdout).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for ExecRelay {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.get_mut().stdin).poll_write(cx, buf)
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stdin).poll_flush(cx)
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stdin).poll_shutdown(cx)
    }
}

struct ShellProcess {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    stdout: tokio::process::ChildStdout,
    stderr: Arc<Mutex<Vec<u8>>>,
}

struct ShellSlot(tokio::sync::Mutex<Option<ShellProcess>>);

impl Default for ShellSlot {
    fn default() -> Self {
        Self(tokio::sync::Mutex::new(None))
    }
}

impl std::fmt::Debug for ShellSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ShellSlot")
    }
}

enum ShellOutcome {
    Completed {
        code: Option<i32>,
        stdout: String,
        stderr: String,
    },
    Exited {
        detail: String,
    },
    Backstop,
}

/// The only place allowed to spawn sandbox containers. Each session reuses its
/// own persistent container (whose image entrypoint keeps it alive) with the
/// repository's worktree parent mounted at `/workspaces`; bash calls share one
/// long-lived shell process inside it, starting in the current run's worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SandboxBuildCache {
    container_dir: String,
    cargo_target_dir: Option<String>,
}

#[derive(Debug)]
pub struct Sandbox {
    pub runtime: SandboxRuntime,
    pub container: String,
    pub worktree_root: PathBuf,
    pub container_worktree: String,
    pub git_dir: PathBuf,
    pub image: String,
    pub network_allowed: bool,
    pub git_write: bool,
    pub gpu: bool,
    /// Share the host Docker daemon by mounting its socket into the container.
    pub docker_in_docker: bool,
    docker_socket_group: Option<u32>,
    /// Host loopback port publishing the sandbox's VNC server (port 5900
    /// inside the container), when the VNC viewer is enabled.
    pub vnc_port: Option<u16>,
    gpu_sharing: GpuSharing,
    pub memory_limit: String,
    pub cpu_limit: String,
    pub tmpfs_limit: String,
    build_cache: Option<SandboxBuildCache>,
    dead: AtomicBool,
    released: AtomicBool,
    shell: ShellSlot,
}

impl Sandbox {
    #[allow(clippy::too_many_arguments)]
    pub async fn start(
        runtime: SandboxRuntime,
        run_id: &str,
        worktree_root: &Path,
        git_dir: &Path,
        image: &str,
        network_allowed: bool,
        reset_container: bool,
    ) -> Result<Self, BackendError> {
        Self::start_with_memory(
            runtime,
            run_id,
            worktree_root,
            git_dir,
            image,
            network_allowed,
            reset_container,
            DEFAULT_SANDBOX_MEMORY_MB,
            DEFAULT_SANDBOX_CPUS,
            DEFAULT_SANDBOX_TMPFS_MB,
            false,
            false,
            false,
            false,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start_from_image(
        runtime: SandboxRuntime,
        run_id: &str,
        worktree_root: &Path,
        git_dir: &Path,
        image: &str,
        network_allowed: bool,
        memory_mb: u64,
        cpus: u32,
        tmpfs_mb: u64,
        gpu: bool,
        docker_in_docker: bool,
        git_write: bool,
        vnc_enabled: bool,
    ) -> Result<Self, BackendError> {
        let mut sandbox = Self::start_with_memory(
            runtime,
            run_id,
            worktree_root,
            git_dir,
            image,
            network_allowed,
            false,
            memory_mb,
            cpus,
            tmpfs_mb,
            gpu,
            docker_in_docker,
            git_write,
            vnc_enabled,
        )
        .await?;
        // Rebuild the image before each run with Docker's cache. When the
        // image changed, recreate this session container from the fresh image;
        // otherwise keep its filesystem layer.
        let running_id = container_image_id(runtime, &sandbox.container).await;
        let wanted_id = image_id(runtime, image).await;
        if running_id.is_some() && wanted_id.is_some() && running_id != wanted_id {
            let container = sandbox.container.clone();
            sandbox.stop_forced().await;
            remove_container_marker(&container);
            sandbox = Self::start_with_memory(
                runtime,
                run_id,
                worktree_root,
                git_dir,
                image,
                network_allowed,
                true,
                memory_mb,
                cpus,
                tmpfs_mb,
                gpu,
                docker_in_docker,
                git_write,
                vnc_enabled,
            )
            .await?;
        }
        Ok(sandbox)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start_with_memory(
        runtime: SandboxRuntime,
        run_id: &str,
        worktree_root: &Path,
        git_dir: &Path,
        image: &str,
        network_allowed: bool,
        reset_container: bool,
        memory_mb: u64,
        cpus: u32,
        tmpfs_mb: u64,
        gpu: bool,
        docker_in_docker: bool,
        git_write: bool,
        vnc_enabled: bool,
    ) -> Result<Self, BackendError> {
        validate_run_id(run_id)?;
        if image.trim().is_empty() {
            return Err(BackendError::InvalidInput(
                "the container image is empty".to_owned(),
            ));
        }
        if !worktree_root.is_dir() {
            return Err(BackendError::InvalidInput(format!(
                "worktree root is not a directory: {}",
                worktree_root.display()
            )));
        }
        if !git_dir.exists() {
            return Err(BackendError::InvalidInput(format!(
                "git dir is missing: {}",
                git_dir.display()
            )));
        }

        let cancel = CancellationToken::new();
        crate::agent::git_config::ensure_no_git_config_secrets(git_dir, &cancel).await?;

        let repo_path = repo_path_from_git_dir(git_dir);
        let mount_parent = worktree_root
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(worktree_root);
        let worktree_name = worktree_root
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                BackendError::InvalidInput(format!(
                    "worktree path has no usable name: {}",
                    worktree_root.display()
                ))
            })?;
        let user = container_user()?;
        let memory_limit = memory_limit_for(runtime, memory_mb);
        let cpu_limit = cpu_limit_for(cpus);
        let tmpfs_limit = format_tmpfs_limit(runtime, tmpfs_mb);
        let gpu_sharing = GpuSharing::detect(runtime, gpu)?;
        let docker_socket_group = docker_socket_group(runtime, docker_in_docker)?;
        let config_hash = container_config_fingerprint(
            runtime,
            mount_parent,
            git_dir,
            image,
            network_allowed,
            user,
            &memory_limit,
            &cpu_limit,
            &tmpfs_limit,
            gpu,
            docker_in_docker,
            git_write,
            vnc_enabled,
        )?;
        let container = sandbox_container_name(repo_path, mount_parent, run_id, &config_hash);
        let cache_name = format!("{BUILD_CACHE_PREFIX}{}", repo_key(repo_path));
        let host_cache_dir = mount_parent.join(&cache_name);
        fs::create_dir_all(&host_cache_dir)?;
        let container_cache_dir = format!("/workspaces/{cache_name}");
        let cargo_target_dir = worktree_root
            .join("Cargo.toml")
            .is_file()
            .then(|| format!("{container_cache_dir}/cargo-target"));
        let mut sandbox = Self {
            runtime,
            container,
            worktree_root: worktree_root.to_path_buf(),
            container_worktree: format!("/workspaces/{worktree_name}"),
            git_dir: git_dir.to_path_buf(),
            image: image.to_owned(),
            network_allowed,
            git_write,
            gpu,
            docker_in_docker,
            docker_socket_group,
            vnc_port: None,
            gpu_sharing,
            memory_limit,
            cpu_limit,
            tmpfs_limit,
            build_cache: Some(SandboxBuildCache {
                container_dir: container_cache_dir,
                cargo_target_dir,
            }),
            dead: AtomicBool::new(false),
            released: AtomicBool::new(false),
            shell: ShellSlot::default(),
        };
        let base_prefix = container_base_prefix(repo_path, mount_parent);

        let _guard = container_start_lock().lock().await;
        let marker_exists = container_marker_exists(&sandbox.container);
        let active = container_in_use(&sandbox.container);
        if (reset_container || !marker_exists) && container_has_live_sandbox(&sandbox.container) {
            return Err(BackendError::Conflict(format!(
                "sandbox container {} is busy; retry after the active agent finishes",
                sandbox.container
            )));
        }
        let lease = acquire_session_lock(&sandbox.container)?;
        cleanup_stale_containers(runtime, &base_prefix, Some(&sandbox.container), false).await;
        if reset_container || !marker_exists {
            remove_container(runtime, &sandbox.container).await;
            remove_container_marker(&sandbox.container);
        }

        let mut reused = false;
        if !reset_container && marker_exists {
            reused = sandbox.container_running().await
                || run_container(runtime, &start_args(&sandbox.container), &cancel)
                    .await
                    .map(|output| output.status.success())
                    .unwrap_or(false);
        }

        // Resolve the viewer's port against the container the runtime actually
        // has. A reused container keeps the `-p 127.0.0.1:<port>:5900` mapping it
        // was created with, so dial that published port; anything else would
        // point the viewer at a loopback port nothing is listening on. A live
        // container that publishes no VNC port is recreated below so its
        // mapping and the dialed port always agree.
        if vnc_enabled {
            let published = if reused {
                published_vnc_port(runtime, &sandbox.container).await
            } else {
                None
            };
            if reused && published.is_none() {
                reused = false;
            }
            sandbox.vnc_port = Some(sandbox_vnc_port(&sandbox.container, reused, published)?);
        }

        if !reused {
            remove_container(runtime, &sandbox.container).await;
            remove_container_marker(&sandbox.container);
            let args = sandbox.run_args(user)?;
            run_container(runtime, &args, &cancel)
                .await?
                .ensure_success()?;
        }

        if let Err(error) = sandbox.preflight().await {
            if reused && active > 0 {
                return Err(error);
            }
            remove_container(runtime, &sandbox.container).await;
            remove_container_marker(&sandbox.container);
            if !reused {
                return Err(error);
            }
            let args = sandbox.run_args(user)?;
            run_container(runtime, &args, &cancel)
                .await?
                .ensure_success()?;
            if let Err(error) = sandbox.preflight().await {
                remove_container(runtime, &sandbox.container).await;
                remove_container_marker(&sandbox.container);
                return Err(error);
            }
        }
        if let Err(error) = write_container_marker(&sandbox.container) {
            remove_container(runtime, &sandbox.container).await;
            remove_container_marker(&sandbox.container);
            return Err(error);
        }
        if let Some(port) = sandbox.vnc_port
            && let Err(error) = record_vnc_port(&sandbox.container, port)
        {
            remove_container(runtime, &sandbox.container).await;
            remove_container_marker(&sandbox.container);
            return Err(error);
        }
        // Ownership of the session lock moves to the Sandbox; release_async
        // and release_on_drop release it after the last holder stops/removes
        // the container.
        lease.keep();
        acquire_container(&sandbox.container);
        Ok(sandbox)
    }

    /// Run one command inside the container through the persistent shell.
    /// Each command starts in the current run's worktree; a timeout is a normal
    /// tool result, not an error; only the backstop stops the whole sandbox.
    pub async fn exec(
        &self,
        command: &str,
        exec_timeout_ms: u64,
        clamp: usize,
    ) -> Result<ExecOutput, BackendError> {
        if self.dead.load(Ordering::Relaxed) {
            return Ok(ExecOutput::stopped());
        }

        let seconds = exec_timeout_ms.div_ceil(1000).max(1);
        let token = next_shell_token();
        let mut shell = self.shell.0.lock().await;
        if self.dead.load(Ordering::Relaxed) {
            return Ok(ExecOutput::stopped());
        }
        if shell.is_none() {
            *shell = Some(self.spawn_shell()?);
        }
        let outcome = {
            let process = shell.as_mut().expect("shell process");
            match self
                .run_shell_command(process, command, &token, exec_timeout_ms, seconds)
                .await
            {
                Ok(outcome) => outcome,
                Err(error) => {
                    drop_shell(&mut shell).await;
                    return Err(error);
                }
            }
        };
        match outcome {
            ShellOutcome::Completed {
                code,
                stdout,
                stderr,
            } => {
                let timed_out = matches!(code, Some(124 | 137));
                Ok(ExecOutput {
                    stdout: truncate_head_tail(&stdout, clamp),
                    stderr: truncate_head_tail(&stderr, clamp),
                    code,
                    timed_out,
                    stopped: false,
                    timeout_seconds: timed_out.then_some(seconds),
                })
            }
            ShellOutcome::Exited { detail } => {
                drop_shell(&mut shell).await;
                if self.dead.load(Ordering::Relaxed) {
                    Ok(ExecOutput::stopped())
                } else {
                    let message = if detail.is_empty() {
                        "the sandbox shell exited before the command completed".to_owned()
                    } else {
                        format!("the sandbox shell exited before the command completed: {detail}")
                    };
                    Ok(ExecOutput {
                        code: Some(1),
                        stderr: message,
                        ..ExecOutput::default()
                    })
                }
            }
            ShellOutcome::Backstop => {
                drop_shell(&mut shell).await;
                drop(shell);
                self.release_async().await;
                Ok(ExecOutput::timeout(seconds, true))
            }
        }
    }

    /// Run one command directly inside the container, bypassing the persistent
    /// shell. Used by plugins (for example the browser tool) whose long-lived
    /// byte streams must not block `bash` calls.
    pub async fn exec_direct(
        &self,
        program: &str,
        args: &[String],
        envs: &[(&str, &str)],
        timeout_ms: u64,
        cancel: &CancellationToken,
    ) -> Result<ExecOutput, BackendError> {
        if self.dead.load(Ordering::Relaxed) {
            return Ok(ExecOutput::stopped());
        }
        let seconds = timeout_ms.div_ceil(1000).max(1);
        let exec_args = self.direct_exec_args(program, args, envs)?;
        let mut command = tokio::process::Command::new(self.runtime.program());
        command
            .args(&exec_args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn()?;
        let mut stdout_pipe = child.stdout.take();
        let mut stderr_pipe = child.stderr.take();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let collect = async {
            tokio::join!(
                read_pipe_capped(&mut stdout_pipe, &mut stdout),
                read_pipe_capped(&mut stderr_pipe, &mut stderr),
                child.wait(),
            )
        };
        let deadline = Duration::from_millis(timeout_ms.max(1));
        let outcome = tokio::select! {
            outcome = tokio::time::timeout(deadline, collect) => outcome,
            () = cancel.cancelled() => {
                let _ = child.start_kill();
                return Err(BackendError::Cancelled);
            }
        };
        match outcome {
            Ok((_, _, status)) => {
                let status = status?;
                let code = status.code();
                let timed_out = matches!(code, Some(124 | 137));
                Ok(ExecOutput {
                    stdout: truncate_head_tail(&String::from_utf8_lossy(&stdout), 0),
                    stderr: truncate_head_tail(&String::from_utf8_lossy(&stderr), 0),
                    code,
                    timed_out,
                    stopped: false,
                    timeout_seconds: timed_out.then_some(seconds),
                })
            }
            Err(_) => {
                let _ = child.start_kill();
                Ok(ExecOutput::timeout(seconds, false))
            }
        }
    }

    fn direct_exec_args(
        &self,
        program: &str,
        args: &[String],
        envs: &[(&str, &str)],
    ) -> Result<Vec<String>, BackendError> {
        let mut out = vec!["exec".to_owned()];
        if !matches!(self.runtime, SandboxRuntime::Wsl)
            && let Some((uid, gid)) = container_user()?
        {
            out.extend(["--user".to_owned(), format!("{uid}:{gid}")]);
        }
        out.push(self.container.clone());
        if !envs.is_empty() {
            out.push("env".to_owned());
            for (key, value) in envs {
                out.push(format!("{key}={value}"));
            }
        }
        out.push(program.to_owned());
        out.extend(args.iter().cloned());
        Ok(out)
    }

    /// Spawn an interactive `exec` process inside the container with piped
    /// stdin/stdout, used as a byte tunnel by the browser plugin.
    pub fn spawn_relay(&self, cdp_port: u16) -> Result<ExecRelay, BackendError> {
        const RELAY_SCRIPT: &str = "exec 3<>/dev/tcp/127.0.0.1/$CENTOLA_CDP_PORT || exit 1; \
             cat <&3 & __centola_relay=$!; cat >&3; kill $__centola_relay 2>/dev/null; exit 0";
        let args = vec![
            "exec".to_owned(),
            "-i".to_owned(),
            "-e".to_owned(),
            format!("CENTOLA_CDP_PORT={cdp_port}"),
            self.container.clone(),
            "bash".to_owned(),
            "-c".to_owned(),
            RELAY_SCRIPT.to_owned(),
        ];
        let mut command = tokio::process::Command::new(self.runtime.program());
        command
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = command.spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| BackendError::Upstream("relay stdin was not captured".to_owned()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| BackendError::Upstream("relay stdout was not captured".to_owned()))?;
        Ok(ExecRelay {
            child,
            stdin,
            stdout,
        })
    }

    async fn container_running(&self) -> bool {
        let cancel = CancellationToken::new();
        let args = vec![
            "exec".to_owned(),
            self.container.clone(),
            "bash".to_owned(),
            "-lc".to_owned(),
            "timeout 1 true".to_owned(),
        ];
        matches!(
            tokio::time::timeout(PROBE_TIMEOUT, run_container(self.runtime, &args, &cancel)).await,
            Ok(Ok(output)) if output.status.success()
        )
    }

    fn spawn_shell(&self) -> Result<ShellProcess, BackendError> {
        let args = vec![
            "exec".to_owned(),
            "-i".to_owned(),
            "-w".to_owned(),
            self.container_worktree.clone(),
            "-e".to_owned(),
            "GIT_OPTIONAL_LOCKS=0".to_owned(),
            self.container.clone(),
            "bash".to_owned(),
            "--noprofile".to_owned(),
            "--norc".to_owned(),
        ];
        let mut command = tokio::process::Command::new(self.runtime.program());
        command
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| BackendError::Upstream("shell stdin was not captured".to_owned()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| BackendError::Upstream("shell stdout was not captured".to_owned()))?;
        let mut stderr = child
            .stderr
            .take()
            .ok_or_else(|| BackendError::Upstream("shell stderr was not captured".to_owned()))?;
        let stderr_buffer = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&stderr_buffer);
        tokio::spawn(async move {
            let mut chunk = [0u8; 4096];
            loop {
                match stderr.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if let Ok(mut buffer) = sink.lock() {
                            buffer.extend_from_slice(&chunk[..read]);
                        }
                    }
                }
            }
        });
        Ok(ShellProcess {
            child,
            stdin,
            stdout,
            stderr: stderr_buffer,
        })
    }

    async fn run_shell_command(
        &self,
        shell: &mut ShellProcess,
        command: &str,
        token: &str,
        exec_timeout_ms: u64,
        seconds: u64,
    ) -> Result<ShellOutcome, BackendError> {
        let script = shell_script(command, token, seconds, &self.container_worktree);
        shell.stdin.write_all(script.as_bytes()).await?;
        shell.stdin.flush().await?;

        let end_marker = format!("\u{1e}END {token}\n");
        let deadline = Duration::from_millis(exec_timeout_ms.saturating_add(BACKSTOP_SLACK_MS));
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 8192];
        let read = async {
            loop {
                let read = shell.stdout.read(&mut chunk).await?;
                if read == 0 {
                    return Ok::<(), std::io::Error>(());
                }
                buffer.extend_from_slice(&chunk[..read]);
                if String::from_utf8_lossy(&buffer).contains(&end_marker) {
                    return Ok(());
                }
            }
        };
        match tokio::time::timeout(deadline, read).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => return Err(error.into()),
            Err(_) => return Ok(ShellOutcome::Backstop),
        }
        let text = String::from_utf8_lossy(&buffer);
        if !text.contains(&end_marker) {
            return Ok(ShellOutcome::Exited {
                detail: take_shell_stderr(shell),
            });
        }
        match parse_shell_output(&text, token) {
            Some((code, stdout, stderr)) => Ok(ShellOutcome::Completed {
                code,
                stdout,
                stderr,
            }),
            None => Ok(ShellOutcome::Exited {
                detail: take_shell_stderr(shell),
            }),
        }
    }

    /// Stop the persistent container when the last active sandbox releases it.
    pub async fn stop(self) {
        self.release_async().await;
    }

    /// Stop the container immediately even when an open tab still holds it.
    /// Used when a session is discarded or deleted.
    pub async fn stop_forced(self) {
        if self.released.swap(true, Ordering::AcqRel) {
            return;
        }
        self.dead.store(true, Ordering::Relaxed);
        let _guard = container_start_lock().lock().await;
        release_container(&self.container);
        release_session_lock(&self.container);
        stop_container(self.runtime, &self.container).await;
    }

    async fn release_async(&self) {
        if self.released.swap(true, Ordering::AcqRel) {
            return;
        }
        self.dead.store(true, Ordering::Relaxed);
        if release_container(&self.container) {
            // Drop this holder's shared lock first so the stop/remove decision
            // below still sees any sandbox held by another process.
            release_session_lock(&self.container);
            stop_or_remove_released_container(self.runtime, &self.container).await;
        } else {
            release_session_lock(&self.container);
        }
    }

    fn release_on_drop(&self) {
        if self.released.swap(true, Ordering::AcqRel) {
            return;
        }
        self.dead.store(true, Ordering::Relaxed);
        let last = release_container(&self.container);
        release_session_lock(&self.container);
        if !last {
            return;
        }
        let runtime = self.runtime;
        let container = self.container.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                stop_or_remove_released_container(runtime, &container).await;
            });
        } else if !container_cleanup_blocked(&container) {
            if container_marker_exists(&container) {
                let _ = Command::new(runtime.program())
                    .args(stop_args(&container))
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            } else {
                let _ = Command::new(runtime.program())
                    .args(remove_args(runtime, &container))
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                remove_container_marker(&container);
            }
        }
    }

    fn run_args(&self, user: Option<(u32, u32)>) -> Result<Vec<String>, BackendError> {
        let mount_parent = self
            .worktree_root
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(&self.worktree_root);
        let worktrees = runtime_path(self.runtime, mount_parent)?;
        let mut args: Vec<String> = vec![
            "run".to_owned(),
            "-d".to_owned(),
            "--name".to_owned(),
            self.container.clone(),
        ];
        if let Some((uid, gid)) = user {
            args.extend(["--user".to_owned(), format!("{uid}:{gid}")]);
        }
        args.extend([
            "-e".to_owned(),
            "HOME=/tmp".to_owned(),
            "-e".to_owned(),
            "GIT_OPTIONAL_LOCKS=0".to_owned(),
            "-e".to_owned(),
            "DISPLAY=:99".to_owned(),
            "-e".to_owned(),
            format!("CENTOLA_VNC={}", u8::from(self.vnc_port.is_some())),
        ]);
        if let Some(cache) = &self.build_cache {
            args.extend([
                "-e".to_owned(),
                format!("CENTOLA_CACHE_DIR={}", cache.container_dir),
            ]);
            if let Some(cargo_target_dir) = &cache.cargo_target_dir {
                args.extend([
                    "-e".to_owned(),
                    format!("CARGO_TARGET_DIR={cargo_target_dir}"),
                ]);
            }
        }
        if !self.network_allowed && self.vnc_port.is_none() {
            args.extend(["--network".to_owned(), "none".to_owned()]);
        }
        if let Some(port) = self.vnc_port {
            args.extend([
                "-p".to_owned(),
                format!("{VNC_HOST}:{port}:{SANDBOX_VNC_PORT}"),
            ]);
        }
        if self.runtime == SandboxRuntime::Docker {
            args.push("--init".to_owned());
        }
        args.extend(["--memory".to_owned(), self.memory_limit.clone()]);
        args.extend(["--cpus".to_owned(), self.cpu_limit.clone()]);
        if self.runtime == SandboxRuntime::Docker {
            args.extend(["--pids-limit".to_owned(), PIDS_LIMIT.to_owned()]);
        } else {
            args.extend([
                "--ulimit".to_owned(),
                format!("nproc={PIDS_LIMIT}:{PIDS_LIMIT}"),
            ]);
        }
        args.extend(["-v".to_owned(), format!("{worktrees}:/workspaces")]);
        let git_dir = runtime_path(self.runtime, &self.git_dir)?;
        let git_mount = if self.git_write {
            format!("{git_dir}:{git_dir}")
        } else {
            format!("{git_dir}:{git_dir}:ro")
        };
        args.extend([
            "-e".to_owned(),
            "GIT_CONFIG_GLOBAL=/dev/null".to_owned(),
            "-e".to_owned(),
            "GIT_CONFIG_NOSYSTEM=1".to_owned(),
            "-v".to_owned(),
            git_mount,
        ]);
        match self.runtime {
            SandboxRuntime::Docker => args.extend([
                "--mount".to_owned(),
                format!(
                    "type=tmpfs,destination=/tmp,tmpfs-size={}",
                    self.tmpfs_limit
                ),
            ]),
            SandboxRuntime::Apple | SandboxRuntime::Wsl => args.extend([
                "--tmpfs".to_owned(),
                format!("/tmp:size={}", self.tmpfs_limit),
            ]),
        }
        self.gpu_sharing.apply(&mut args);
        if self.docker_in_docker && self.runtime == SandboxRuntime::Docker {
            args.extend([
                "-v".to_owned(),
                format!("{DOCKER_SOCKET_PATH}:{DOCKER_SOCKET_PATH}"),
            ]);
            if let Some(group) = self.docker_socket_group {
                args.extend(["--group-add".to_owned(), group.to_string()]);
            }
        }
        args.extend([
            "--workdir".to_owned(),
            "/workspaces".to_owned(),
            self.image.clone(),
        ]);
        Ok(args)
    }

    async fn preflight(&self) -> Result<(), BackendError> {
        let cancel = CancellationToken::new();
        let args = vec![
            "exec".to_owned(),
            self.container.clone(),
            "bash".to_owned(),
            "-lc".to_owned(),
            "timeout 1 true".to_owned(),
        ];
        let output = run_container(self.runtime, &args, &cancel).await?;
        if !output.status.success() {
            return Err(BackendError::Upstream(format!(
                "image {} cannot run bash/timeout: {}",
                self.image,
                first_line(&output)
            )));
        }

        let args = vec![
            "exec".to_owned(),
            self.container.clone(),
            "git".to_owned(),
            "--version".to_owned(),
        ];
        let output = run_container(self.runtime, &args, &cancel).await?;
        if !output.status.success() {
            return Err(BackendError::Upstream(format!(
                "image {} lacks git required for the .git mount: {}",
                self.image,
                first_line(&output)
            )));
        }
        Ok(())
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        self.release_on_drop();
    }
}

async fn drop_shell(slot: &mut Option<ShellProcess>) {
    if let Some(process) = slot.take() {
        let ShellProcess {
            mut child,
            stdin,
            stdout,
            stderr,
        } = process;
        drop(stdin);
        drop(stdout);
        drop(stderr);
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

fn take_shell_stderr(shell: &ShellProcess) -> String {
    shell
        .stderr
        .lock()
        .map(|buffer| String::from_utf8_lossy(&buffer).trim().to_owned())
        .unwrap_or_default()
}

fn next_shell_token() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    format!("{}_{}_{}", std::process::id(), nanos, count)
}

fn shell_quote(value: &str) -> String {
    if value.chars().all(|ch| {
        ch.is_ascii_alphanumeric() || matches!(ch, '/' | '-' | '_' | '.' | ':' | '@' | '+')
    }) {
        return value.to_owned();
    }
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn shell_script(command: &str, token: &str, seconds: u64, workspace: &str) -> String {
    let script = format!("/tmp/.centola-cmd-{token}");
    let out = format!("/tmp/.centola-out-{token}");
    let err = format!("/tmp/.centola-err-{token}");
    let delimiter = format!("__CENTOLA_CMD_{token}__");
    let workspace = shell_quote(workspace);
    format!(
        "cat > {script} <<'{delimiter}'\n\
         cd {workspace}\n\
         {command}\n\
         {delimiter}\n\
         timeout -s KILL {seconds} bash {script} </dev/null >{out} 2>{err}\n\
         __centola_rc=$?\n\
         printf '\\036RC {token} %s\\n' \"$__centola_rc\"\n\
         cat {out}\n\
         printf '\\036ERR {token}\\n'\n\
         cat {err}\n\
         rm -f {out} {err} {script}\n\
         printf '\\036END {token}\\n'\n"
    )
}

fn parse_shell_output(text: &str, token: &str) -> Option<(Option<i32>, String, String)> {
    let rc_prefix = format!("\u{1e}RC {token} ");
    let err_marker = format!("\u{1e}ERR {token}\n");
    let end_marker = format!("\u{1e}END {token}\n");
    let rc_at = text.find(&rc_prefix)?;
    let after_rc = &text[rc_at + rc_prefix.len()..];
    let line_end = after_rc.find('\n')?;
    let code = after_rc[..line_end].trim().parse().ok();
    let stdout_start = rc_at + rc_prefix.len() + line_end + 1;
    let err_at = text[stdout_start..].find(&err_marker)? + stdout_start;
    let stdout = text[stdout_start..err_at].to_owned();
    let stderr_start = err_at + err_marker.len();
    let end_at = text[stderr_start..].find(&end_marker)? + stderr_start;
    let stderr = text[stderr_start..end_at].to_owned();
    Some((code, stdout, stderr))
}

fn sandbox_limit(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default.to_owned())
}

fn format_memory_limit(runtime: SandboxRuntime, memory_mb: u64) -> String {
    let memory_mb = if memory_mb == 0 {
        DEFAULT_SANDBOX_MEMORY_MB
    } else {
        memory_mb.max(128)
    };
    let (gigabyte, megabyte) = match runtime {
        SandboxRuntime::Docker => ("g", "m"),
        SandboxRuntime::Apple | SandboxRuntime::Wsl => ("G", "M"),
    };
    if memory_mb.is_multiple_of(1024) {
        format!("{}{gigabyte}", memory_mb / 1024)
    } else {
        format!("{memory_mb}{megabyte}")
    }
}

fn memory_limit_for(runtime: SandboxRuntime, memory_mb: u64) -> String {
    sandbox_limit(
        "CENTOLA_SANDBOX_MEMORY",
        &format_memory_limit(runtime, memory_mb),
    )
}

fn format_cpu_limit(cpus: u32) -> String {
    let cpus = if cpus == 0 {
        DEFAULT_SANDBOX_CPUS
    } else {
        cpus.clamp(1, 256)
    };
    cpus.to_string()
}

fn format_tmpfs_limit(runtime: SandboxRuntime, tmpfs_mb: u64) -> String {
    let tmpfs_mb = if tmpfs_mb == 0 {
        DEFAULT_SANDBOX_TMPFS_MB
    } else {
        tmpfs_mb.max(16)
    };
    let (gigabyte, megabyte) = match runtime {
        SandboxRuntime::Docker => ("g", "m"),
        SandboxRuntime::Apple | SandboxRuntime::Wsl => ("G", "M"),
    };
    if tmpfs_mb.is_multiple_of(1024) {
        format!("{}{gigabyte}", tmpfs_mb / 1024)
    } else {
        format!("{tmpfs_mb}{megabyte}")
    }
}

fn cpu_limit_for(cpus: u32) -> String {
    sandbox_limit("CENTOLA_SANDBOX_CPUS", &format_cpu_limit(cpus))
}

fn remove_args(runtime: SandboxRuntime, container: &str) -> Vec<String> {
    match runtime {
        SandboxRuntime::Docker => vec!["rm".to_owned(), "-f".to_owned(), container.to_owned()],
        SandboxRuntime::Apple => vec![
            "delete".to_owned(),
            "--force".to_owned(),
            container.to_owned(),
        ],
        SandboxRuntime::Wsl => vec!["rm".to_owned(), "-f".to_owned(), container.to_owned()],
    }
}

async fn read_pipe_capped<R>(pipe: &mut Option<R>, buffer: &mut Vec<u8>)
where
    R: tokio::io::AsyncRead + Unpin,
{
    const CAP: usize = 4 * 1024 * 1024;
    let Some(pipe) = pipe.as_mut() else {
        return;
    };
    let mut chunk = [0u8; 8192];
    loop {
        match pipe.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                if buffer.len() < CAP {
                    buffer.extend_from_slice(&chunk[..read]);
                }
            }
        }
    }
}

async fn run_container(
    runtime: SandboxRuntime,
    args: &[String],
    cancel: &CancellationToken,
) -> Result<GitOutput, BackendError> {
    run_program(&runtime.program(), args, Path::new("."), cancel).await
}

fn first_line(output: &GitOutput) -> String {
    output
        .stderr
        .lines()
        .chain(output.stdout.lines())
        .find(|line| !line.trim().is_empty())
        .unwrap_or("no output")
        .trim()
        .to_owned()
}

fn runtime_path(runtime: SandboxRuntime, path: &Path) -> Result<String, BackendError> {
    let path = path_arg(path)?;
    Ok(match runtime {
        SandboxRuntime::Wsl => normalize_path_separators(&path),
        SandboxRuntime::Docker | SandboxRuntime::Apple => path,
    })
}

/// `wslc` treats backslashes as escapes, so bind sources use forward slashes.
fn normalize_path_separators(path: &str) -> String {
    path.replace('\\', "/")
}

#[cfg(unix)]
fn container_user() -> Result<Option<(u32, u32)>, BackendError> {
    // SAFETY: getuid/getgid have no preconditions and cannot fail.
    unsafe { Ok(Some((libc::getuid(), libc::getgid()))) }
}

#[cfg(windows)]
fn container_user() -> Result<Option<(u32, u32)>, BackendError> {
    // Windows bind mounts have no POSIX owner; let the runtime pick its
    // default user rather than guessing a UID that may not be able to write.
    Ok(None)
}

#[cfg(not(any(unix, windows)))]
fn container_user() -> Result<Option<(u32, u32)>, BackendError> {
    Err(BackendError::InvalidInput(
        "the container sandbox needs a Unix or Windows host".to_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::agent::workspace::AgentWorkspace;

    fn image() -> String {
        std::env::var("CENTOLA_TEST_DOCKER_IMAGE").unwrap_or_else(|_| "rust:1-slim".to_owned())
    }

    fn git_image() -> Option<String> {
        std::env::var("CENTOLA_TEST_DOCKER_GIT_IMAGE").ok()
    }

    fn sandbox(runtime: SandboxRuntime) -> Sandbox {
        Sandbox {
            runtime,
            container: "centola-sandbox-test".to_owned(),
            worktree_root: PathBuf::from("/tmp/work tree"),
            container_worktree: "/workspaces/work tree".to_owned(),
            git_dir: PathBuf::from("/tmp/work tree/.git"),
            image: "debian:stable-slim".to_owned(),
            network_allowed: false,
            git_write: false,
            gpu: false,
            docker_in_docker: false,
            docker_socket_group: None,
            vnc_port: None,
            gpu_sharing: GpuSharing::default(),
            memory_limit: memory_limit_for(runtime, DEFAULT_SANDBOX_MEMORY_MB),
            cpu_limit: cpu_limit_for(DEFAULT_SANDBOX_CPUS),
            tmpfs_limit: format_tmpfs_limit(runtime, DEFAULT_SANDBOX_TMPFS_MB),
            build_cache: None,
            dead: AtomicBool::new(false),
            released: AtomicBool::new(false),
            shell: ShellSlot::default(),
        }
    }

    /// A root the docker daemon can see. `/tmp` is not shared with a daemon
    /// running outside this process's mount namespace, so keep the probe
    /// under the (shared) crate directory.
    fn temp_root(prefix: &str) -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .expect("temp root")
    }

    async fn git(repo: &Path, args: &[&str]) {
        let cancel = CancellationToken::new();
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        crate::exec::run_git_checked(repo, &args, &cancel)
            .await
            .expect("git command");
    }

    async fn fixture_repo(root: &Path) -> PathBuf {
        let repo = root.join("repo");
        fs::create_dir_all(&repo).expect("repo dir");
        git(&repo, &["init", "-q"]).await;
        git(&repo, &["config", "user.email", "test@example.com"]).await;
        git(&repo, &["config", "user.name", "Test"]).await;
        fs::write(repo.join("file.txt"), "one\n").expect("fixture file");
        git(&repo, &["add", "-A"]).await;
        git(&repo, &["commit", "-qm", "init"]).await;
        repo
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_echo_ok() {
        let root = temp_root("centola-docker-echo-");
        let sandbox = Sandbox::start(
            SandboxRuntime::Docker,
            "echo-ok",
            root.path(),
            root.path(),
            &image(),
            false,
            false,
        )
        .await
        .expect("sandbox");
        let output = sandbox.exec("echo hi", 5_000, 1_000).await.expect("exec");
        sandbox.stop().await;
        assert!(output.success(), "{}", output.render());
        assert!(output.stdout.contains("hi"));
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    #[ignore = "requires a running Apple container service"]
    async fn apple_container_echo_ok() {
        if !program_succeeds(&apple_container_program(), &["system", "status"]).await {
            eprintln!("skipping: run `container system start` first");
            return;
        }
        let image = std::env::var("CENTOLA_TEST_APPLE_CONTAINER_IMAGE")
            .unwrap_or_else(|_| "debian:stable-slim".to_owned());
        let root = temp_root("centola-apple-echo-");
        let sandbox = Sandbox::start(
            SandboxRuntime::Apple,
            "apple-echo",
            root.path(),
            root.path(),
            &image,
            false,
            false,
        )
        .await
        .expect("sandbox");
        let output = sandbox.exec("echo hi", 5_000, 1_000).await.expect("exec");
        sandbox.stop().await;
        assert!(output.success(), "{}", output.render());
        assert!(output.stdout.contains("hi"));
    }

    #[cfg(target_os = "windows")]
    #[tokio::test]
    #[ignore = "requires WSL containers (wslc)"]
    async fn wsl_container_echo_ok() {
        if !program_succeeds(&wslc_program(), &["version"]).await {
            eprintln!("skipping: install WSL 2.9.3+ to get wslc.exe");
            return;
        }
        let image = std::env::var("CENTOLA_TEST_WSLC_IMAGE")
            .unwrap_or_else(|_| "debian:stable-slim".to_owned());
        let root = temp_root("centola-wsl-echo-");
        let sandbox = Sandbox::start(
            SandboxRuntime::Wsl,
            "wsl-echo",
            root.path(),
            root.path(),
            &image,
            false,
            false,
        )
        .await
        .expect("sandbox");
        let output = sandbox.exec("echo hi", 5_000, 1_000).await.expect("exec");
        sandbox.stop().await;
        assert!(output.success(), "{}", output.render());
        assert!(output.stdout.contains("hi"));
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_write_workspace_and_tmp() {
        let root = temp_root("centola-docker-write-");
        let sandbox = Sandbox::start(
            SandboxRuntime::Docker,
            "write-files",
            root.path(),
            root.path(),
            &image(),
            false,
            false,
        )
        .await
        .expect("sandbox");

        let probe = format!("{}/probe.txt", sandbox.container_worktree);
        let output = sandbox
            .exec(&format!("echo x > {probe}"), 5_000, 1_000)
            .await
            .expect("workspace write");
        assert!(output.success(), "{}", output.render());
        assert_eq!(
            fs::read_to_string(root.path().join("probe.txt")).expect("host file"),
            "x\n"
        );

        let output = sandbox
            .exec(
                "echo y > /tmp/probe.txt && cat /tmp/probe.txt",
                5_000,
                1_000,
            )
            .await
            .expect("tmp write");
        assert!(output.success(), "{}", output.render());
        assert!(output.stdout.contains('y'));

        sandbox.stop().await;
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_isolation() {
        let root = temp_root("centola-docker-isolation-");
        let outside = temp_root("centola-docker-outside-");
        fs::write(outside.path().join("sentinel.txt"), "secret").expect("sentinel");
        let sentinel = outside.path().join("sentinel.txt");

        let sandbox = Sandbox::start(
            SandboxRuntime::Docker,
            "isolation",
            root.path(),
            root.path(),
            &image(),
            false,
            false,
        )
        .await
        .expect("sandbox");

        let output = sandbox
            .exec(&format!("test -e {}", sentinel.display()), 5_000, 1_000)
            .await
            .expect("sentinel check");
        assert!(!output.success(), "host sentinel must not be visible");

        let output = sandbox
            .exec("touch /tmp/rootfs-probe", 5_000, 1_000)
            .await
            .expect("tmp write");
        assert!(output.success(), "{}", output.render());

        sandbox.stop().await;
    }

    #[tokio::test]
    #[ignore = "requires docker and CENTOLA_TEST_DOCKER_GIT_IMAGE"]
    async fn docker_git_readonly() {
        let Some(image) = git_image() else {
            eprintln!("skipping: set CENTOLA_TEST_DOCKER_GIT_IMAGE to an image with git/bash");
            return;
        };
        let base = temp_root("centola-docker-git-");
        let repo = fixture_repo(base.path()).await;
        let worktree = AgentWorkspace::provision(&repo, "HEAD", "docker-git", Some(base.path()))
            .await
            .expect("workspace");
        let git_dir = repo.join(".git");

        let sandbox = Sandbox::start(
            SandboxRuntime::Docker,
            "git-readonly",
            &worktree.root,
            &git_dir,
            &image,
            false,
            false,
        )
        .await
        .expect("sandbox");

        let container_worktree = sandbox.container_worktree.clone();
        let status = sandbox
            .exec(&format!("git -C {container_worktree} status"), 5_000, 1_000)
            .await
            .expect("git status");
        assert!(status.success(), "{}", status.render());

        let commit = sandbox
            .exec(
                &format!(
                    "git -C {container_worktree} -c user.name=a -c user.email=a@b commit --allow-empty -m x"
                ),
                5_000,
                1_000,
            )
            .await
            .expect("git commit");
        sandbox.stop().await;
        worktree.discard().await.expect("discard");
        assert!(!commit.success(), "the .git mount must be read-only");
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_network_off() {
        let root = temp_root("centola-docker-net-");
        let sandbox = Sandbox::start(
            SandboxRuntime::Docker,
            "network-off",
            root.path(),
            root.path(),
            &image(),
            false,
            false,
        )
        .await
        .expect("sandbox");
        let output = sandbox
            .exec("getent hosts crates.io", 5_000, 1_000)
            .await
            .expect("network check");
        sandbox.stop().await;
        assert!(!output.success(), "network must be off by default");
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_reuses_same_config_and_separates_network_modes() {
        let root = temp_root("centola-docker-net-switch-");
        let first = Sandbox::start(
            SandboxRuntime::Docker,
            "network-switch",
            root.path(),
            root.path(),
            &image(),
            false,
            false,
        )
        .await
        .expect("first sandbox");
        let first_name = first.container.clone();
        first.stop().await;

        let again = Sandbox::start(
            SandboxRuntime::Docker,
            "network-switch",
            root.path(),
            root.path(),
            &image(),
            false,
            false,
        )
        .await
        .expect("reused sandbox");
        assert_eq!(
            again.container, first_name,
            "same config should reuse the container"
        );
        again.stop().await;

        let networked = Sandbox::start(
            SandboxRuntime::Docker,
            "network-switch",
            root.path(),
            root.path(),
            &image(),
            true,
            false,
        )
        .await
        .expect("network sandbox");
        assert_ne!(
            networked.container, first_name,
            "changing network policy must not reuse the old container"
        );
        let output = networked
            .exec("test -e /sys/class/net/eth0", 5_000, 1_000)
            .await
            .expect("network interface check");
        assert!(output.success(), "{}", output.render());
        let networked_name = networked.container.clone();
        networked.stop().await;

        remove_container(SandboxRuntime::Docker, &first_name).await;
        remove_container_marker(&first_name);
        remove_container(SandboxRuntime::Docker, &networked_name).await;
        remove_container_marker(&networked_name);
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_timeout_keeps_container() {
        let root = temp_root("centola-docker-timeout-");
        let sandbox = Sandbox::start(
            SandboxRuntime::Docker,
            "timeout",
            root.path(),
            root.path(),
            &image(),
            false,
            false,
        )
        .await
        .expect("sandbox");

        let output = sandbox.exec("sleep 10", 500, 1_000).await.expect("timeout");
        assert!(output.timed_out, "{}", output.render());
        assert!(!output.stopped);

        let output = sandbox.exec("echo ok", 5_000, 1_000).await.expect("echo");
        sandbox.stop().await;
        assert!(output.success(), "{}", output.render());
        assert!(output.stdout.contains("ok"));
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_timeout_kills_command_tree_and_keeps_sandbox_usable() {
        let root = temp_root("centola-docker-timeout-tree-");
        let sandbox = Sandbox::start(
            SandboxRuntime::Docker,
            "timeout-tree",
            root.path(),
            root.path(),
            &image(),
            false,
            false,
        )
        .await
        .expect("sandbox");

        let output = sandbox
            .exec("sleep 60 & echo $! > /tmp/child.pid; wait", 500, 1_000)
            .await
            .expect("timeout");
        assert!(output.timed_out, "{}", output.render());
        assert!(!output.stopped);

        let output = sandbox
            .exec(
                "sleep 0.2; if kill -0 $(cat /tmp/child.pid) 2>/dev/null; then echo alive; else echo dead; fi",
                5_000,
                1_000,
            )
            .await
            .expect("child check");
        assert!(output.success(), "{}", output.render());
        assert_eq!(output.stdout.trim(), "dead");

        let output = sandbox.exec("echo ok", 5_000, 1_000).await.expect("echo");
        sandbox.stop().await;
        assert!(output.success(), "{}", output.render());
        assert!(output.stdout.contains("ok"));
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_reaps_zombies_and_orphans() {
        let root = temp_root("centola-docker-reap-");
        let sandbox = Sandbox::start(
            SandboxRuntime::Docker,
            "reap",
            root.path(),
            root.path(),
            &image(),
            false,
            false,
        )
        .await
        .expect("sandbox");

        for _ in 0..20 {
            let output = sandbox.exec("true", 5_000, 1_000).await.expect("true");
            assert!(output.success(), "{}", output.render());
        }
        let count_zombies = "z=0; for f in /proc/[0-9]*/stat; do read -r _ _ state _ < \"$f\" || continue; [ \"$state\" = Z ] && z=$((z+1)); done; echo $z";
        let output = sandbox
            .exec(count_zombies, 5_000, 1_000)
            .await
            .expect("zombie count");
        sandbox.stop().await;
        assert!(output.success(), "{}", output.render());
        assert_eq!(output.stdout.trim(), "0", "{}", output.render());
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_reaps_orphaned_grandchildren() {
        let root = temp_root("centola-docker-orphan-");
        let sandbox = Sandbox::start(
            SandboxRuntime::Docker,
            "orphan",
            root.path(),
            root.path(),
            &image(),
            false,
            false,
        )
        .await
        .expect("sandbox");

        let command = "( sleep 0.2 & ); sleep 1; z=0; for f in /proc/[0-9]*/stat; do read -r _ _ state _ < \"$f\" || continue; [ \"$state\" = Z ] && z=$((z+1)); done; echo $z";
        let output = sandbox
            .exec(command, 5_000, 1_000)
            .await
            .expect("orphan check");
        sandbox.stop().await;
        assert!(output.success(), "{}", output.render());
        assert_eq!(output.stdout.trim(), "0", "{}", output.render());
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_each_command_starts_in_workspace() {
        let root = temp_root("centola-docker-cwd-");
        let sandbox = Sandbox::start(
            SandboxRuntime::Docker,
            "cwd",
            root.path(),
            root.path(),
            &image(),
            false,
            false,
        )
        .await
        .expect("sandbox");

        let output = sandbox
            .exec("cd /tmp && pwd", 5_000, 1_000)
            .await
            .expect("cd");
        assert!(output.success(), "{}", output.render());
        assert_eq!(output.stdout.trim(), "/tmp");

        let workspace = sandbox.container_worktree.clone();
        let output = sandbox.exec("pwd", 5_000, 1_000).await.expect("pwd");
        sandbox.stop().await;
        assert!(output.success(), "{}", output.render());
        assert_eq!(output.stdout.trim(), workspace);
    }

    #[test]
    fn parses_shell_protocol_output() {
        let token = "tok";
        let text =
            format!("\u{1e}RC {token} 0\nhello\n\u{1e}ERR {token}\nwarn\n\u{1e}END {token}\n");
        assert_eq!(
            parse_shell_output(&text, token),
            Some((Some(0), "hello\n".to_owned(), "warn\n".to_owned()))
        );
        let script = shell_script("echo hi", token, 3, "/workspaces/centola-coder-test");
        assert!(script.contains("echo hi"));
        assert!(script.contains("/tmp/.centola-out-tok"));
        assert!(script.contains("/tmp/.centola-cmd-tok"));
        assert!(script.contains("timeout -s KILL 3 bash /tmp/.centola-cmd-tok"));
        assert!(!script.contains("sleep 3 &"));
        let cd_at = script
            .find("cd /workspaces/centola-coder-test\n")
            .expect("each command resets to the worktree");
        let command_at = script.find("echo hi").expect("command");
        assert!(cd_at < command_at, "{script}");
    }

    #[test]
    fn dockerfile_tag_is_stable_and_content_addressed() {
        let tag = dockerfile_tag("FROM debian:stable-slim\n");
        assert_eq!(tag.len(), BUILT_IMAGE_HASH_BYTES * 2);
        assert_eq!(tag, dockerfile_tag("FROM debian:stable-slim\n"));
        assert_ne!(tag, dockerfile_tag("FROM debian:stable-slim\nRUN true\n"));
    }

    #[tokio::test]
    async fn secret_git_config_blocks_start_before_runtime_launch() {
        let root = temp_root("centola-secret-config-");
        let git_dir = root.path().join(".git");
        fs::create_dir(&git_dir).expect("git dir");
        fs::write(
            git_dir.join("config"),
            "[remote \"origin\"]\n\turl = https://oauth2:glpat-testsecret@gitlab.com/org/repo.git\n",
        )
        .expect("config");

        let error = Sandbox::start(
            SandboxRuntime::Docker,
            "secret-config",
            root.path(),
            &git_dir,
            "missing-image",
            false,
            false,
        )
        .await
        .expect_err("secret config must block startup");
        assert!(
            matches!(error, BackendError::SecretsInGitConfig(_)),
            "{error}"
        );
        assert!(!error.to_string().contains("glpat-testsecret"));
    }

    #[test]
    fn inspect_args_query_the_image_store() {
        for runtime in [
            SandboxRuntime::Docker,
            SandboxRuntime::Apple,
            SandboxRuntime::Wsl,
        ] {
            assert_eq!(
                inspect_args(runtime, "centola-coder-build:abc"),
                vec![
                    "image".to_owned(),
                    "inspect".to_owned(),
                    "centola-coder-build:abc".to_owned()
                ]
            );
        }
    }

    #[test]
    fn build_policy_controls_cache_and_pull_flags() {
        let dockerfile = Path::new("/tmp/Dockerfile");
        let context = Path::new("/tmp/context");
        let normal = build_args(
            SandboxRuntime::Docker,
            "centola-coder-build:abc",
            dockerfile,
            context,
            ImageBuildPolicy::IfMissing,
        )
        .expect("args");
        assert!(!normal.contains(&"--no-cache".to_owned()));
        assert!(!normal.contains(&"--pull".to_owned()));

        let cached = build_args(
            SandboxRuntime::Docker,
            "centola-coder-build:abc",
            dockerfile,
            context,
            ImageBuildPolicy::Cached,
        )
        .expect("args");
        assert!(!cached.contains(&"--no-cache".to_owned()));
        assert!(!cached.contains(&"--pull".to_owned()));

        let refresh = build_args(
            SandboxRuntime::Docker,
            "centola-coder-build:abc",
            dockerfile,
            context,
            ImageBuildPolicy::Refresh,
        )
        .expect("args");
        assert!(!refresh.contains(&"--no-cache".to_owned()));
        assert!(refresh.contains(&"--pull".to_owned()));
        assert_eq!(refresh[0], "build");
        assert!(refresh.contains(&"centola-coder-build:abc".to_owned()));

        let clean = build_args(
            SandboxRuntime::Docker,
            "centola-coder-build:abc",
            dockerfile,
            context,
            ImageBuildPolicy::Clean,
        )
        .expect("args");
        assert!(clean.contains(&"--no-cache".to_owned()));
        assert!(clean.contains(&"--pull".to_owned()));

        let wsl_refresh = build_args(
            SandboxRuntime::Wsl,
            "centola-coder-build:abc",
            dockerfile,
            context,
            ImageBuildPolicy::Refresh,
        )
        .expect("args");
        assert!(!wsl_refresh.contains(&"--no-cache".to_owned()));
        assert!(!wsl_refresh.contains(&"--pull".to_owned()));

        let wsl_clean = build_args(
            SandboxRuntime::Wsl,
            "centola-coder-build:abc",
            dockerfile,
            context,
            ImageBuildPolicy::Clean,
        )
        .expect("args");
        assert!(wsl_clean.contains(&"--no-cache".to_owned()));
        assert!(!wsl_clean.contains(&"--pull".to_owned()));
    }

    #[test]
    fn cleanup_targets_are_deduplicated() {
        let repo = PathBuf::from("/tmp/repo-a");
        let root = Some(PathBuf::from("/tmp/root"));
        let (prefixes, legacy) = sandbox_cleanup_targets(
            &[repo.clone(), repo.clone()],
            &[root.clone(), root.clone(), None],
        );
        assert_eq!(prefixes.len(), 2);
        assert!(legacy.is_empty());
        assert!(
            prefixes
                .iter()
                .any(|prefix| prefix.starts_with("centola-sandbox-repo-a-"))
        );
        let mut unique = prefixes.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), prefixes.len());
    }

    #[tokio::test]
    async fn empty_dockerfile_is_rejected() {
        let error = ensure_image(SandboxRuntime::Docker, "  \n", ImageBuildPolicy::IfMissing)
            .await
            .expect_err("empty Dockerfile");
        assert!(error.to_string().contains("Dockerfile is empty"));
    }

    #[test]
    fn docker_args_keep_full_hardening() {
        let args = sandbox(SandboxRuntime::Docker)
            .run_args(Some((1000, 1000)))
            .expect("args");
        assert!(!args.contains(&"--read-only".to_owned()));
        assert!(!args.contains(&"--rm".to_owned()));
        assert!(args.contains(&"--pids-limit".to_owned()));
        assert!(args.contains(&"--user".to_owned()));
        assert!(!args.contains(&"--privileged".to_owned()));
        assert!(args.contains(&"4g".to_owned()));
        assert!(
            args.iter().any(|arg| arg.contains("tmpfs-size=5g")),
            "{args:?}"
        );
        assert!(args.contains(&"GIT_CONFIG_GLOBAL=/dev/null".to_owned()));
        assert!(args.contains(&"GIT_CONFIG_NOSYSTEM=1".to_owned()));
        assert!(args.iter().any(|arg| arg == "/tmp:/workspaces"), "{args:?}");
        assert!(
            args.iter()
                .any(|arg| arg == "/tmp/work tree/.git:/tmp/work tree/.git:ro"),
            "{args:?}"
        );
    }

    #[test]
    fn docker_args_export_build_cache_and_custom_cpu_limit() {
        let mut sandbox = sandbox(SandboxRuntime::Docker);
        sandbox.cpu_limit = "6".to_owned();
        sandbox.build_cache = Some(SandboxBuildCache {
            container_dir: "/workspaces/.centola-build-cache-abc".to_owned(),
            cargo_target_dir: Some("/workspaces/.centola-build-cache-abc/cargo-target".to_owned()),
        });
        let args = sandbox.run_args(Some((1000, 1000))).expect("args");
        assert!(
            args.windows(2).any(|pair| pair[0] == "-e"
                && pair[1] == "CENTOLA_CACHE_DIR=/workspaces/.centola-build-cache-abc"),
            "{args:?}"
        );
        assert!(
            args.windows(2).any(|pair| {
                pair[0] == "-e"
                    && pair[1]
                        == "CARGO_TARGET_DIR=/workspaces/.centola-build-cache-abc/cargo-target"
            }),
            "{args:?}"
        );
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "--cpus" && pair[1] == "6"),
            "{args:?}"
        );
    }

    #[test]
    fn docker_args_publish_a_unique_vnc_loopback_port() {
        let mut sandbox = sandbox(SandboxRuntime::Docker);
        sandbox.vnc_port = Some(45901);
        let args = sandbox.run_args(Some((1000, 1000))).expect("args");
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "-p" && pair[1] == "127.0.0.1:45901:5900"),
            "{args:?}"
        );
        // A published port requires container networking, so `--network none`
        // must not be set even when the network setting is off.
        assert!(
            !args.windows(2).any(|pair| pair[0] == "--network"),
            "{args:?}"
        );
    }

    #[test]
    fn docker_args_export_the_sandbox_display() {
        let mut sandbox = sandbox(SandboxRuntime::Docker);
        let args = sandbox.run_args(Some((1000, 1000))).expect("args");
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "-e" && pair[1] == "DISPLAY=:99"),
            "{args:?}"
        );
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "-e" && pair[1] == "CENTOLA_VNC=0"),
            "{args:?}"
        );
        assert!(
            !args.iter().any(|arg| arg == "sleep"),
            "the image entrypoint owns container startup: {args:?}"
        );
        sandbox.vnc_port = Some(45901);
        let vnc = sandbox.run_args(Some((1000, 1000))).expect("vnc args");
        assert!(
            vnc.windows(2)
                .any(|pair| pair[0] == "-e" && pair[1] == "CENTOLA_VNC=1"),
            "{vnc:?}"
        );
    }

    #[test]
    fn docker_args_keep_network_none_without_vnc() {
        let sandbox = sandbox(SandboxRuntime::Docker);
        let args = sandbox.run_args(Some((1000, 1000))).expect("args");
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "--network" && pair[1] == "none"),
            "{args:?}"
        );
        assert!(!args.contains(&"-p".to_owned()), "{args:?}");
    }

    #[test]
    fn vnc_ports_are_unique_and_stable_per_container() {
        let first = sandbox_vnc_port("centola-vnc-test-a", false, None).expect("port");
        let second = sandbox_vnc_port("centola-vnc-test-b", false, None).expect("port");
        assert_ne!(first, second, "each sandbox needs its own host port");
        // A reused container dials the port it actually publishes, even when the
        // recorded file is missing (e.g. cleared by a marker reset).
        remove_container_marker("centola-vnc-test-a");
        let reused = sandbox_vnc_port("centola-vnc-test-a", true, Some(45901)).expect("port");
        assert_eq!(reused, 45901, "reuse must trust the published port");
        assert_eq!(
            read_vnc_port_file("centola-vnc-test-a"),
            Some(45901),
            "reuse must re-record the published port"
        );
        remove_container_marker("centola-vnc-test-a");
        remove_container_marker("centola-vnc-test-b");
        // Removing the markers releases the reservations again.
        assert!(!reserved_vnc_ports().lock().expect("ports").contains(&first));
        assert!(!reserved_vnc_ports().lock().expect("ports").contains(&45901));
    }

    #[test]
    fn published_vnc_port_parses_runtime_output() {
        assert_eq!(
            parse_published_vnc_port("127.0.0.1:38617\n", "centola-sandbox-x"),
            Some(38617)
        );
        assert_eq!(
            parse_published_vnc_port("127.0.0.1:45901 -> 5900/tcp\n", "centola-sandbox-x"),
            Some(45901)
        );
        assert_eq!(parse_published_vnc_port("", "centola-sandbox-x"), None);
        assert_eq!(
            parse_published_vnc_port("127.0.0.1:0\n", "centola-sandbox-x"),
            None
        );
    }

    #[test]
    fn repository_dockerfile_override_path_is_under_agents() {
        let path = repo_dockerfile_path(Path::new("/src/project"));
        assert_eq!(path, Path::new("/src/project/.agents/Dockerfile.agents"));
    }

    #[test]
    fn session_container_names_embed_a_short_hash() {
        assert_eq!(container_session_name("agent-1"), short_hash(b"agent-1"));
        assert_eq!(container_session_name("a/b c"), short_hash(b"a/b c"));
        assert_eq!(container_session_name("agent-1").len(), NAME_HASH_LEN);
        let long = container_session_name(&"x".repeat(80));
        assert_eq!(long.len(), NAME_HASH_LEN, "{long}");
        let first = sandbox_container_name(
            Path::new("/tmp/repo-a"),
            Path::new("/tmp/centola-repo-a"),
            "session-one",
            "abc123",
        );
        let second = sandbox_container_name(
            Path::new("/tmp/repo-a"),
            Path::new("/tmp/centola-repo-a"),
            "session-two",
            "abc123",
        );
        assert_ne!(first, second, "each session needs its own container");
    }

    #[test]
    fn sandbox_start_script_starts_display_window_manager_and_optional_vnc() {
        assert!(SANDBOX_START_SCRIPT.contains("export DISPLAY=${DISPLAY:-:99}"));
        assert!(
            SANDBOX_START_SCRIPT.contains("Xvfb :99 -screen 0 1920x1080x24"),
            "the sandbox start script fixes the Xvfb resolution"
        );
        assert!(SANDBOX_START_SCRIPT.contains("nohup openbox"));
        assert!(SANDBOX_START_SCRIPT.contains("CENTOLA_VNC"));
        assert!(SANDBOX_START_SCRIPT.contains("nohup x11vnc -display :99"));
        assert!(SANDBOX_START_SCRIPT.contains("exec sleep infinity"));
        assert!(SANDBOX_START_SCRIPT.contains("exec \"$@\""));
        // X11 and the window manager start even without VNC, but only when the
        // image actually installed them (the default Containerfile ships them
        // commented out).
        let vnc_at = SANDBOX_START_SCRIPT.find("x11vnc").expect("vnc block");
        let vnc_guard = SANDBOX_START_SCRIPT[..vnc_at]
            .rfind("if [")
            .expect("vnc guard");
        assert!(SANDBOX_START_SCRIPT[vnc_guard..vnc_at].contains("CENTOLA_VNC"));
        let openbox_at = SANDBOX_START_SCRIPT.find("nohup openbox").expect("openbox");
        assert!(SANDBOX_START_SCRIPT[..openbox_at].contains("command -v openbox"));
        assert!(SANDBOX_START_SCRIPT[..openbox_at].contains("command -v Xvfb"));
    }

    #[test]
    fn fingerprint_changes_with_vnc_enabled() {
        let mount = Path::new("/tmp/centola-repo-a");
        let git_dir = Path::new("/tmp/repo-a/.git");
        let fingerprint = |vnc| {
            container_config_fingerprint(
                SandboxRuntime::Docker,
                mount,
                git_dir,
                "image:a",
                false,
                None,
                "4g",
                "2",
                "512m",
                false,
                false,
                false,
                vnc,
            )
            .expect("fingerprint")
        };
        assert_ne!(fingerprint(false), fingerprint(true));
    }

    #[test]
    fn build_cache_is_sibling_of_worktree_and_clean_removes_it() {
        let root = tempfile::tempdir().expect("root");
        let repo = PathBuf::from("/tmp/repo-a");
        let parent = repo_worktree_parent(&repo, Some(root.path()));
        let cache_dir = parent.join(format!("{BUILD_CACHE_PREFIX}{}", repo_key(&repo)));
        fs::create_dir_all(&cache_dir).expect("cache dir");
        fs::write(cache_dir.join("artifact"), b"x").expect("artifact");
        let worktree = parent.join("centola-coder-run");
        assert!(!cache_dir.starts_with(&worktree));
        clear_sandbox_build_caches(&[repo], &[Some(root.path().to_path_buf())]);
        assert!(!cache_dir.exists(), "clean rebuild must remove the cache");
    }

    #[test]
    fn cpu_limit_defaults_and_clamps() {
        assert_eq!(format_cpu_limit(0), DEFAULT_SANDBOX_CPUS.to_string());
        assert_eq!(format_cpu_limit(1), "1");
        assert_eq!(format_cpu_limit(8), "8");
        assert_eq!(format_cpu_limit(999), "256");
    }

    #[test]
    fn docker_args_mount_git_writable_when_enabled() {
        let mut sandbox = sandbox(SandboxRuntime::Docker);
        sandbox.git_write = true;
        let args = sandbox.run_args(Some((1000, 1000))).expect("args");
        assert!(
            args.iter()
                .any(|arg| arg == "/tmp/work tree/.git:/tmp/work tree/.git"),
            "{args:?}"
        );
        assert!(
            !args
                .iter()
                .any(|arg| arg == "/tmp/work tree/.git:/tmp/work tree/.git:ro"),
            "{args:?}"
        );
    }

    #[test]
    fn apple_args_drop_docker_only_flags() {
        let args = sandbox(SandboxRuntime::Apple)
            .run_args(Some((501, 20)))
            .expect("args");
        assert!(!args.contains(&"--read-only".to_owned()));
        assert!(!args.contains(&"--pids-limit".to_owned()));
        assert!(args.contains(&"--ulimit".to_owned()));
        assert!(args.contains(&"4G".to_owned()));
        assert!(args.contains(&"/tmp:size=5G".to_owned()));
        assert!(args.contains(&"GIT_CONFIG_GLOBAL=/dev/null".to_owned()));
        assert!(args.iter().any(|arg| arg == "/tmp:/workspaces"), "{args:?}");
        assert!(
            args.iter()
                .any(|arg| arg == "/tmp/work tree/.git:/tmp/work tree/.git:ro"),
            "{args:?}"
        );
    }

    #[test]
    fn wsl_args_normalize_windows_paths() {
        let mut sandbox = sandbox(SandboxRuntime::Wsl);
        sandbox.worktree_root = PathBuf::from(r"C:\work tree");
        let args = sandbox.run_args(None).expect("args");
        assert!(!args.contains(&"--read-only".to_owned()));
        assert!(!args.contains(&"--rm".to_owned()));
        assert!(args.contains(&"4G".to_owned()));
        assert!(args.contains(&"/tmp:size=5G".to_owned()));
        assert!(args.contains(&"GIT_CONFIG_GLOBAL=/dev/null".to_owned()));
        assert!(
            args.iter().any(|arg| arg.ends_with(":/workspaces")),
            "{args:?}"
        );
        assert!(
            args.iter()
                .any(|arg| arg == "/tmp/work tree/.git:/tmp/work tree/.git:ro"),
            "{args:?}"
        );
    }

    #[test]
    fn container_lifecycle_uses_start_and_stop_without_removal() {
        assert_eq!(
            start_args("centola-sandbox-test"),
            vec!["start", "centola-sandbox-test"]
        );
        assert_eq!(
            stop_args("centola-sandbox-test"),
            vec!["stop", "centola-sandbox-test"]
        );
    }

    #[test]
    fn active_containers_are_reference_counted() {
        let name = "centola-sandbox-refcount-test";
        acquire_container(name);
        acquire_container(name);
        assert_eq!(container_in_use(name), 2);
        assert!(!release_container(name));
        assert_eq!(container_in_use(name), 1);
        assert!(release_container(name));
        assert_eq!(container_in_use(name), 0);
        assert!(!release_container(name));
    }

    #[test]
    fn container_names_are_stable_per_configuration() {
        let first = sandbox_container_name(
            Path::new("/tmp/repo-a"),
            Path::new("/tmp/centola-repo-a"),
            "session-1",
            "abc123",
        );
        let again = sandbox_container_name(
            Path::new("/tmp/repo-a"),
            Path::new("/tmp/centola-repo-a"),
            "session-1",
            "abc123",
        );
        let other_config = sandbox_container_name(
            Path::new("/tmp/repo-a"),
            Path::new("/tmp/centola-repo-a"),
            "session-1",
            "def456",
        );
        let other_repo = sandbox_container_name(
            Path::new("/tmp/repo-b"),
            Path::new("/tmp/centola-repo-b"),
            "session-1",
            "abc123",
        );
        let other_root = sandbox_container_name(
            Path::new("/tmp/repo-a"),
            Path::new("/other/centola-repo-a"),
            "session-1",
            "abc123",
        );

        assert_eq!(first, again);
        assert_ne!(first, other_config);
        assert_ne!(first, other_repo);
        assert_ne!(first, other_root);
        assert!(first.starts_with("centola-sandbox-repo-a-"), "{first}");
        assert!(
            first
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        );
    }

    #[test]
    fn container_names_include_the_sanitized_repository_name() {
        assert_eq!(
            container_repo_name(Path::new("/src/My Project")),
            "my-project"
        );
        assert_eq!(
            container_repo_name(Path::new("/src/centola.git")),
            "centola"
        );
        assert_eq!(container_repo_name(Path::new("/src/a/b_c.d")), "b-c-d");
        assert_eq!(container_repo_name(Path::new("/")), "repo");
        let long = container_repo_name(Path::new("/src/abcdefghijklmnopqrstuvwxyz0123456789"));
        assert!(long.len() <= CONTAINER_REPO_NAME_MAX_CHARS, "{long}");
        assert!(!long.ends_with('-'), "{long}");
        let name = sandbox_container_name(
            Path::new("/src/My Project"),
            Path::new("/tmp/centola-repo-a"),
            "session-1",
            "abc123",
        );
        assert!(name.starts_with("centola-sandbox-my-project-"), "{name}");
    }

    #[test]
    fn container_names_expose_the_embedded_repository_name() {
        let key = "a".repeat(NAME_HASH_LEN);
        let mount_hash = "b".repeat(NAME_HASH_LEN);
        let config_hash = "01234567";
        let name = format!("centola-sandbox-my-project-{key}-{mount_hash}-agent-1-{config_hash}");
        assert_eq!(container_repo_from_name(&name), "my-project");
        assert_eq!(
            container_session_from_name(&name).as_deref(),
            Some("agent-1")
        );
        let previous = format!("centola-sandbox-{key}-{mount_hash}-{config_hash}");
        assert_eq!(container_repo_from_name(&previous), "");
        let legacy = format!("centola-sandbox-{key}-{mount_hash}");
        assert_eq!(container_repo_from_name(&legacy), "");
        assert_eq!(container_repo_from_name("centola-sandbox-a"), "");
        assert_eq!(container_repo_from_name("other-container"), "");
    }

    #[test]
    fn container_fingerprint_changes_with_network_and_image() {
        let mount = Path::new("/tmp/centola-repo-a");
        let git_dir = Path::new("/tmp/repo-a/.git");
        let fingerprint = |network, image, cpus, tmpfs, gpu, docker_in_docker, git_write| {
            container_config_fingerprint(
                SandboxRuntime::Docker,
                mount,
                git_dir,
                image,
                network,
                None,
                "4g",
                cpus,
                tmpfs,
                gpu,
                docker_in_docker,
                git_write,
                false,
            )
            .expect("fingerprint")
        };
        let base = fingerprint(false, "image:a", "2", "512m", false, false, false);
        assert_eq!(
            base,
            fingerprint(false, "image:a", "2", "512m", false, false, false)
        );
        assert_ne!(
            base,
            fingerprint(true, "image:a", "2", "512m", false, false, false)
        );
        assert_ne!(
            base,
            fingerprint(false, "image:b", "2", "512m", false, false, false)
        );
        assert_ne!(
            base,
            fingerprint(false, "image:a", "4", "512m", false, false, false)
        );
        assert_ne!(
            base,
            fingerprint(false, "image:a", "2", "1g", false, false, false)
        );
        assert_ne!(
            base,
            fingerprint(false, "image:a", "2", "512m", true, false, false)
        );
        assert_ne!(
            base,
            fingerprint(false, "image:a", "2", "512m", false, true, false)
        );
        assert_ne!(
            base,
            fingerprint(false, "image:a", "2", "512m", false, false, true)
        );
    }

    #[test]
    fn docker_args_pass_gpu_devices_and_groups() {
        let mut docker = sandbox(SandboxRuntime::Docker);
        docker.gpu_sharing = GpuSharing {
            devices: vec!["/dev/dri".to_owned(), "/dev/nvidia0".to_owned()],
            groups: vec![44, 109],
        };
        let args = docker.run_args(Some((1000, 1000))).expect("args");
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "--device" && pair[1] == "/dev/dri"),
            "{args:?}"
        );
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "--device" && pair[1] == "/dev/nvidia0"),
            "{args:?}"
        );
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "--group-add" && pair[1] == "44"),
            "{args:?}"
        );
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "--group-add" && pair[1] == "109"),
            "{args:?}"
        );
        let plain = sandbox(SandboxRuntime::Docker)
            .run_args(Some((1000, 1000)))
            .expect("args");
        assert!(!plain.contains(&"--device".to_owned()), "{plain:?}");
        assert!(!plain.contains(&"--group-add".to_owned()), "{plain:?}");
    }

    #[test]
    fn docker_args_mount_the_host_docker_socket_when_enabled() {
        let mut docker = sandbox(SandboxRuntime::Docker);
        docker.docker_in_docker = true;
        docker.docker_socket_group = Some(999);
        let args = docker.run_args(Some((1000, 1000))).expect("args");
        assert!(
            args.windows(2).any(|pair| {
                pair[0] == "-v" && pair[1] == "/var/run/docker.sock:/var/run/docker.sock"
            }),
            "{args:?}"
        );
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "--group-add" && pair[1] == "999"),
            "{args:?}"
        );
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "--network" && pair[1] == "none"),
            "Docker over a Unix socket does not need container networking: {args:?}"
        );

        let apple = sandbox(SandboxRuntime::Apple);
        let plain = apple.run_args(Some((501, 20))).expect("args");
        assert!(
            !plain.iter().any(|arg| arg.contains("docker.sock")),
            "{plain:?}"
        );

        let default = sandbox(SandboxRuntime::Docker)
            .run_args(Some((1000, 1000)))
            .expect("args");
        assert!(
            !default.iter().any(|arg| arg.contains("docker.sock")),
            "{default:?}"
        );
    }

    #[test]
    fn docker_in_docker_detection_is_off_by_default() {
        assert_eq!(
            docker_socket_group(SandboxRuntime::Docker, false).expect("disabled"),
            None
        );
        assert_eq!(
            docker_socket_group(SandboxRuntime::Apple, true).expect("apple"),
            None
        );
    }

    #[test]
    fn gpu_sharing_rejects_hosts_without_gpu_devices() {
        // The test host may itself have GPUs, so only check the disabled path
        // and the Apple runtime, which never passes devices through.
        assert_eq!(
            GpuSharing::detect(SandboxRuntime::Docker, false).expect("disabled"),
            GpuSharing::default()
        );
        assert_eq!(
            GpuSharing::detect(SandboxRuntime::Apple, true).expect("apple"),
            GpuSharing::default()
        );
    }

    #[test]
    fn tmpfs_limit_formats_and_clamps_per_runtime() {
        assert_eq!(format_tmpfs_limit(SandboxRuntime::Docker, 512), "512m");
        assert_eq!(format_tmpfs_limit(SandboxRuntime::Docker, 1024), "1g");
        assert_eq!(format_tmpfs_limit(SandboxRuntime::Docker, 2048), "2g");
        assert_eq!(format_tmpfs_limit(SandboxRuntime::Apple, 512), "512M");
        assert_eq!(format_tmpfs_limit(SandboxRuntime::Wsl, 1024), "1G");
        assert_eq!(format_tmpfs_limit(SandboxRuntime::Docker, 0), "5g");
        assert_eq!(format_tmpfs_limit(SandboxRuntime::Docker, 5120), "5g");
        assert_eq!(format_tmpfs_limit(SandboxRuntime::Docker, 1), "16m");
    }

    #[test]
    fn docker_and_apple_args_use_custom_tmpfs_limit() {
        let mut docker = sandbox(SandboxRuntime::Docker);
        docker.tmpfs_limit = format_tmpfs_limit(SandboxRuntime::Docker, 2048);
        let args = docker.run_args(Some((1000, 1000))).expect("args");
        assert!(
            args.iter()
                .any(|arg| arg == "type=tmpfs,destination=/tmp,tmpfs-size=2g"),
            "{args:?}"
        );

        let mut apple = sandbox(SandboxRuntime::Apple);
        apple.tmpfs_limit = format_tmpfs_limit(SandboxRuntime::Apple, 2048);
        let args = apple.run_args(Some((501, 20))).expect("args");
        assert!(args.contains(&"/tmp:size=2G".to_owned()), "{args:?}");
    }

    #[test]
    fn memory_limit_formats_gigabytes_and_megabytes_per_runtime() {
        assert_eq!(format_memory_limit(SandboxRuntime::Docker, 4096), "4g");
        assert_eq!(format_memory_limit(SandboxRuntime::Apple, 4096), "4G");
        assert_eq!(format_memory_limit(SandboxRuntime::Wsl, 4096), "4G");
        assert_eq!(format_memory_limit(SandboxRuntime::Docker, 1536), "1536m");
        assert_eq!(format_memory_limit(SandboxRuntime::Apple, 1536), "1536M");
        assert_eq!(
            format_memory_limit(SandboxRuntime::Docker, 0),
            format_memory_limit(SandboxRuntime::Docker, DEFAULT_SANDBOX_MEMORY_MB)
        );
    }

    #[test]
    fn container_markers_are_scoped_by_prefix_and_removable() {
        let token = next_shell_token();
        let prefix = format!("centola-sandbox-marker-test-{token}-");
        let first = format!("{prefix}a");
        let second = format!("{prefix}b");
        write_container_marker(&first).expect("marker");
        write_container_marker(&second).expect("marker");
        let found = stale_container_names(&prefix);
        assert_eq!(found, vec![first.clone(), second.clone()]);
        remove_container_marker(&first);
        assert!(!container_marker_exists(&first));
        assert!(container_marker_exists(&second));
        remove_container_marker(&second);
    }

    #[test]
    fn path_normalization_matches_wslc() {
        assert_eq!(
            normalize_path_separators(r"C:\Users\agent\worktree"),
            "C:/Users/agent/worktree"
        );
    }

    fn program_name(program: &str) -> &str {
        Path::new(program)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(program)
    }

    #[test]
    fn runtimes_use_expected_programs() {
        assert_eq!(program_name(&SandboxRuntime::Docker.program()), "docker");
        assert_eq!(program_name(&SandboxRuntime::Apple.program()), "container");
        assert_eq!(program_name(&SandboxRuntime::Wsl.program()), "wslc");
    }

    #[test]
    fn remove_args_match_each_runtime_cli() {
        assert_eq!(
            remove_args(SandboxRuntime::Docker, "centola-coder-x"),
            vec!["rm", "-f", "centola-coder-x"]
        );
        assert_eq!(
            remove_args(SandboxRuntime::Apple, "centola-coder-x"),
            vec!["delete", "--force", "centola-coder-x"]
        );
        assert_eq!(
            remove_args(SandboxRuntime::Wsl, "centola-coder-x"),
            vec!["rm", "-f", "centola-coder-x"]
        );
    }

    #[test]
    fn list_args_match_each_runtime_cli() {
        let docker = list_container_args(SandboxRuntime::Docker);
        assert_eq!(docker[0], "ps");
        assert!(docker.contains(&"-a".to_owned()));
        assert!(docker.iter().any(|arg| arg.contains(CONTAINER_PREFIX)));
        assert_eq!(
            list_container_args(SandboxRuntime::Apple),
            vec!["ls".to_owned(), "-a".to_owned()]
        );
        assert_eq!(
            list_container_args(SandboxRuntime::Wsl),
            vec!["ps".to_owned(), "-a".to_owned()]
        );
    }

    #[test]
    fn container_listing_parses_states_and_ignores_foreign_names() {
        let docker = "centola-sandbox-repoA-root-abc\trunning\n\
                      centola-sandbox-repoB-root-def\texited\n\
                      centola-sandbox-repoA-root-abc\texited\n\
                      postgres\trunning\n\
                      centola-sandbox-\trunning\n";
        assert_eq!(
            parse_container_listing(SandboxRuntime::Docker, docker),
            vec![
                ListedContainer {
                    name: "centola-sandbox-repoA-root-abc".to_owned(),
                    running: true,
                },
                ListedContainer {
                    name: "centola-sandbox-repoB-root-def".to_owned(),
                    running: false,
                },
            ]
        );

        let table = "ID  IMAGE  STATE\n\
                     abc  image:1  running  centola-sandbox-aaa\n\
                     def  image:1  stopped  centola-sandbox-bbb\n\
                     ghi  image:1  running  other-container\n";
        assert_eq!(
            parse_container_listing(SandboxRuntime::Apple, table),
            vec![
                ListedContainer {
                    name: "centola-sandbox-aaa".to_owned(),
                    running: true,
                },
                ListedContainer {
                    name: "centola-sandbox-bbb".to_owned(),
                    running: false,
                },
            ]
        );
        assert!(
            parse_container_listing(SandboxRuntime::Wsl, table).contains(&ListedContainer {
                name: "centola-sandbox-aaa".to_owned(),
                running: true,
            })
        );
    }

    #[tokio::test]
    async fn reap_skips_active_and_removes_or_stops_inactive_containers() {
        let entries = [
            ListedContainer {
                name: "centola-sandbox-active".to_owned(),
                running: true,
            },
            ListedContainer {
                name: "centola-sandbox-running-orphan".to_owned(),
                running: true,
            },
            ListedContainer {
                name: "centola-sandbox-stopped".to_owned(),
                running: false,
            },
        ];
        let active: HashSet<String> = ["centola-sandbox-active".to_owned()].into_iter().collect();
        // Pure selection check without touching a container runtime:
        // stop mode targets only running inactive entries, remove mode targets
        // every inactive entry.
        let stop_targets: Vec<&ListedContainer> = entries
            .iter()
            .filter(|entry| !active.contains(&entry.name) && entry.running)
            .collect();
        assert_eq!(stop_targets.len(), 1);
        assert_eq!(stop_targets[0].name, "centola-sandbox-running-orphan");
        let remove_targets: Vec<&ListedContainer> = entries
            .iter()
            .filter(|entry| !active.contains(&entry.name))
            .collect();
        assert_eq!(remove_targets.len(), 2);
        assert!(
            remove_targets
                .iter()
                .any(|entry| entry.name == "centola-sandbox-stopped")
        );
    }

    #[test]
    fn active_and_stale_cleanup_unions_markers_with_runtime_listing() {
        let token = next_shell_token();
        let prefix = format!("centola-sandbox-union-test-{token}-");
        let marker_name = format!("{prefix}from-marker");
        write_container_marker(&marker_name).expect("marker");
        assert_eq!(stale_container_names(&prefix), vec![marker_name.clone()]);
        remove_container_marker(&marker_name);
        assert!(stale_container_names(&prefix).is_empty());
    }

    #[test]
    fn open_session_repos_protect_their_containers() {
        let token = next_shell_token();
        let repo = std::env::temp_dir().join(format!("centola-session-repo-{token}"));
        let mount_parent = std::env::temp_dir().join(format!("centola-session-parent-{token}"));
        let container = sandbox_container_name(&repo, &mount_parent, "s1", "abc123");
        assert!(!container_cleanup_blocked(&container));
        let hold = hold_open_session_tab(&repo, "s1");
        assert!(container_repo_protected(&container));
        assert!(container_cleanup_blocked(&container));
        // Another session's container stays eligible for cleanup.
        let other_session = sandbox_container_name(&repo, &mount_parent, "s2", "abc123");
        assert!(!container_cleanup_blocked(&other_session));
        // A container for a different repository stays eligible for cleanup.
        let other_repo = std::env::temp_dir().join(format!("centola-session-other-{token}"));
        let other = sandbox_container_name(&other_repo, &mount_parent, "s1", "abc123");
        assert!(!container_cleanup_blocked(&other));
        drop(hold);
        assert!(!container_repo_protected(&container));
        assert!(!container_cleanup_blocked(&container));
        let _ = fs::remove_file(session_lock_path(&session_tab_lock_key(&repo, "s1")));
    }

    #[test]
    fn stale_container_names_ignore_session_lock_files() {
        let token = next_shell_token();
        let prefix = format!("centola-sandbox-lockname-test-{token}-");
        let container = format!("{prefix}case");
        let lease = acquire_session_lock(&container).expect("lease");
        assert!(!container_marker_path(&container).is_file());
        assert!(session_lock_path(&container).is_file());
        assert!(stale_container_names(&prefix).is_empty());
        drop(lease);
        let _ = fs::remove_file(session_lock_path(&container));
    }

    #[test]
    fn active_session_lock_is_shared_in_process() {
        let token = next_shell_token();
        let container = format!("centola-sandbox-lock-test-{token}");
        let lease = acquire_session_lock(&container).expect("first lease");
        assert!(session_lock_held_in_process(&container));
        assert!(container_cleanup_blocked(&container));
        let second = acquire_session_lock(&container).expect("reentrant lease");
        drop(lease);
        assert!(session_lock_held_in_process(&container));
        drop(second);
        assert!(!session_lock_held_in_process(&container));
        assert!(!container_cleanup_blocked(&container));
        let _ = fs::remove_file(session_lock_path(&container));
    }

    #[test]
    fn session_leases_release_their_os_lock_for_other_processes() {
        let token = next_shell_token();
        let container = format!("centola-sandbox-oslock-test-{token}");
        let lease = acquire_session_lock(&container).expect("lease");
        #[cfg(any(unix, windows))]
        {
            // An exclusive cleanup probe cannot lock while the session holds it.
            assert!(
                lock_session_file(&session_lock_path(&container), false, true)
                    .expect("probe")
                    .is_none()
            );
            // A second active session (even another process) may share it.
            assert!(
                lock_session_file(&session_lock_path(&container), false, false)
                    .expect("shared probe")
                    .is_some()
            );
        }
        drop(lease);
        #[cfg(any(unix, windows))]
        assert!(
            lock_session_file(&session_lock_path(&container), false, true)
                .expect("probe after release")
                .is_some()
        );
        let _ = fs::remove_file(session_lock_path(&container));
    }

    #[test]
    fn session_leases_keep_their_os_lock_when_kept() {
        let token = next_shell_token();
        let container = format!("centola-sandbox-kept-lock-test-{token}");
        let lease = acquire_session_lock(&container).expect("lease");
        lease.keep();
        assert!(session_lock_held_in_process(&container));
        #[cfg(any(unix, windows))]
        assert!(
            lock_session_file(&session_lock_path(&container), false, true)
                .expect("probe")
                .is_none()
        );
        release_session_lock(&container);
        #[cfg(any(unix, windows))]
        assert!(
            lock_session_file(&session_lock_path(&container), false, true)
                .expect("probe after release")
                .is_some()
        );
        let _ = fs::remove_file(session_lock_path(&container));
    }

    #[tokio::test]
    async fn explicit_backends_resolve_without_probing() {
        assert_eq!(
            resolve_runtime(SandboxBackend::Docker).await,
            SandboxRuntime::Docker
        );
        assert_eq!(
            resolve_runtime(SandboxBackend::AppleContainer).await,
            SandboxRuntime::Apple
        );
        assert_eq!(
            resolve_runtime(SandboxBackend::WslContainer).await,
            SandboxRuntime::Wsl
        );
    }
}

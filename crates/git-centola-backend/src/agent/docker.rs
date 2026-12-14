use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::agent::tools::truncate_head_tail;
use crate::agent::workspace::validate_run_id;
use crate::error::BackendError;
use crate::exec::{GitOutput, run_docker};

const CONTAINER_PREFIX: &str = "centola-coder-";
const MEMORY_LIMIT: &str = "2g";
const CPU_LIMIT: &str = "2";
const PIDS_LIMIT: &str = "512";
const TMPFS_SIZE: &str = "512m";
const BACKSTOP_SLACK_MS: u64 = 5_000;
const BUILT_IMAGE_PREFIX: &str = "centola-coder-build";
const BUILT_IMAGE_HASH_BYTES: usize = 16;

/// Resolve the image a coder sandbox should run. A non-empty Dockerfile is
/// built with an empty context and tagged by its content hash; an empty
/// Dockerfile means the configured image is used as-is.
pub async fn resolve_image(dockerfile: &str, image: &str) -> Result<String, BackendError> {
    if dockerfile.trim().is_empty() {
        return Ok(image.to_owned());
    }

    let tag = format!("{BUILT_IMAGE_PREFIX}:{}", dockerfile_tag(dockerfile));
    let dir = tempfile::tempdir().map_err(|error| {
        BackendError::InvalidInput(format!(
            "cannot create a Dockerfile build directory: {error}"
        ))
    })?;
    let dockerfile_path = dir.path().join("Dockerfile");
    let context = dir.path().join("context");
    std::fs::create_dir(&context)?;
    std::fs::write(&dockerfile_path, dockerfile)?;

    let args = vec![
        "build".to_owned(),
        "--file".to_owned(),
        path_arg(&dockerfile_path)?,
        "--tag".to_owned(),
        tag.clone(),
        path_arg(&context)?,
    ];
    let cancel = CancellationToken::new();
    let output = run_docker(&args, &cancel).await?;
    if !output.status.success() {
        return Err(BackendError::Upstream(format!(
            "failed to build the coder image from the Dockerfile: {}",
            first_line(&output)
        )));
    }
    Ok(tag)
}

fn dockerfile_tag(dockerfile: &str) -> String {
    let digest = Sha256::digest(dockerfile.as_bytes());
    digest
        .iter()
        .take(BUILT_IMAGE_HASH_BYTES)
        .map(|byte| format!("{byte:02x}"))
        .collect()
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

/// The only place allowed to spawn containers. A sandbox is one long-lived
/// container (`sleep infinity`) with the scratch worktree mounted at
/// `/workspace`; each bash call is a separate `docker exec`.
#[derive(Debug)]
pub struct DockerSandbox {
    pub container: String,
    pub worktree_root: PathBuf,
    pub git_dir: PathBuf,
    pub mount_git: bool,
    pub image: String,
    pub network_allowed: bool,
    dead: AtomicBool,
}

impl DockerSandbox {
    pub async fn start(
        run_id: &str,
        worktree_root: &Path,
        git_dir: &Path,
        image: &str,
        mount_git: bool,
        network_allowed: bool,
    ) -> Result<Self, BackendError> {
        validate_run_id(run_id)?;
        if image.trim().is_empty() {
            return Err(BackendError::InvalidInput(
                "the docker image is empty".to_owned(),
            ));
        }
        if !worktree_root.is_dir() {
            return Err(BackendError::InvalidInput(format!(
                "worktree root is not a directory: {}",
                worktree_root.display()
            )));
        }
        if mount_git && !git_dir.exists() {
            return Err(BackendError::InvalidInput(format!(
                "git dir is missing: {}",
                git_dir.display()
            )));
        }

        let (uid, gid) = uid_gid()?;
        let sandbox = Self {
            container: format!("{CONTAINER_PREFIX}{run_id}"),
            worktree_root: worktree_root.to_path_buf(),
            git_dir: git_dir.to_path_buf(),
            mount_git,
            image: image.to_owned(),
            network_allowed,
            dead: AtomicBool::new(false),
        };

        let cancel = CancellationToken::new();
        let _ = run_docker(
            &["rm".to_owned(), "-f".to_owned(), sandbox.container.clone()],
            &cancel,
        )
        .await;
        let args = sandbox.run_args(uid, gid)?;
        run_docker(&args, &cancel).await?.ensure_success()?;

        if let Err(error) = sandbox.preflight().await {
            sandbox.kill();
            return Err(error);
        }
        Ok(sandbox)
    }

    /// Run one command inside the container. A timeout is a normal tool
    /// result, not an error; only the backstop stops the whole sandbox.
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
        let args = vec![
            "exec".to_owned(),
            "-w".to_owned(),
            "/workspace".to_owned(),
            "-e".to_owned(),
            "GIT_OPTIONAL_LOCKS=0".to_owned(),
            self.container.clone(),
            "timeout".to_owned(),
            "-s".to_owned(),
            "KILL".to_owned(),
            seconds.to_string(),
            "bash".to_owned(),
            "-lc".to_owned(),
            command.to_owned(),
        ];

        let cancel = CancellationToken::new();
        let backstop = Duration::from_millis(exec_timeout_ms.saturating_add(BACKSTOP_SLACK_MS));
        let output = match tokio::time::timeout(backstop, run_docker(&args, &cancel)).await {
            Ok(Ok(output)) => output,
            Ok(Err(error)) => return Err(error),
            Err(_) => {
                self.kill();
                return Ok(ExecOutput::timeout(seconds, true));
            }
        };

        let code = output.status.code();
        let timed_out = matches!(code, Some(124 | 137));
        Ok(ExecOutput {
            stdout: truncate_head_tail(&output.stdout, clamp),
            stderr: truncate_head_tail(&output.stderr, clamp),
            code,
            timed_out,
            stopped: false,
            timeout_seconds: timed_out.then_some(seconds),
        })
    }

    /// Remove the container. Best-effort and idempotent.
    pub fn stop(self) {
        self.kill();
    }

    fn kill(&self) {
        self.dead.store(true, Ordering::Relaxed);
        let _ = Command::new("docker")
            .args(["rm", "-f", &self.container])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    fn run_args(&self, uid: u32, gid: u32) -> Result<Vec<String>, BackendError> {
        let worktree = path_arg(&self.worktree_root)?;
        let mut args: Vec<String> = vec![
            "run".to_owned(),
            "--rm".to_owned(),
            "-d".to_owned(),
            "--name".to_owned(),
            self.container.clone(),
            "--user".to_owned(),
            format!("{uid}:{gid}"),
            "-e".to_owned(),
            "HOME=/tmp".to_owned(),
            "-e".to_owned(),
            "GIT_OPTIONAL_LOCKS=0".to_owned(),
        ];
        if !self.network_allowed {
            args.extend(["--network".to_owned(), "none".to_owned()]);
        }
        args.extend([
            "--read-only".to_owned(),
            "--memory".to_owned(),
            MEMORY_LIMIT.to_owned(),
            "--cpus".to_owned(),
            CPU_LIMIT.to_owned(),
            "--pids-limit".to_owned(),
            PIDS_LIMIT.to_owned(),
            "-v".to_owned(),
            format!("{worktree}:/workspace"),
        ]);
        if self.mount_git {
            let git_dir = path_arg(&self.git_dir)?;
            args.extend([
                "-e".to_owned(),
                "GIT_CONFIG_GLOBAL=/dev/null".to_owned(),
                "-e".to_owned(),
                "GIT_CONFIG_NOSYSTEM=1".to_owned(),
                "-v".to_owned(),
                format!("{git_dir}:{git_dir}:ro"),
            ]);
        }
        args.extend([
            "--mount".to_owned(),
            format!("type=tmpfs,destination=/tmp,tmpfs-size={TMPFS_SIZE}"),
            "--workdir".to_owned(),
            "/workspace".to_owned(),
            self.image.clone(),
            "sleep".to_owned(),
            "infinity".to_owned(),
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
        let output = run_docker(&args, &cancel).await?;
        if !output.status.success() {
            return Err(BackendError::Upstream(format!(
                "image {} cannot run bash/timeout: {}",
                self.image,
                first_line(&output)
            )));
        }

        if self.mount_git {
            let args = vec![
                "exec".to_owned(),
                self.container.clone(),
                "git".to_owned(),
                "--version".to_owned(),
            ];
            let output = run_docker(&args, &cancel).await?;
            if !output.status.success() {
                return Err(BackendError::Upstream(format!(
                    "image {} lacks git but mount_git is enabled: {}",
                    self.image,
                    first_line(&output)
                )));
            }
        }
        Ok(())
    }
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

fn path_arg(path: &Path) -> Result<String, BackendError> {
    path.to_str().map(ToOwned::to_owned).ok_or_else(|| {
        BackendError::InvalidInput(format!("path is not valid UTF-8: {}", path.display()))
    })
}

#[cfg(unix)]
fn uid_gid() -> Result<(u32, u32), BackendError> {
    // SAFETY: getuid/getgid have no preconditions and cannot fail.
    unsafe { Ok((libc::getuid(), libc::getgid())) }
}

#[cfg(not(unix))]
fn uid_gid() -> Result<(u32, u32), BackendError> {
    Err(BackendError::InvalidInput(
        "the docker sandbox needs a Unix host (uid/gid mapping)".to_owned(),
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
        let sandbox =
            DockerSandbox::start("echo-ok", root.path(), root.path(), &image(), false, false)
                .await
                .expect("sandbox");
        let output = sandbox.exec("echo hi", 5_000, 1_000).await.expect("exec");
        sandbox.stop();
        assert!(output.success(), "{}", output.render());
        assert!(output.stdout.contains("hi"));
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_write_workspace_and_tmp() {
        let root = temp_root("centola-docker-write-");
        let sandbox = DockerSandbox::start(
            "write-files",
            root.path(),
            root.path(),
            &image(),
            false,
            false,
        )
        .await
        .expect("sandbox");

        let output = sandbox
            .exec("echo x > /workspace/probe.txt", 5_000, 1_000)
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

        sandbox.stop();
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_isolation() {
        let root = temp_root("centola-docker-isolation-");
        let outside = temp_root("centola-docker-outside-");
        fs::write(outside.path().join("sentinel.txt"), "secret").expect("sentinel");
        let sentinel = outside.path().join("sentinel.txt");

        let sandbox = DockerSandbox::start(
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
            .exec("touch /etc/passwd", 5_000, 1_000)
            .await
            .expect("rootfs write");
        assert!(!output.success(), "rootfs must be read-only");

        let output = sandbox
            .exec("cat /etc/passwd", 5_000, 1_000)
            .await
            .expect("rootfs read");
        assert!(output.success(), "{}", output.render());

        sandbox.stop();
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_git_unmounted() {
        let root = temp_root("centola-docker-nogit-");
        let sandbox = DockerSandbox::start(
            "git-unmounted",
            root.path(),
            root.path(),
            &image(),
            false,
            false,
        )
        .await
        .expect("sandbox");
        let output = sandbox
            .exec("git -C /workspace status", 5_000, 1_000)
            .await
            .expect("git status");
        sandbox.stop();
        assert!(!output.success(), "git must be unavailable by default");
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

        let sandbox = DockerSandbox::start(
            "git-readonly",
            &worktree.root,
            &git_dir,
            &image,
            true,
            false,
        )
        .await
        .expect("sandbox");

        let status = sandbox
            .exec("git -C /workspace status", 5_000, 1_000)
            .await
            .expect("git status");
        assert!(status.success(), "{}", status.render());

        let commit = sandbox
            .exec(
                "git -C /workspace -c user.name=a -c user.email=a@b commit --allow-empty -m x",
                5_000,
                1_000,
            )
            .await
            .expect("git commit");
        sandbox.stop();
        worktree.discard().await.expect("discard");
        assert!(!commit.success(), "the .git mount must be read-only");
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_network_off() {
        let root = temp_root("centola-docker-net-");
        let sandbox = DockerSandbox::start(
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
        sandbox.stop();
        assert!(!output.success(), "network must be off by default");
    }

    #[tokio::test]
    #[ignore = "requires docker"]
    async fn docker_timeout_keeps_container() {
        let root = temp_root("centola-docker-timeout-");
        let sandbox =
            DockerSandbox::start("timeout", root.path(), root.path(), &image(), false, false)
                .await
                .expect("sandbox");

        let output = sandbox.exec("sleep 10", 500, 1_000).await.expect("timeout");
        assert!(output.timed_out, "{}", output.render());
        assert!(!output.stopped);

        let output = sandbox.exec("echo ok", 5_000, 1_000).await.expect("echo");
        sandbox.stop();
        assert!(output.success(), "{}", output.render());
        assert!(output.stdout.contains("ok"));
    }

    #[test]
    fn dockerfile_tag_is_stable_and_content_addressed() {
        let tag = dockerfile_tag("FROM debian:stable-slim\n");
        assert_eq!(tag.len(), BUILT_IMAGE_HASH_BYTES * 2);
        assert_eq!(tag, dockerfile_tag("FROM debian:stable-slim\n"));
        assert_ne!(tag, dockerfile_tag("FROM debian:stable-slim\nRUN true\n"));
    }

    #[tokio::test]
    async fn empty_dockerfile_uses_the_configured_image() {
        let image = resolve_image("  \n", "debian:stable-slim")
            .await
            .expect("image");
        assert_eq!(image, "debian:stable-slim");
    }
}

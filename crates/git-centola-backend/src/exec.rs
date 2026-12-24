use crate::LockExt;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command as TokioCommand;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use git_centola_types::GitError;

use crate::error::BackendError;

#[derive(Debug, Clone)]
pub struct GitOutput {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

impl GitOutput {
    pub fn ensure_success(self) -> Result<Self, BackendError> {
        if self.status.success() {
            return Ok(self);
        }

        let message = self
            .stderr
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("git command failed")
            .trim()
            .to_owned();
        let code = self.status.code().unwrap_or(-1);
        Err(GitError::new(code, message, self.stderr).into())
    }
}

pub async fn run_git(
    cwd: impl AsRef<Path>,
    args: &[String],
    cancel: &CancellationToken,
) -> Result<GitOutput, BackendError> {
    run_program("git", args, cwd.as_ref(), cancel).await
}

pub async fn run_git_with_env(
    cwd: impl AsRef<Path>,
    args: &[String],
    envs: &[(&str, &str)],
    cancel: &CancellationToken,
) -> Result<GitOutput, BackendError> {
    run_program_with_env("git", args, cwd.as_ref(), envs, cancel).await
}

pub async fn run_git_checked(
    cwd: impl AsRef<Path>,
    args: &[String],
    cancel: &CancellationToken,
) -> Result<GitOutput, BackendError> {
    run_git(cwd, args, cancel).await?.ensure_success()
}

pub async fn run_program(
    program: &str,
    args: &[String],
    cwd: &Path,
    cancel: &CancellationToken,
) -> Result<GitOutput, BackendError> {
    run_program_with_env(program, args, cwd, &[], cancel).await
}

pub type LineSink = Arc<dyn Fn(&str) + Send + Sync>;

pub async fn run_program_streaming(
    program: &str,
    args: &[String],
    cwd: &Path,
    cancel: &CancellationToken,
    on_line: LineSink,
) -> Result<GitOutput, BackendError> {
    run_program_inner(program, args, cwd, &[], cancel, Some(on_line)).await
}

pub async fn run_program_with_env(
    program: &str,
    args: &[String],
    cwd: &Path,
    envs: &[(&str, &str)],
    cancel: &CancellationToken,
) -> Result<GitOutput, BackendError> {
    run_program_inner(program, args, cwd, envs, cancel, None).await
}

async fn run_program_inner(
    program: &str,
    args: &[String],
    cwd: &Path,
    envs: &[(&str, &str)],
    cancel: &CancellationToken,
    on_line: Option<LineSink>,
) -> Result<GitOutput, BackendError> {
    if cancel.is_cancelled() {
        return Err(BackendError::Cancelled);
    }

    let mut command = TokioCommand::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .kill_on_drop(true);
    for (key, value) in envs {
        command.env(key, value);
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let std_command = command.as_std_mut();
        unsafe {
            std_command.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }

    let mut child = command.spawn()?;
    let pid = child.id().unwrap_or_default();

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| std::io::Error::other("git stdout was not captured"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| std::io::Error::other("git stderr was not captured"))?;

    let (mut stdout_task, stdout_buffer) = spawn_reader(stdout, on_line.clone());
    let (mut stderr_task, stderr_buffer) = spawn_reader(stderr, on_line);

    let status = tokio::select! {
        status = child.wait() => status?,
        () = cancel.cancelled() => {
            kill_process_tree(pid);
            let _ = child.wait().await;
            stdout_task.abort();
            stderr_task.abort();
            return Err(BackendError::Cancelled);
        }
    };

    // A grandchild can inherit the pipes and keep them open after the direct
    // child exits. Bound the drain so a stuck reader cannot wedge the backend.
    let drain = async {
        let _ = tokio::join!(&mut stdout_task, &mut stderr_task);
    };
    if tokio::time::timeout(DRAIN_GRACE, drain).await.is_err() {
        stdout_task.abort();
        stderr_task.abort();
    }

    let stdout = take_buffer(&stdout_buffer);
    let stderr = take_buffer(&stderr_buffer);

    Ok(GitOutput {
        status,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

const MAX_CAPTURE_BYTES: usize = 64 * 1024 * 1024;
const MAX_STREAM_LINE_BYTES: usize = 64 * 1024;
#[cfg(not(test))]
const DRAIN_GRACE: Duration = Duration::from_secs(5);
#[cfg(test)]
const DRAIN_GRACE: Duration = Duration::from_millis(200);

fn spawn_reader<R>(
    mut reader: R,
    on_line: Option<LineSink>,
) -> (JoinHandle<()>, Arc<Mutex<Vec<u8>>>)
where
    R: AsyncRead + Unpin + Send + 'static,
{
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&buffer);
    let handle = tokio::spawn(async move {
        let mut chunk = [0u8; 8192];
        let mut line = Vec::new();
        loop {
            match reader.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    {
                        let mut guard = sink.lock_or_recover();
                        if guard.len() < MAX_CAPTURE_BYTES {
                            guard.extend_from_slice(&chunk[..read]);
                        }
                    }
                    if let Some(on_line) = &on_line {
                        for &byte in &chunk[..read] {
                            if byte == b'\n' {
                                emit_stream_line(on_line, &line);
                                line.clear();
                            } else if line.len() < MAX_STREAM_LINE_BYTES {
                                line.push(byte);
                            }
                        }
                    }
                }
            }
        }
        if let Some(on_line) = &on_line {
            emit_stream_line(on_line, &line);
        }
    });
    (handle, buffer)
}

fn emit_stream_line(on_line: &LineSink, bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    let line = text.trim_end_matches('\r');
    if !line.trim().is_empty() {
        on_line(line);
    }
}

fn take_buffer(buffer: &Arc<Mutex<Vec<u8>>>) -> Vec<u8> {
    std::mem::take(&mut *buffer.lock_or_recover())
}

#[cfg(unix)]
fn kill_process_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    let pid = pid as i32;
    let killed = unsafe { libc::kill(-pid, libc::SIGKILL) };
    if killed == -1 {
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }
}

#[cfg(windows)]
fn kill_process_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .output();
}

#[cfg(not(any(unix, windows)))]
fn kill_process_tree(_pid: u32) {}

#[cfg(all(test, unix))]
mod tests {
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn cancellation_kills_the_child() {
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            token.cancel();
        });

        let result = run_program(
            "sh",
            &["-c".to_owned(), "sleep 30".to_owned()],
            std::env::temp_dir().as_path(),
            &cancel,
        )
        .await;

        assert!(matches!(result, Err(BackendError::Cancelled)));
    }

    #[tokio::test]
    async fn captures_output_and_failure() {
        let okay = run_program(
            "sh",
            &["-c".to_owned(), "printf hello".to_owned()],
            std::env::temp_dir().as_path(),
            &CancellationToken::new(),
        )
        .await
        .expect("run");
        assert!(okay.status.success());
        assert_eq!(okay.stdout, "hello");

        let failed = run_program(
            "sh",
            &["-c".to_owned(), "printf bad >&2; exit 7".to_owned()],
            std::env::temp_dir().as_path(),
            &CancellationToken::new(),
        )
        .await
        .expect("run");
        assert_eq!(failed.status.code(), Some(7));
        let error = failed.ensure_success().expect_err("must fail");
        assert!(matches!(error, BackendError::Git(_)));
    }
    #[tokio::test]
    async fn streaming_reports_complete_lines_and_keeps_the_output() {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink_lines = Arc::clone(&lines);
        let sink: LineSink = Arc::new(move |line: &str| {
            sink_lines.lock().expect("lines").push(line.to_owned());
        });
        let output = run_program_streaming(
            "sh",
            &[
                "-c".to_owned(),
                "printf 'one\\r\\ntwo\\n\\nthree'".to_owned(),
            ],
            std::env::temp_dir().as_path(),
            &CancellationToken::new(),
            sink,
        )
        .await
        .expect("run");
        assert!(output.status.success());
        assert!(output.stdout.contains("one"));
        assert_eq!(
            *lines.lock().expect("lines"),
            vec!["one".to_owned(), "two".to_owned(), "three".to_owned()]
        );
    }

    #[tokio::test]
    async fn bounds_a_grandchild_that_holds_the_pipes() {
        let started = std::time::Instant::now();
        let output = run_program(
            "sh",
            &["-c".to_owned(), "(sleep 1) & printf done".to_owned()],
            std::env::temp_dir().as_path(),
            &CancellationToken::new(),
        )
        .await
        .expect("run");
        assert!(output.status.success());
        assert!(output.stdout.contains("done"));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "drain must be bounded, took {:?}",
            started.elapsed()
        );
    }
}

use std::fmt::Write as _;
use std::time::Duration;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::agent::sandbox::Sandbox;
use crate::error::BackendError;

/// Directory inside the sandbox container for Chromium's state. `/var/tmp`
/// lives in the container's writable layer, so the profile is not charged to
/// the memory-capped `/tmp` tmpfs.
pub(super) const BROWSER_DIR: &str = "/var/tmp/centola-browser";
pub(super) const PROFILE_DIR: &str = "/var/tmp/centola-browser/profile";
/// Chromium writes `DevToolsActivePort` inside its `--user-data-dir`, not in
/// the directory we launch it from, so the file lives in `PROFILE_DIR`.
pub(super) const PORT_FILE: &str = "/var/tmp/centola-browser/profile/DevToolsActivePort";
pub(super) const LOG_FILE: &str = "/var/tmp/centola-browser/chromium.log";

const PROBE_TIMEOUT_MS: u64 = 15_000;
const LAUNCH_TIMEOUT_MS: u64 = 30_000;

/// Chromium is headed only when the VNC viewer is enabled for the sandbox and
/// its X11 display is live. The sandbox container starts X11/VNC itself; the
/// harness only probes the display and launches Chromium.
fn use_headed(vnc_enabled: bool, display_live: bool) -> bool {
    vnc_enabled && display_live
}

/// Build the detached shell command that launches Chromium in the sandbox.
/// Headed when `headed` is true (VNC enabled and a live X11 display),
/// otherwise headless.
///
/// A headed Chromium asks the window manager (openbox) to maximize its window
/// with `--start-maximized` so it fills the Xvfb screen. Headless Chromium has
/// no window manager, so it gets an explicit `--window-size` instead.
pub(super) fn launch_command(headed: bool) -> String {
    let mode = if headed {
        "nohup setsid chromium --start-maximized"
    } else {
        "nohup setsid chromium --headless=new --window-size=1280,800"
    };
    format!(
        "mkdir -p {PROFILE_DIR} && rm -f {PORT_FILE} && \
         {mode} --no-sandbox --disable-dev-shm-usage \
         --enable-features=Vulkan --enable-unsafe-webgpu \
         --remote-debugging-port=0 \
         --user-data-dir={PROFILE_DIR} about:blank \
         >{LOG_FILE} 2>&1 </dev/null &"
    )
}

/// Ensure the session sandbox has a live Chromium and return its DevTools
/// port. The sandbox image already started X11 and optional VNC; this only
/// probes the display and launches Chromium. It reuses a healthy instance.
pub(super) async fn ensure(
    sandbox: &Sandbox,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<u16, BackendError> {
    if let Some(port) = live_port(sandbox, deadline, cancel).await {
        return Ok(port);
    }
    ensure_chromium_installed(sandbox, cancel).await?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(BackendError::Upstream(
            "browser_run exceeded its time budget".to_owned(),
        ));
    }
    // A Chromium killed with an earlier container can leave stale profile
    // locks; start from a clean profile each launch.
    let display_live = has_display(sandbox, cancel).await?;
    let headed = use_headed(sandbox.vnc_port.is_some(), display_live);
    let prepare = format!(
        "pkill -f 'user-data-dir={PROFILE_DIR}' >/dev/null 2>&1; \
         rm -rf {PROFILE_DIR} && mkdir -p {BROWSER_DIR}"
    );
    let _ = run_shell(sandbox, &prepare, PROBE_TIMEOUT_MS, cancel).await?;
    let launch = launch_command(headed);
    run_shell(sandbox, &launch, LAUNCH_TIMEOUT_MS, cancel).await?;
    let wait = remaining.min(Duration::from_millis(LAUNCH_TIMEOUT_MS));
    poll_port(sandbox, Instant::now() + wait, cancel).await
}

async fn ensure_chromium_installed(
    sandbox: &Sandbox,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let output = sandbox
        .exec_direct(
            "chromium",
            &["--version".to_owned()],
            &[],
            PROBE_TIMEOUT_MS,
            cancel,
        )
        .await?;
    if output.code == Some(0) && !output.stopped {
        return Ok(());
    }
    Err(BackendError::InvalidInput(
        "Chromium is not installed in the sandbox image; uncomment the Chromium block in \
         Settings -> Sandbox Containerfile and rebuild the sandbox"
            .to_owned(),
    ))
}

async fn has_display(sandbox: &Sandbox, cancel: &CancellationToken) -> Result<bool, BackendError> {
    // Require both `DISPLAY` and a live X socket so an image that sets
    // `ENV DISPLAY=:99` without starting Xvfb (or where Xvfb failed) still falls
    // back to headless Chromium instead of failing to open a window.
    let output = run_shell(
        sandbox,
        "if [ -n \"${DISPLAY:-}\" ]; then n=\"${DISPLAY#:}\"; n=\"${n%%.*}\"; \
         [ -S \"/tmp/.X11-unix/X$n\" ] && printf 1; fi",
        PROBE_TIMEOUT_MS,
        cancel,
    )
    .await?;
    Ok(output.code == Some(0) && output.stdout.trim() == "1")
}

/// Ask Chromium for `/json/version` through the relay. Any HTTP response means
/// the DevTools listener is alive; a handshake on `port` also implies it.
async fn live_port(
    sandbox: &Sandbox,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Option<u16> {
    let port = read_port(sandbox, cancel).await.ok()?;
    let _ = probe_devtools(sandbox, port, deadline, cancel).await.ok()?;
    Some(port)
}

async fn poll_port(
    sandbox: &Sandbox,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<u16, BackendError> {
    loop {
        if let Some(port) = live_port(
            sandbox,
            deadline.min(Instant::now() + Duration::from_secs(3)),
            cancel,
        )
        .await
        {
            return Ok(port);
        }
        if Instant::now() >= deadline {
            let log = tail_log(sandbox, cancel).await;
            return Err(BackendError::Upstream(format!(
                "Chromium did not start its DevTools endpoint in time{log}"
            )));
        }
        tokio::select! {
            () = cancel.cancelled() => return Err(BackendError::Cancelled),
            () = tokio::time::sleep(Duration::from_millis(250)) => {}
        }
    }
}

/// Open the relay and fetch `/json/version` from Chromium's HTTP endpoint.
/// Any HTTP response means the DevTools listener is alive.
async fn probe_devtools(
    sandbox: &Sandbox,
    port: u16,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let text = http_get(sandbox, port, "/json/version", deadline, cancel).await?;
    if !text.starts_with("HTTP/1.") {
        return Err(BackendError::Upstream(
            "Chromium DevTools endpoint returned no HTTP response".to_owned(),
        ));
    }
    Ok(text)
}

/// `GET` one path from Chromium's HTTP DevTools endpoint through the relay.
pub(super) async fn http_get(
    sandbox: &Sandbox,
    port: u16,
    path: &str,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut relay = sandbox.spawn_relay(port)?;
    let request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    relay.stdin.write_all(request.as_bytes()).await?;
    relay.stdin.flush().await?;
    let mut response = Vec::new();
    let mut expected: Option<usize> = None;
    let mut chunk = [0u8; 4096];
    loop {
        if expected.is_some_and(|total| response.len() >= total) {
            break;
        }
        let read = tokio::select! {
            read = tokio::time::timeout_at(deadline, relay.stdout.read(&mut chunk)) => read,
            () = cancel.cancelled() => return Err(BackendError::Cancelled),
        };
        match read {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => {
                response.extend_from_slice(&chunk[..n]);
                if expected.is_none() {
                    expected = expected_response_len(&response);
                }
            }
            Ok(Err(error)) => return Err(error.into()),
            Err(_) => {
                // The relay keeps the socket open in both directions, so the
                // stream rarely reaches EOF; whatever arrived is enough for
                // the callers, which only need the response body.
                if response.starts_with(b"HTTP/1.") {
                    break;
                }
                return Err(BackendError::Upstream(
                    "Chromium DevTools endpoint did not answer".to_owned(),
                ));
            }
        }
    }
    Ok(String::from_utf8_lossy(&response).into_owned())
}

/// Length of the complete HTTP response once its head carries a
/// `Content-Length`: headers (through the blank line) plus the body. `None`
/// until the head is complete or when the response is not length-framed.
fn expected_response_len(response: &[u8]) -> Option<usize> {
    let head_end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&response[..head_end]);
    let length = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("content-length")
            .then(|| value.trim().parse::<usize>().ok())
            .flatten()
    })?;
    Some(head_end + 4 + length)
}

async fn read_port(sandbox: &Sandbox, cancel: &CancellationToken) -> Result<u16, BackendError> {
    let output = run_shell(
        sandbox,
        &format!("cat {PORT_FILE} 2>/dev/null"),
        PROBE_TIMEOUT_MS,
        cancel,
    )
    .await?;
    if output.code != Some(0) {
        return Err(BackendError::Upstream(
            "Chromium DevTools port file is missing".to_owned(),
        ));
    }
    let first = output.stdout.lines().next().unwrap_or("").trim();
    first
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .ok_or_else(|| BackendError::Upstream("Chromium DevTools port file is invalid".to_owned()))
}

async fn tail_log(sandbox: &Sandbox, cancel: &CancellationToken) -> String {
    let Ok(output) = run_shell(
        sandbox,
        &format!("tail -n 5 {LOG_FILE} 2>/dev/null"),
        PROBE_TIMEOUT_MS,
        cancel,
    )
    .await
    else {
        return String::new();
    };
    let log = output.stdout.trim();
    if log.is_empty() {
        return String::new();
    }
    let mut message = String::from(": ");
    for (index, line) in log.lines().enumerate() {
        if index > 0 {
            message.push_str(" | ");
        }
        let _ = write!(message, "{}", line.trim());
    }
    message
}

async fn run_shell(
    sandbox: &Sandbox,
    script: &str,
    timeout_ms: u64,
    cancel: &CancellationToken,
) -> Result<crate::agent::sandbox::ExecOutput, BackendError> {
    let args = vec!["-c".to_owned(), script.to_owned()];
    sandbox
        .exec_direct("bash", &args, &[], timeout_ms, cancel)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_command_is_headed_on_a_display_and_headless_otherwise() {
        let headed = launch_command(true);
        assert!(
            headed.contains("chromium --start-maximized --no-sandbox"),
            "{headed}"
        );
        assert!(!headed.contains("--headless"), "{headed}");
        assert!(
            headed.contains(&format!("--user-data-dir={PROFILE_DIR}")),
            "{headed}"
        );
        assert!(headed.contains("--remote-debugging-port=0"), "{headed}");
        // WebGPU needs the GPU process and Vulkan enabled, so Chromium must
        // not be started with GPU acceleration disabled.
        assert!(!headed.contains("--disable-gpu"), "{headed}");
        assert!(headed.contains("--enable-features=Vulkan"), "{headed}");
        assert!(headed.contains("--enable-unsafe-webgpu"), "{headed}");
        assert!(headed.contains(&format!(">{LOG_FILE} 2>&1")), "{headed}");
        assert!(headed.contains('&'), "{headed}");

        let headless = launch_command(false);
        assert!(
            headless.contains("chromium --headless=new --window-size=1280,800 --no-sandbox"),
            "{headless}"
        );
        assert!(!headless.contains("--start-maximized"), "{headless}");
        assert!(!headless.contains("--disable-gpu"), "{headless}");
        assert!(headless.contains("--enable-features=Vulkan"), "{headless}");
        assert!(headless.contains("--enable-unsafe-webgpu"), "{headless}");
    }

    #[test]
    fn vnc_is_required_for_a_headed_browser() {
        assert!(use_headed(true, true));
        assert!(!use_headed(false, true));
        assert!(!use_headed(true, false));
        assert!(!use_headed(false, false));
    }

    /// A headed window has to fill the whole Xvfb screen: asking the window
    /// manager to maximize beats a fixed size, and a tiny X11 display must not
    /// be shrunk to a hardcoded window size.
    #[test]
    fn headed_launch_maximizes_on_the_display() {
        let headed = launch_command(true);
        assert!(headed.contains("--start-maximized"), "{headed}");
        assert!(
            !headed.contains("--window-size"),
            "headed Chromium must not pin a fixed window size: {headed}"
        );
    }

    #[test]
    fn state_paths_live_outside_the_tmp_tmpfs() {
        assert!(BROWSER_DIR.starts_with("/var/tmp/"));
        assert!(PROFILE_DIR.starts_with("/var/tmp/"));
        assert!(PORT_FILE.starts_with("/var/tmp/"));
    }

    #[test]
    fn port_file_sits_inside_the_user_data_dir_chromium_writes_it_to() {
        assert!(
            PORT_FILE.starts_with(&format!("{PROFILE_DIR}/")),
            "Chromium writes DevToolsActivePort into --user-data-dir: {PORT_FILE}"
        );
        assert!(PORT_FILE.ends_with("/DevToolsActivePort"));
    }

    #[test]
    fn http_response_length_comes_from_content_length() {
        let head = b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\n{\"a\":1}";
        assert_eq!(expected_response_len(head), Some(head.len()));
        // Head not complete yet, or no Content-Length: keep reading until EOF.
        assert_eq!(
            expected_response_len(b"HTTP/1.1 200 OK\r\nContent-Len"),
            None
        );
        assert_eq!(expected_response_len(b"HTTP/1.1 200 OK\r\n\r\nbody"), None);
        // Case-insensitive header name and surrounding whitespace.
        let spaced = b"HTTP/1.1 200 OK\r\ncontent-length:  3 \r\n\r\nabc";
        assert_eq!(expected_response_len(spaced), Some(spaced.len()));
    }
}

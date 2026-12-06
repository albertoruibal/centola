use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

fn git(cwd: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_AUTHOR_NAME", "Centola Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
        .env("GIT_COMMITTER_NAME", "Centola Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00+0000")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00+0000")
        .env("TZ", "UTC")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn serve_streams_typed_events_and_shuts_down() {
    let home = tempfile::tempdir().expect("home");
    let repo = home.path().join("repo");
    fs::create_dir(&repo).expect("repo dir");
    git(&repo, &["init", "--initial-branch=main"]);
    git(&repo, &["config", "user.name", "Centola Fixture"]);
    git(&repo, &["config", "user.email", "fixture@example.com"]);
    fs::write(repo.join("README.md"), "hello\n").expect("write");
    git(&repo, &["add", "README.md"]);
    git(&repo, &["commit", "-m", "Initial commit"]);

    let mut child = Command::new(env!("CARGO_BIN_EXE_centola-cli"))
        .arg("serve")
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path().join("config"))
        .env("XDG_STATE_HOME", home.path().join("state"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn cli");

    let stdin = child.stdin.as_mut().expect("stdin");
    for line in [
        serde_json::to_string(&serde_json::json!({
            "request_id": 1,
            "command": { "type": "open_repo", "path": repo.display().to_string() }
        }))
        .expect("json"),
        "{\"request_id\":2,\"command\":{\"type\":\"status\",\"repo\":1}}".to_owned(),
        "{\"request_id\":3,\"command\":{\"type\":\"shutdown\"}}".to_owned(),
    ] {
        writeln!(stdin, "{line}").expect("write command");
    }
    drop(child.stdin.take());

    let output = child.wait_with_output().expect("wait");
    assert!(
        output.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let events: Vec<serde_json::Value> = String::from_utf8(output.stdout)
        .expect("utf8")
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_str(line).expect("event json"))
        .collect();

    let types: Vec<&str> = events
        .iter()
        .map(|event| event["type"].as_str().expect("event type"))
        .collect();
    assert_eq!(
        types
            .iter()
            .filter(|value| **value == "command_completed")
            .count(),
        3
    );
    assert!(types.contains(&"activity_changed"));
    assert_eq!(types.last(), Some(&"shutdown_requested"));

    let status = events
        .iter()
        .find(|event| event["type"] == "command_completed" && event["result"]["type"] == "status")
        .expect("status result");
    assert_eq!(status["result"]["status"]["branch"], "main");
    assert_eq!(status["result"]["status"]["clean"], true);
}

fn spawn_server(home: &Path) -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_centola-cli"))
        .arg("serve")
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_STATE_HOME", home.join("state"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn cli")
}

fn events_for(output: std::process::Output) -> Vec<serde_json::Value> {
    String::from_utf8(output.stdout)
        .expect("utf8")
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_str(line).expect("event json"))
        .collect()
}

#[test]
fn serve_reports_malformed_lines_and_keeps_serving() {
    let home = tempfile::tempdir().expect("home");
    let mut child = spawn_server(home.path());

    let stdin = child.stdin.as_mut().expect("stdin");
    writeln!(stdin, "this is not json").expect("write malformed");
    writeln!(
        stdin,
        "{{\"request_id\":7,\"command\":{{\"type\":\"activity\"}}}}"
    )
    .expect("write activity");
    writeln!(stdin, "{{\"type\":\"shutdown\"}}").expect("write bare shutdown");
    drop(child.stdin.take());

    let output = child.wait_with_output().expect("wait");
    assert!(
        output.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let events = events_for(output);
    let protocol_error = events
        .iter()
        .find(|event| event["type"] == "command_failed")
        .expect("protocol error event");
    assert_eq!(protocol_error["error"]["code"], "protocol_error");
    assert!(events.iter().any(|event| {
        event["type"] == "command_completed" && event["result"]["type"] == "activity"
    }));
    assert_eq!(
        events.last().map(|event| event["type"].as_str()),
        Some(Some("shutdown_requested"))
    );
}

#[test]
fn serve_rejects_oversized_lines_without_dying() {
    let home = tempfile::tempdir().expect("home");
    let mut child = spawn_server(home.path());

    let stdin = child.stdin.as_mut().expect("stdin");
    let oversized = "a".repeat(10 * 1024 * 1024 + 16);
    writeln!(stdin, "{oversized}").expect("write oversized");
    writeln!(stdin, "{{\"type\":\"shutdown\"}}").expect("write bare shutdown");
    drop(child.stdin.take());

    let output = child.wait_with_output().expect("wait");
    assert!(
        output.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let events = events_for(output);
    assert!(events.iter().any(|event| {
        event["type"] == "command_failed" && event["error"]["code"] == "protocol_error"
    }));
    assert_eq!(
        events.last().map(|event| event["type"].as_str()),
        Some(Some("shutdown_requested"))
    );
}

fn fixture_repo(home: &Path) -> std::path::PathBuf {
    let repo = home.join("repo");
    fs::create_dir(&repo).expect("repo dir");
    git(&repo, &["init", "--initial-branch=main"]);
    git(&repo, &["config", "user.name", "Centola Fixture"]);
    git(&repo, &["config", "user.email", "fixture@example.com"]);
    fs::write(repo.join("README.md"), "hello\n").expect("write");
    git(&repo, &["add", "README.md"]);
    git(&repo, &["commit", "-m", "Initial commit"]);
    repo
}

#[test]
fn one_shot_output_tolerates_a_closed_pipe() {
    let home = tempfile::tempdir().expect("home");
    let repo = fixture_repo(home.path());
    let mut child = Command::new(env!("CARGO_BIN_EXE_centola-cli"))
        .arg("status")
        .arg(&repo)
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path().join("config"))
        .env("XDG_STATE_HOME", home.path().join("state"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    let mut stdout = child.stdout.take().expect("stdout");
    let mut byte = [0u8; 1];
    let _ = stdout.read(&mut byte);
    drop(stdout);
    let status = child.wait().expect("wait");
    assert!(status.success(), "closed pipe must not fail the command");
}

#[test]
fn detached_head_push_requires_an_explicit_branch() {
    let home = tempfile::tempdir().expect("home");
    let repo = fixture_repo(home.path());
    git(&repo, &["checkout", "--detach"]);

    let output = Command::new(env!("CARGO_BIN_EXE_centola-cli"))
        .arg("push")
        .arg(&repo)
        .arg("origin")
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path().join("config"))
        .env("XDG_STATE_HOME", home.path().join("state"))
        .output()
        .expect("run cli");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("detached"), "unexpected stderr: {stderr}");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn exec_chains_open_repo_and_status() {
    let home = tempfile::tempdir().expect("home");
    let repo = fixture_repo(home.path());
    let commands = serde_json::json!([
        { "request_id": 1, "command": { "type": "open_repo", "path": repo.display().to_string() } },
        { "request_id": 2, "command": { "type": "status", "repo": 1 } }
    ]);
    let output = Command::new(env!("CARGO_BIN_EXE_centola-cli"))
        .arg("exec")
        .arg(serde_json::to_string(&commands).expect("json"))
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path().join("config"))
        .env("XDG_STATE_HOME", home.path().join("state"))
        .output()
        .expect("run cli");
    assert!(
        output.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).expect("result json");
    assert_eq!(result["type"], "status");
    assert_eq!(result["status"]["branch"], "main");
}

use crate::LockExt;
use std::collections::VecDeque;
use std::process::Command as ProcessCommand;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;
use crate::agent::plugins::FunctionPlugins;
use crate::agent::tools::ToolCall;
use crate::engine::loop_utils::{
    MAX_REPEAT_ROUNDS, MAX_SIGNATURE_OCCURRENCES, looks_repeated, prune_messages, repeats_cycle,
    round_signature, signature_occurrences,
};
use git_centola_types::{DiffRefs, ForgeKind, ReviewRequest};

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = ProcessCommand::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00+0000")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00+0000")
        .output()
        .expect("git");
    assert!(
        output.status.success(),
        "git {:?}: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn fixture() -> (tempfile::TempDir, PathBuf, ReviewChanges) {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path().join("repo");
    std::fs::create_dir(&root).expect("repo dir");
    git(&root, &["init", "--initial-branch=main"]);
    std::fs::write(root.join("a.txt"), "one\n").expect("write");
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-m", "Initial"]);
    let head = git(&root, &["rev-parse", "HEAD"]);
    let changes = ReviewChanges {
        forge: ForgeKind::GitLab,
        mr: ReviewRequest {
            iid: 7,
            title: "Feature".to_owned(),
            author: "Ada".to_owned(),
            source_branch: "feature".to_owned(),
            target_branch: "main".to_owned(),
            state: "opened".to_owned(),
            web_url: String::new(),
            updated_at: String::new(),
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        },
        files: vec![ReviewFile {
            old_path: "a.txt".to_owned(),
            new_path: "a.txt".to_owned(),
            new_file: false,
            deleted_file: false,
            renamed_file: false,
            diff: "@@ -1 +1 @@\n one\n".to_owned(),
            binary: None,
            is_submodule: None,
        }],
        diff_refs: DiffRefs {
            base_sha: head.clone(),
            head_sha: head,
            start_sha: String::new(),
        },
        commit: None,
        compare: None,
    };
    (directory, root, changes)
}

fn test_sandbox(root: &Path) -> ReviewSandboxConfig {
    ReviewSandboxConfig::disabled(root.parent().map(Path::to_path_buf))
}

fn provider(base: &str) -> StoredProvider {
    StoredProvider {
        id: "p1".to_owned(),
        base_url: format!("{base}/v1"),
        model: "test-model".to_owned(),
        context_window: 8192,
        max_tokens: 512,
        tool_result_chars: 0,
        ..StoredProvider::default()
    }
}

fn sse_comments_and_finish() -> String {
    [
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"add_comment","arguments":"{\"filePath\":\"a.txt\",\"body\":\"Looks fine\",\"severity\":\"info\",\"newLine\":1}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"id":"call_2","function":{"name":"finish_batch","arguments":"{}"}}]}}]}"#,
            "data: [DONE]",
            "",
        ]
        .join("\n")
}

fn sse_tool_calls(calls: &[(&str, &str, &str)]) -> String {
    let fragments: Vec<String> = calls
            .iter()
            .enumerate()
            .map(|(index, (id, name, args))| {
                format!(
                    r#"data: {{"choices":[{{"delta":{{"tool_calls":[{{"index":{index},"id":"{id}","function":{{"name":"{name}","arguments":{}}}}}]}}}}]}}"#,
                    serde_json::to_string(args).expect("args")
                )
            })
            .collect();
    let mut lines = fragments;
    lines.push("data: [DONE]".to_owned());
    lines.push(String::new());
    lines.join("\n")
}

async fn spawn_scripted_server(responses: Vec<String>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    let count = Arc::new(AtomicUsize::new(0));
    let tracker = count.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let index = tracker.fetch_add(1, Ordering::SeqCst);
            let responses = responses.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 65536];
                let _ = socket.read(&mut buffer).await;
                let delay = if index == 0 && responses.len() > 1 {
                    Some(Duration::from_millis(300))
                } else {
                    None
                };
                if let Some(delay) = delay {
                    tokio::time::sleep(delay).await;
                }
                let body = responses
                    .get(index)
                    .cloned()
                    .unwrap_or_else(sse_comments_and_finish);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });
    (format!("http://{address}"), count)
}

async fn spawn_scripted_http_server(
    responses: Vec<(u16, &'static str, String)>,
) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let captured = bodies.clone();
    tokio::spawn(async move {
        let mut index = 0usize;
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = vec![0u8; 2 * 1024 * 1024];
            let read = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            if let Some((_, body)) = request.split_once("\r\n\r\n") {
                captured.lock_or_recover().push(body.to_owned());
            }
            let (status, content_type, body) = responses.get(index).cloned().unwrap_or((
                200,
                "text/event-stream",
                sse_comments_and_finish(),
            ));
            index += 1;
            let reason = if status == 200 { "OK" } else { "Bad Request" };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    (format!("http://{address}"), bodies)
}

fn json_comments_and_finish() -> String {
    let args = json!({
        "filePath": "a.txt",
        "body": "Looks fine",
        "severity": "info",
        "newLine": 1,
    })
    .to_string();
    json!({
        "choices": [{
            "message": {
                "content": "",
                "tool_calls": [
                    {
                        "id": "call_1",
                        "type": "function",
                        "function": { "name": "add_comment", "arguments": args }
                    },
                    {
                        "id": "call_2",
                        "type": "function",
                        "function": { "name": "finish_batch", "arguments": "{}" }
                    }
                ]
            },
            "finish_reason": "tool_calls"
        }],
        "usage": { "prompt_tokens": 12, "completion_tokens": 8 }
    })
    .to_string()
}

/// Serves a truncated SSE body on the first streaming request and a plain
/// JSON completion on the non-streaming retry, simulating a connection
/// that drops mid-generation.
async fn spawn_flaky_stream_server() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let captured = bodies.clone();
    let mut index = 0usize;
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            index += 1;
            let captured = captured.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 65536];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let streaming = request.contains("\"stream\":true");
                if let Some((_, request_body)) = request.split_once("\r\n\r\n") {
                    captured.lock_or_recover().push(request_body.to_owned());
                }
                let (content_type, body, declared_len) = if streaming {
                    let full = sse_comments_and_finish();
                    if index == 1 {
                        (
                            "text/event-stream",
                            full[..full.len() / 2].to_owned(),
                            full.len() + 64,
                        )
                    } else {
                        let len = full.len();
                        ("text/event-stream", full, len)
                    }
                } else {
                    let body = json_comments_and_finish();
                    let len = body.len();
                    ("application/json", body, len)
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {declared_len}\r\nConnection: close\r\n\r\n{body}"
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (format!("http://{address}"), bodies)
}

async fn wait_done(manager: &ReviewManager, id: &str) -> ReviewJob {
    for _ in 0..100 {
        if let Some(job) = manager.status(id)
            && job.state != ReviewJobState::Running
        {
            return job;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("review did not finish");
}

/// Whether the full output of the job's most recent tool call matching `tool`
/// (or any tool when `tool` is `None`) contains `needle`.
fn trace_output_contains(
    manager: &ReviewManager,
    job: &ReviewJob,
    tool: Option<&str>,
    needle: &str,
) -> bool {
    job.trace.iter().any(|step| {
        tool.is_none_or(|tool| step.tool == tool)
            && manager
                .trace(&job.id, step.index as usize)
                .is_some_and(|full| full.result.contains(needle))
    })
}

fn trace_output_count(
    manager: &ReviewManager,
    job: &ReviewJob,
    predicate: impl Fn(&str) -> bool,
) -> usize {
    job.trace
        .iter()
        .filter(|step| {
            manager
                .trace(&job.id, step.index as usize)
                .is_some_and(|full| predicate(&full.result))
        })
        .count()
}

#[tokio::test]
async fn retries_when_the_stream_is_cut_off() {
    let (_directory, root, changes) = fixture();
    let (base, requests) = spawn_flaky_stream_server().await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;

    assert_eq!(done.state, ReviewJobState::Done, "{:?}", done.error);
    assert_eq!(done.comments.len(), 1);
    let requests = requests.lock_or_recover();
    assert_eq!(
        requests.len(),
        2,
        "the dropped stream should be retried once"
    );
    assert!(requests[0].contains("\"stream\":true"));
    assert!(
        !requests[1].contains("\"stream\":true"),
        "the retry should fall back to a non-streaming request"
    );
}

#[tokio::test]
async fn failed_model_request_is_logged_and_resume_replaces_it() {
    let (_directory, root, changes) = fixture();
    let failed_stream = concat!(
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"partial thought\"}}]}\n\n",
        "data: {\"error\":{\"message\":\"upstream exploded\"}}\n\n",
        ""
    );
    let (base, _) = spawn_scripted_http_server(vec![
        (200, "text/event-stream", failed_stream.to_owned()),
        (200, "text/event-stream", sse_comments_and_finish()),
    ])
    .await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let failed = wait_done(&manager, &id).await;

    assert_eq!(failed.state, ReviewJobState::Error);
    assert_eq!(failed.prompts.len(), 1);
    let prompt = &failed.prompts[0];
    let error = prompt.error.as_deref().expect("failed prompt error");
    assert!(error.contains("upstream exploded"), "{error}");
    assert_eq!(prompt.segments.len(), 1);
    assert!(prompt.segments[0].text.contains("partial thought"));
    assert_eq!(failed.llm_duration_ms, prompt.duration_ms);
    let full = manager.log(&id, 0).expect("failed prompt journal");
    assert!(full.text.contains("\"tools\""));
    assert!(
        full.error
            .as_deref()
            .is_some_and(|value| value.contains("upstream exploded"))
    );

    let resumed = manager
        .resume(
            &root,
            &id,
            &provider,
            "",
            test_sandbox(&root),
            FunctionPlugins::default(),
        )
        .await
        .expect("resume");
    assert_eq!(resumed.state, ReviewJobState::Running);
    let done = wait_done(&manager, &id).await;
    assert_eq!(done.state, ReviewJobState::Done, "{:?}", done.error);
    assert_eq!(done.comments.len(), 1);
    assert_eq!(
        done.prompts.len(),
        1,
        "the resume must replace the failed attempt instead of duplicating the step"
    );
    assert_eq!(done.prompts[0].error, None);
    assert!(done.prompts[0].duration_ms > 0 || done.prompts[0].completion_tokens.is_some());
}

#[tokio::test]
async fn nudges_about_truncation_when_finish_reason_is_length() {
    let (_directory, root, changes) = fixture();
    let sse_no_tools = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"long reasoning prose that never calls a tool\"},",
        "\"finish_reason\":\"length\"}]}\n\n",
        "data: [DONE]\n\n",
        ""
    );
    let (base, _) = spawn_scripted_server(vec![
        sse_no_tools.to_owned(),
        sse_no_tools.to_owned(),
        sse_no_tools.to_owned(),
    ])
    .await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;
    assert_eq!(done.state, ReviewJobState::Paused);
    assert_eq!(done.stalled_batch, Some(1));

    // Nudge #1 was recorded inside the second request: it must explain the
    // truncation instead of telling the model it is repeating itself.
    let second = manager.log(&id, 1).expect("second prompt");
    assert!(
        second
            .text
            .contains("output token limit after 512 output tokens")
    );
    assert!(second.text.contains("call finish_batch"));
    assert!(
        !second.text.contains("You are repeating yourself"),
        "truncation nudge must replace the repetition nudge"
    );
}

#[tokio::test]
async fn pauses_on_an_alternating_tool_loop() {
    let (_directory, root, changes) = fixture();
    let round_a = sse_tool_calls(&[("a", "search_code", r#"{"pattern":"alpha"}"#)]);
    let round_b = sse_tool_calls(&[("b", "search_code", r#"{"pattern":"beta"}"#)]);
    let mut responses = Vec::new();
    for _ in 0..8 {
        responses.push(round_a.clone());
        responses.push(round_b.clone());
    }
    let (base, _) = spawn_scripted_server(responses).await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;

    assert_eq!(
        done.state,
        ReviewJobState::Paused,
        "an ABAB tool-call cycle must be detected as a loop"
    );
    assert_eq!(done.stalled_batch, Some(1));
    assert!(
        done.trace.len() < 16,
        "the loop should be cut short, not run to the end"
    );
}

#[tokio::test]
async fn pauses_on_a_wandering_tool_loop() {
    // The 2026-12-10 incident shape: the model kept rephrasing the same
    // search across rounds that never repeated in a short period. Every
    // exact tool call is unique, so seen_calls must fire and hint; and
    // once round signatures start closing a period > MAX_REPEAT_PERIOD
    // cycle, the occurrence cap must pause the batch.
    let (_directory, root, changes) = fixture();
    let calls = |id: &str, pattern: &str| sse_tool_calls(&[(id, "search_code", pattern)]);
    let responses = vec![
        calls("1", r#"{"pattern":"validateWidget_ID|validateId"}"#),
        calls(
            "2",
            r#"{"pattern":"Widget_ID.*validate|validate.*Widget_ID"}"#,
        ),
        calls("3", r#"{"pattern":"validateWidget_ID"}"#),
        calls(
            "4",
            r#"{"pattern":"validate.*Widget.*ID|Widget.*ID.*validate"}"#,
        ),
        calls("5", r#"{"pattern":"validateWidget_ID|validateId"}"#),
        calls("6", r#"{"pattern":"validateWidget_ID|validateId"}"#),
        calls("7", r#"{"pattern":"validateWidget_ID|validateId"}"#),
    ];
    let (base, _) = spawn_scripted_server(responses).await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;

    assert_eq!(
        done.state,
        ReviewJobState::Paused,
        "a rephrasing loop must be detected even when no period-≤3 cycle forms"
    );
    assert_eq!(done.stalled_batch, Some(1));
    // The duplicate hint must push toward finishing, not toward rephrasing.
    // Round 5 reuses round 1's pattern, so its hint is carried inside the
    // request for round 6 (prompt index 5).
    let sixth = manager.log(&id, 5).expect("sixth prompt");
    assert!(sixth.text.contains("Do not repeat it"));
    assert!(sixth.text.contains("already covered"));
    assert!(!sixth.text.contains("use different arguments"));
}

#[tokio::test]
async fn finishes_after_a_wrapup_nudge_when_findings_are_in() {
    // The December 10 rev1a26027cc601 endgame: the occurrence cap fired
    // while comments were already on the table, and the model kept
    // re-running an exhausted search. Now the batch gets one wrap-up
    // nudge, and a further loop ends the batch as Done, not Paused.
    let (_directory, root, changes) = fixture();
    let comment = r#"{"filePath":"a.txt","body":"Naming issue","severity":"minor","newLine":1}"#;
    let exhausted = sse_tool_calls(&[("x", "search_code", r#"{"pattern":"gone"}"#)]);
    let responses = vec![
        sse_tool_calls(&[("c", "add_comment", comment)]),
        exhausted.clone(),
        exhausted.clone(),
        exhausted.clone(),
        exhausted.clone(),
        exhausted.clone(),
    ];
    let (base, requests) = spawn_scripted_http_server(
        responses
            .into_iter()
            .map(|body| (200u16, "text/event-stream", body))
            .collect(),
    )
    .await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;

    assert_eq!(
        done.state,
        ReviewJobState::Done,
        "one wrap-up nudge and the batch must end with its comments, not pause"
    );
    assert_eq!(done.stalled_batch, None);
    assert!(!done.comments.is_empty());
    // The wrap-up nudge rode in the last request before the scripted
    // server's default finish reply.
    let requests = requests.lock_or_recover();
    assert!(
        requests
            .last()
            .is_some_and(|body| body.contains("Wrap up now")),
        "the wrap-up nudge must be sent before the batch ends"
    );
}

#[tokio::test]
async fn still_pauses_a_loop_without_findings() {
    // No comments on the table: a loop must still pause for a manual
    // resume rather than silently end an empty review as Done.
    let (_directory, root, changes) = fixture();
    let exhausted = sse_tool_calls(&[("x", "search_code", r#"{"pattern":"gone"}"#)]);
    let responses = vec![exhausted; 6];
    let (base, _) = spawn_scripted_http_server(
        responses
            .into_iter()
            .map(|body| (200u16, "text/event-stream", body))
            .collect(),
    )
    .await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;

    assert_eq!(done.state, ReviewJobState::Paused);
    assert_eq!(done.stalled_batch, Some(1));
    assert!(done.comments.is_empty());
}

#[tokio::test]
async fn wraps_up_after_the_round_cap_even_without_repeats() {
    // A slowly morphing loop keeps every round unique, so the signature
    // guards never fire; the round cap must still end the batch. Capped
    // rounds are report-or-finish: tool_choice "required" + the nudge,
    // with read/search refused — and the banked comment survives.
    let (_directory, root, changes) = fixture();
    let comment = r#"{"filePath":"a.txt","body":"Naming issue","severity":"minor","newLine":1}"#;
    let mut responses = vec![sse_tool_calls(&[("c", "add_comment", comment)])];
    for round in 1..MAX_BATCH_ROUNDS {
        responses.push(sse_tool_calls(&[(
            "s",
            "search_code",
            Box::leak(format!(r#"{{"pattern":"needle{round}.x"}}"#).into_boxed_str()),
        )]));
    }
    // After the cap the model reports one more finding, then finishes.
    // Fixture default max_comments=1, so the capped report is rejected
    // with a "comment limit" result — the batch still finishes Done.
    responses.push(sse_tool_calls(&[("f", "finish_batch", "{}")]));
    let (base, _) = spawn_scripted_server(responses).await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;

    assert_eq!(
        done.state,
        ReviewJobState::Done,
        "the capped batch reports and finishes instead of pausing"
    );
    assert_eq!(done.stalled_batch, None);
    assert_eq!(done.comments.len(), 1);
    assert_eq!(
        done.trace.len(),
        MAX_BATCH_ROUNDS + 1,
        "the capped round executes its finish_batch call"
    );
    assert_eq!(done.prompts.len(), MAX_BATCH_ROUNDS + 1);
    // The first capped request carried the report-or-finish nudge and the
    // forced tool choice; every earlier round kept "auto".
    let capped_prompt = manager.log(&id, MAX_BATCH_ROUNDS).expect("capped prompt");
    assert!(capped_prompt.text.contains("round limit"));
    assert!(
        capped_prompt.text.contains("\"tool_choice\": \"required\"")
            || capped_prompt.text.contains("\"tool_choice\":\"required\""),
        "capped rounds must force a tool call, not disable tools"
    );
    assert!(
        manager
            .log(&id, 0)
            .expect("first prompt")
            .text
            .contains("\"tool_choice\": \"auto\"")
            || manager
                .log(&id, 0)
                .expect("first prompt")
                .text
                .contains("\"tool_choice\":\"auto\""),
        "earlier rounds keep tool_choice auto"
    );
}

#[tokio::test]
async fn capped_prose_round_ends_with_banked_findings() {
    // rev1a2618177971 regression: the capped round answered a 3k-char text
    // summary while its findings sat unreported, and the old implementation
    // discarded the response end ended the batch empty. Now prose burns a
    // capped round; after MAX_CAPPED_ROUNDS the batch ends with whatever
    // is banked — never "Done" with nothing.
    let (_directory, root, changes) = fixture();
    let comment = r#"{"filePath":"a.txt","body":"Naming issue","severity":"minor","newLine":1}"#;
    let mut responses = vec![sse_tool_calls(&[("c", "add_comment", comment)])];
    for round in 1..MAX_BATCH_ROUNDS {
        responses.push(sse_tool_calls(&[(
            "s",
            "search_code",
            Box::leak(format!(r#"{{"pattern":"needle{round}.x"}}"#).into_boxed_str()),
        )]));
    }
    // Post-cap: prose (despite tool_choice required), then prose again.
    let prose = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"## Review Summary\\n\\nthe export function is broken\"},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n",
        ""
    );
    responses.push(prose.to_owned());
    responses.push(prose.to_owned());
    let (base, _) = spawn_scripted_server(responses).await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;

    assert_eq!(done.state, ReviewJobState::Done);
    assert_eq!(
        done.comments.len(),
        1,
        "the banked comment must survive the capped ending"
    );
    assert!(
        done.trace.iter().all(|step| {
            step.tool != "read_file"
                || !manager
                    .trace(&id, step.index as usize)
                    .is_some_and(|full| full.result.contains("refused"))
        }),
        "no read_file was called here at all"
    );
}

#[tokio::test]
async fn capped_round_refuses_exploration_without_running_it() {
    // In a report-or-finish round the model still reaches for search_code:
    // the engine refuses it in-process (no git, no scripted-server hit —
    // the scripted responses only cover the rounds the model earns).
    let (_directory, root, changes) = fixture();
    let comment = r#"{"filePath":"a.txt","body":"Naming issue","severity":"minor","newLine":1}"#;
    let mut responses = vec![sse_tool_calls(&[("c", "add_comment", comment)])];
    for round in 1..MAX_BATCH_ROUNDS {
        responses.push(sse_tool_calls(&[(
            "s",
            "search_code",
            Box::leak(format!(r#"{{"pattern":"needle{round}.x"}}"#).into_boxed_str()),
        )]));
    }
    // Post-cap: more searching (refused), then finish.
    responses.push(sse_tool_calls(&[(
        "s",
        "search_code",
        r#"{"pattern":"again"}"#,
    )]));
    responses.push(sse_tool_calls(&[("f", "finish_batch", "{}")]));
    let (base, _) = spawn_scripted_server(responses).await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;

    assert_eq!(done.state, ReviewJobState::Done);
    let capped = done
        .trace
        .iter()
        .rev()
        .find(|step| step.tool == "search_code")
        .expect("capped search");
    let capped_result = manager
        .trace(&id, capped.index as usize)
        .expect("capped search step");
    assert!(
        capped_result.result.contains("round limit"),
        "the capped search must be refused in-process, got: {}",
        capped_result.result
    );
}

#[test]
fn batch_limits_hit_boundaries() {
    assert!(batch_limits_hit(MAX_BATCH_ROUNDS, 0));
    assert!(!batch_limits_hit(MAX_BATCH_ROUNDS - 1, 0));
    assert!(batch_limits_hit(0, MAX_BATCH_LLM_MS));
    assert!(!batch_limits_hit(0, MAX_BATCH_LLM_MS - 1));
}

#[tokio::test]
async fn refuses_searches_after_the_no_match_budget() {
    // The rev1a25f8b8a211 attractor: searches keep coming back empty.
    // After MAX_EMPTY_SEARCHES misses the engine refuses further searches
    // WITHOUT running them (trace proves git never ran), and the batch
    // wraps up with the comment that was already on the table.
    let (_directory, root, changes) = fixture();
    let comment = r#"{"filePath":"a.txt","body":"Naming issue","severity":"minor","newLine":1}"#;
    let miss = |i: usize| {
        sse_tool_calls(&[(
            "m",
            "search_code",
            Box::leak(format!(r#"{{"pattern":"nothing_here{i}"}}"#).into_boxed_str()),
        )])
    };
    // Round 1 adds a comment, rounds 2..=9 run misses with MUTATING
    // patterns (each round unique — the wandering shape the signature
    // guards cannot see), round 10 issues two more searches that must be
    // refused, then the model follows the refusal text and the scripted
    // server closes with a finish reply.
    let mut responses = vec![sse_tool_calls(&[("c", "add_comment", comment)])];
    for i in 1..=MAX_EMPTY_SEARCHES {
        responses.push(miss(i));
    }
    responses.push(sse_tool_calls(&[
        ("m9", "search_code", r#"{"pattern":"nothing_here2"}"#),
        ("m10", "search_code", r#"{"pattern":"nothing_here3"}"#),
    ]));
    responses.push(sse_comments_and_finish());
    let (base, _) = spawn_scripted_server(responses).await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;

    assert_eq!(
        done.state,
        ReviewJobState::Done,
        "the batch wraps up with its comment once searches are refused"
    );
    assert_eq!(done.stalled_batch, None);
    assert_eq!(done.comments.len(), 1);
    // Exactly MAX_EMPTY_SEARCHES miss results ever entered the trace; the
    // two post-budget searches were refused (budget text, sub-ms).
    let misses = trace_output_count(&manager, &done, |result| {
        result.starts_with("(no matches for ")
    });
    assert_eq!(misses, MAX_EMPTY_SEARCHES);
    let refusals = trace_output_count(&manager, &done, |result| result.contains("search budget"));
    assert_eq!(refusals, 2, "post-budget searches must be refused");
    for step in done.trace.iter().filter(|step| {
        manager
            .trace(&id, step.index as usize)
            .is_some_and(|full| full.result.contains("search budget"))
    }) {
        // The wall clock is only millisecond-granular, so a refused call can
        // straddle a tick, and busy test runners can add scheduler delay.
        // Real git searches take far longer.
        assert!(
            step.duration_ms <= 100,
            "refused searches must not run git, took {} ms",
            step.duration_ms
        );
    }
    // The refusal text rode the request for the following round.
    let final_prompt = manager.log(&id, 10).expect("last prompt");
    assert!(final_prompt.text.contains("search budget"));
}

#[tokio::test]
async fn still_searches_when_the_results_are_hits() {
    // Negative control: a healthy review searching successfully must never
    // see the budget. search_code never returns "(no matches", so the
    // counter stays at zero no matter how many searches run.
    let (_directory, root, changes) = fixture();
    let hits = sse_tool_calls(&[("h", "search_code", r#"{"pattern":"fn main"}"#)]);
    let responses = vec![hits; 12];
    let (base, _) = spawn_scripted_server(responses).await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;
    assert_eq!(
        done.state,
        ReviewJobState::Paused,
        "scripted server runs out of responses - 12 loop hits still hit the repeat guard"
    );
    assert_eq!(done.stalled_batch, Some(1));
    assert!(
        !trace_output_contains(&manager, &done, None, "search budget"),
        "hit results never trip the no-match budget"
    );
}

#[tokio::test]
async fn refuses_typo_reads_after_the_budget() {
    // The rev1a2618177971 attractor: 31 read_file failures across 17
    // spellings of one path, every failure carrying a "did you mean" with
    // the exact real path, and the model kept inventing new mangles. A
    // genuinely new path is always tried; close variants of an already
    // failed path are refused once the budget burns.
    let (_directory, root, changes) = fixture();
    let comment = r#"{"filePath":"a.txt","body":"Naming issue","severity":"minor","newLine":1}"#;
    let mangle = |n: usize| {
        let path = format!("b.txx{n}");
        sse_tool_calls(&[(
            "r",
            "read_file",
            Box::leak(format!(r#"{{"path":"{path}"}}"#).into_boxed_str()),
        )])
    };
    let mut responses = vec![sse_tool_calls(&[("c", "add_comment", comment)])];
    for n in 0..(MAX_TYPO_READ_RETRIES + 3) {
        responses.push(mangle(n));
    }
    responses.push(sse_tool_calls(&[("f", "finish_batch", "{}")]));
    let (base, _) = spawn_scripted_server(responses).await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;

    assert_eq!(done.state, ReviewJobState::Done);
    let refusals = trace_output_count(&manager, &done, |result| result.contains("read budget"));
    assert_eq!(
        refusals, 2,
        "free read + 4 budget burns, then 2 in-process refusals"
    );
    let executed = done
        .trace
        .iter()
        .filter(|step| {
            step.tool == "read_file"
                && manager
                    .trace(&id, step.index as usize)
                    .is_some_and(|full| !full.result.contains("read budget"))
        })
        .count();
    assert_eq!(
        executed, 5,
        "the first read is free and the next 4 burn the budget before refusals start"
    );
}

#[tokio::test]
async fn runs_a_review_and_persists_the_session() {
    let (_directory, root, changes) = fixture();
    let (base, _) = spawn_scripted_server(vec![sse_comments_and_finish()]).await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes.clone(),
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let job = wait_done(&manager, &id).await;
    assert_eq!(job.state, ReviewJobState::Done);
    assert_eq!(job.comments.len(), 1);
    assert_eq!(job.comments[0].file_path, "a.txt");
    assert_eq!(job.comments[0].status, ReviewCommentStatus::Pending);
    assert_eq!(job.comments[0].new_line, Some(1));
    assert_eq!(job.prompts.len(), 1);
    assert!(job.prompts[0].text.is_empty(), "status strips prompt text");
    assert!(
        job.prompts[0]
            .prompt_tokens
            .is_some_and(|tokens| tokens > 0)
    );
    assert!(job.prompts[0].usage_estimated);

    let full = manager.log(&id, 0).expect("full prompt");
    assert!(full.text.contains("\"tools\""));
    assert!(full.text.contains("add_comment"));
    assert_eq!(full.segments.len(), 0);

    let sessions = manager.list_sessions(&root);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].state, ReviewJobState::Done);
    assert_eq!(sessions[0].comment_count, 1);

    let view = manager.load_session(&root, &id).expect("view");
    assert_eq!(view.changes.files.len(), 1);
    assert_eq!(view.job.state, ReviewJobState::Done);

    let sessions_dir = root.join("sessions");
    let raw_session =
        std::fs::read_to_string(sessions_dir.join(format!("{id}.json"))).expect("stored session");
    assert!(
        !raw_session.contains("\"prompts\""),
        "prompts must live in the journal"
    );
    assert!(sessions_dir.join(format!("{id}.prompts.jsonl")).exists());
    let restarted = ReviewManager::new(sessions_dir);
    let journaled = restarted.log(&id, 0).expect("journal prompt");
    assert!(journaled.text.contains("\"tools\""));
    assert_eq!(restarted.list_sessions(&root).len(), 1);

    let mut comments = view.job.comments.clone();
    comments[0].status = ReviewCommentStatus::Approved;
    comments[0].body = "Edited".to_owned();
    comments[0].new_line = Some(2);
    comments[0].old_line = None;
    comments[0].suggestion = Some("replacement".to_owned());
    comments[0].suggestion_start_line = Some(1);
    assert!(manager.save_comments(&root, &id, &comments));
    let view = manager.load_session(&root, &id).expect("view");
    assert_eq!(view.job.comments[0].status, ReviewCommentStatus::Approved);
    assert_eq!(view.job.comments[0].body, "Edited");
    assert_eq!(view.job.comments[0].new_line, Some(2));
    assert_eq!(view.job.comments[0].old_line, None);
    assert_eq!(view.job.comments[0].suggestion_start_line, Some(1));
    assert_eq!(
        view.job.comments[0].suggestion.as_deref(),
        Some("replacement")
    );

    comments[0].status = ReviewCommentStatus::Pending;
    comments[0].hidden = true;
    assert!(manager.save_comments(&root, &id, &comments));
    let view = manager.load_session(&root, &id).expect("view");
    assert_eq!(view.job.comments[0].status, ReviewCommentStatus::Pending);
    assert!(view.job.comments[0].hidden);

    assert!(manager.delete(&root, &id).await);
    assert!(manager.list_sessions(&root).is_empty());
}

#[tokio::test]
async fn prepends_the_configured_prefix_to_generated_comments() {
    let (_directory, root, changes) = fixture();
    let (base, _) = spawn_scripted_server(vec![sse_comments_and_finish()]).await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let rule = ReviewRule {
        comment_prefix: "[AI] ".to_owned(),
        ..ReviewRule::default()
    };
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            Some(rule),
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;
    assert_eq!(done.state, ReviewJobState::Done, "{:?}", done.error);
    assert_eq!(done.comments.len(), 1);
    assert_eq!(done.comments[0].body, "[AI] Looks fine");
}

#[tokio::test]
async fn live_settings_changes_update_the_comment_prefix() {
    let (_directory, root, changes) = fixture();
    let (base, _) = spawn_scripted_server(vec![
        sse_comments_and_finish(),
        sse_tool_calls(&[("call_2", "finish_batch", "{}")]),
    ])
    .await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    assert!(manager.set_comment_prefix(&id, "[AI] "));
    let done = wait_done(&manager, &id).await;
    assert_eq!(done.state, ReviewJobState::Done, "{:?}", done.error);
    assert_eq!(done.comments.len(), 1);
    assert_eq!(done.comments[0].body, "[AI] Looks fine");
}

#[tokio::test]
async fn pauses_and_resumes_at_the_saved_checkpoint() {
    let (_directory, root, changes) = fixture();
    let (base, _) = spawn_scripted_server(vec![
        sse_tool_calls(&[("call_2", "finish_batch", "{}")]),
        sse_tool_calls(&[("call_3", "finish_batch", "{}")]),
    ])
    .await;
    let sessions = root.join("sessions");
    let manager = ReviewManager::new(sessions.clone());
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(manager.pause(&id));
    for _ in 0..50 {
        if manager
            .status(&id)
            .is_some_and(|job| job.state == ReviewJobState::Paused)
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        manager.status(&id).map(|job| job.state),
        Some(ReviewJobState::Paused)
    );
    // A fresh manager (as after an app restart) rebuilds the job from disk.
    let restarted = ReviewManager::new(sessions);
    let resumed = restarted
        .resume(
            &root,
            &id,
            &provider,
            "",
            test_sandbox(&root),
            FunctionPlugins::default(),
        )
        .await
        .expect("resume from disk");
    assert_eq!(resumed.state, ReviewJobState::Running);
    let done = wait_done(&restarted, &id).await;
    assert_eq!(done.state, ReviewJobState::Done);
}

#[tokio::test]
async fn resumes_from_a_logged_step() {
    let (_directory, root, changes) = fixture();
    let (base, _) = spawn_scripted_server(vec![
        sse_tool_calls(&[(
            "call_1",
            "add_comment",
            r#"{"filePath":"a.txt","body":"Looks fine","severity":"info","newLine":1}"#,
        )]),
        sse_tool_calls(&[("call_2", "finish_batch", "{}")]),
        sse_tool_calls(&[("call_3", "finish_batch", "{}")]),
    ])
    .await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;
    assert_eq!(done.state, ReviewJobState::Done);
    assert_eq!(done.prompts.len(), 2);
    assert_eq!(done.comments.len(), 1);

    let resumed = manager
        .resume_at_step(
            &root,
            &id,
            0,
            &provider,
            "",
            test_sandbox(&root),
            FunctionPlugins::default(),
        )
        .await
        .expect("resume from step");
    assert_eq!(resumed.state, ReviewJobState::Running);
    let done = wait_done(&manager, &id).await;
    assert_eq!(done.state, ReviewJobState::Done);
    assert_eq!(done.comments.len(), 1, "comments survive a step resume");
    assert!(done.prompts.iter().any(|prompt| prompt.step == 1));
}

#[tokio::test]
async fn trace_keeps_the_full_tool_result() {
    let (_directory, root, mut changes) = fixture();
    std::fs::write(root.join("b.txt"), "alpha\nbeta\ngamma\n").expect("write");
    git(&root, &["add", "b.txt"]);
    git(&root, &["commit", "-m", "Add b"]);
    changes.diff_refs.head_sha = git(&root, &["rev-parse", "HEAD"]);
    let (base, _) = spawn_scripted_server(vec![
        sse_tool_calls(&[("call_1", "read_file", r#"{"path":"b.txt"}"#)]),
        sse_tool_calls(&[("call_2", "finish_batch", "{}")]),
    ])
    .await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;
    assert_eq!(done.state, ReviewJobState::Done);
    let trace = done
        .trace
        .iter()
        .find(|trace| trace.tool == "read_file")
        .expect("read_file trace");
    let full = manager
        .trace(&id, trace.index as usize)
        .expect("read_file step");
    assert_eq!(full.result, "1: alpha\n2: beta\n3: gamma\n4: ");
    assert_eq!(full.result_summary, "1: alpha");
}

#[test]
fn snapshots_the_review_system_prompt() {
    let (_directory, _root, changes) = fixture();
    let prompt = build_system_prompt(&ReviewRule::default(), &changes, &changes.files, 1, 1);
    insta::with_settings!({snapshot_path => "../snapshots"}, {
        insta::assert_snapshot!(prompt);
    });
}

#[test]
fn suggestion_instructions_appear_only_when_enabled() {
    let (_directory, _root, changes) = fixture();
    let plain = build_system_prompt(&ReviewRule::default(), &changes, &changes.files, 1, 1);
    assert!(!plain.contains("suggestionStartLine"));

    let rule = ReviewRule {
        suggest_changes: true,
        ..ReviewRule::default()
    };
    let enabled = build_system_prompt(&rule, &changes, &changes.files, 1, 1);
    assert!(enabled.contains("suggestionStartLine"));
    assert!(enabled.contains("several consecutive new-side lines"));
    assert!(enabled.contains("one suggestion across its whole range"));
}

#[test]
fn snapshots_the_stored_review_session() {
    let (_directory, _root, changes) = fixture();
    let session = StoredReviewSession {
        id: "revtest".to_owned(),
        repo_path: PathBuf::from("/tmp/repo"),
        created_at: 1,
        updated_at: 2,
        changes,
        rule: ReviewRule::default(),
        provider_id: Some("p1".to_owned()),
        model: None,
        budget: 4096,
        token_drift: 1.0,
        batches: vec![vec![0]],
        batch_index: 0,
        checkpoint: None,
        worktree: None,
        sandbox: None,
        trace: Vec::new(),
        job: ReviewJob {
            id: "revtest".to_owned(),
            instructions: String::new(),
            state: ReviewJobState::Paused,
            batch_index: 1,
            batch_total: 1,
            batch_step: 1,
            trace: Vec::new(),
            prompts: Vec::new(),
            llm_duration_ms: 0,
            comments: vec![ReviewComment {
                id: "c1".to_owned(),
                file_path: "a.txt".to_owned(),
                old_line: None,
                new_line: Some(1),
                severity: git_centola_types::ReviewSeverity::Warning,
                body: "Check this".to_owned(),
                suggestion: None,
                suggestion_start_line: None,
                status: ReviewCommentStatus::Pending,
                stage: ReviewCommentStage::Parsed,
                hidden: false,
                discussion_id: None,
                error: None,
            }],
            error: None,
            stalled_batch: None,
            context_usage: None,
        },
    };
    let stored = to_stored_session(&session).expect("stored");
    insta::with_settings!({snapshot_path => "../snapshots"}, {
        insta::assert_json_snapshot!(stored);
    });
}

#[test]
fn detects_loops_and_builds_nudges() {
    let calls = vec![
        ToolCall {
            id: "1".to_owned(),
            name: "read_file".to_owned(),
            args: json!({ "path": "a.txt" }),
        },
        ToolCall {
            id: "2".to_owned(),
            name: "git_log".to_owned(),
            args: json!({}),
        },
    ];
    assert_eq!(
        round_signature(&calls),
        "git_log\u{0}{}\u{1}read_file\u{0}{\"path\":\"a.txt\"}",
        "signature sorts by call"
    );
    assert!(looks_repeated(
        "the same words repeated over and over again",
        "the same words repeated over and over again"
    ));
    assert!(!looks_repeated("first finding", "a different finding"));
    assert!(nudge_message(true, 1).starts_with("You are repeating yourself"));
    assert!(nudge_message(false, 0).contains("not reported anything"));
    assert!(nudge_message(false, 2).contains("without calling finish_batch"));
}

#[test]
fn detects_periodic_round_loops() {
    let cycle = |signatures: &[&str]| -> VecDeque<String> {
        signatures.iter().map(|value| (*value).to_owned()).collect()
    };

    let repeats = MAX_REPEAT_ROUNDS + 1;
    let repeated = |block: &[&str]| -> VecDeque<String> {
        let mut values = Vec::new();
        for _ in 0..repeats {
            values.extend_from_slice(block);
        }
        cycle(&values)
    };

    assert!(repeats_cycle(&repeated(&["A"])));
    assert!(
        repeats_cycle(&repeated(&["A", "B"])),
        "an ABAB alternation is a loop even though no two consecutive rounds match"
    );
    assert!(repeats_cycle(&repeated(&["A", "B", "C"])));

    assert!(!repeats_cycle(&cycle(&["A", "B", "A", "B", "A"])));
    assert!(!repeats_cycle(&cycle(&[
        "A", "B", "C", "D", "A", "B", "C", "E"
    ])));
    assert!(!repeats_cycle(&cycle(&["A", "B", "A", "B", "A", "B"])));

    // Wandering cycles whose period exceeds MAX_REPEAT_PERIOD escape
    // repeats_cycle; the occurrence cap on the same window is what
    // stops them: the window holds MAX_REPEAT_PERIOD * (MAX_REPEAT_ROUNDS
    // + 1) = 12 signatures, so a period-4 cycle trips the cap on its
    // 13th round.
    let slow: VecDeque<String> = cycle(&["A", "B", "C", "D", "A", "B", "C", "D", "A"]);
    assert!(!repeats_cycle(&slow));
    assert_eq!(
        signature_occurrences(&slow),
        MAX_SIGNATURE_OCCURRENCES,
        "at the cap, not yet over it: the next three rounds trip it"
    );
    let mut caught = slow.clone();
    caught.push_back("B".to_owned());
    caught.push_back("C".to_owned());
    caught.push_back("D".to_owned());
    caught.push_back("A".to_owned());
    assert!(
        signature_occurrences(&caught) > MAX_SIGNATURE_OCCURRENCES,
        "a period that no repeats_cycle window covers is caught by the cap"
    );
    assert!(
        signature_occurrences(&cycle(&["A", "B", "C", "D", "E", "F"])) <= MAX_SIGNATURE_OCCURRENCES,
        "fresh signatures must not trip the occurrence cap"
    );
}

#[test]
fn request_tokens_count_the_tool_schema() {
    let messages = vec![ChatMessage {
        role: "user".to_owned(),
        content: "review this".to_owned(),
        tool_call_id: None,
        tool_calls: Vec::new(),
        images: Vec::new(),
    }];
    assert!(tools_tokens(false, &FunctionPlugins::default()) > 0);
    assert!(
        tools_tokens(true, &FunctionPlugins::default())
            > tools_tokens(false, &FunctionPlugins::default())
    );
    assert_eq!(
        request_tokens(&messages, false, &FunctionPlugins::default()),
        messages_tokens(&messages)
            + tools_tokens(false, &FunctionPlugins::default())
            + REQUEST_OVERHEAD_TOKENS
    );
    assert_eq!(
        request_tokens(&messages, true, &FunctionPlugins::default()),
        messages_tokens(&messages)
            + tools_tokens(true, &FunctionPlugins::default())
            + REQUEST_OVERHEAD_TOKENS
    );
}

#[test]
fn prunes_a_large_recent_tool_result() {
    let mut messages = vec![
        ChatMessage {
            role: "system".to_owned(),
            content: "rules".to_owned(),
            tool_call_id: None,
            tool_calls: Vec::new(),
            images: Vec::new(),
        },
        ChatMessage {
            role: "user".to_owned(),
            content: "review".to_owned(),
            tool_call_id: None,
            tool_calls: Vec::new(),
            images: Vec::new(),
        },
        ChatMessage {
            role: "assistant".to_owned(),
            content: String::new(),
            tool_call_id: None,
            tool_calls: vec![ToolCall {
                id: "call_1".to_owned(),
                name: "read_file".to_owned(),
                args: json!({ "path": "a.txt" }),
            }],
            images: Vec::new(),
        },
        ChatMessage {
            role: "tool".to_owned(),
            content: "x".repeat(100_000),
            tool_call_id: Some("call_1".to_owned()),
            tool_calls: Vec::new(),
            images: Vec::new(),
        },
    ];
    let budget = 500;
    assert!(messages_tokens(&messages) > budget);
    assert!(prune_messages(&mut messages, budget, 8192));
    assert!(messages_tokens(&messages) <= budget);
    assert!(messages[3].content.contains("condensed"));
}

#[tokio::test]
async fn retries_after_context_overflow_and_shrinks_the_prompt() {
    let (_directory, root, mut changes) = fixture();
    changes.files[0].diff = "x".repeat(40_000);
    let overflow = r#"{"error":{"code":400,"message":"request (9000 tokens) exceeds the available context size (8192 tokens), try increasing it","type":"exceed_context_size_error","n_prompt_tokens":9000,"n_ctx":8192}}"#.to_owned();
    let (base, bodies) = spawn_scripted_http_server(vec![
        (400, "application/json", overflow),
        (
            200,
            "text/event-stream",
            sse_tool_calls(&[("call_2", "finish_batch", "{}")]),
        ),
    ])
    .await;
    let manager = ReviewManager::new(root.join("sessions"));
    let mut provider = provider(&base);
    provider.context_window = 8192;
    provider.max_tokens = 512;
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let done = wait_done(&manager, &job.id).await;
    assert_eq!(done.state, ReviewJobState::Done, "{:?}", done.error);

    let bodies = bodies.lock_or_recover();
    assert!(bodies.len() >= 2, "expected an overflow retry");
    let first = messages_from_prompt(&bodies[0]).expect("first request");
    let second = messages_from_prompt(&bodies[1]).expect("second request");
    assert!(
        messages_tokens(&second) < messages_tokens(&first),
        "retry must shrink the prompt: {} -> {}",
        messages_tokens(&first),
        messages_tokens(&second)
    );
    let ceiling =
        provider.context_window as usize - provider.max_tokens as usize - SAFETY_MARGIN_TOKENS;
    assert!(
        messages_tokens(&second) + tools_tokens(false, &FunctionPlugins::default()) <= ceiling,
        "retry prompt {} + tools {} exceeds {ceiling}",
        messages_tokens(&second),
        tools_tokens(false, &FunctionPlugins::default())
    );
}

#[tokio::test]
async fn export_keeps_the_model_input_that_status_strips() {
    let (_directory, root, changes) = fixture();
    let (base, _) =
        spawn_scripted_server(vec![sse_tool_calls(&[("call_1", "finish_batch", "{}")])]).await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;
    assert_eq!(done.state, ReviewJobState::Done, "{:?}", done.error);

    let lean = manager.status(&id).expect("status");
    assert!(lean.prompts.iter().all(|prompt| prompt.text.is_empty()));

    let exported = manager.export(&id).expect("export");
    assert!(!exported.job.prompts.is_empty());
    assert!(
        exported
            .job
            .prompts
            .iter()
            .any(|prompt| !prompt.text.is_empty()),
        "export must include the model input text"
    );
}

#[tokio::test]
async fn reviewer_tools_operate_on_a_scratch_worktree() {
    let (_directory, root, changes) = fixture();
    let calls = sse_tool_calls(&[
        (
            "call_1",
            "write_file",
            r#"{"path":"scratch.txt","content":"hello\nworld\n"}"#,
        ),
        (
            "call_2",
            "edit_file",
            r#"{"path":"scratch.txt","old_string":"world","new_string":"review"}"#,
        ),
        ("call_3", "finish_batch", "{}"),
    ]);
    let (base, _) = spawn_scripted_server(vec![calls]).await;
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider(&base);
    let job = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            test_sandbox(&root),
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("start");
    let id = job.id.clone();
    let done = wait_done(&manager, &id).await;
    assert_eq!(done.state, ReviewJobState::Done, "{:?}", done.error);

    let stored = crate::agent::sessions::read(&root.join("sessions"), &id).expect("stored");
    let session = from_stored_session(&stored).expect("session");
    let worktree = session.worktree.expect("review worktree");
    assert_eq!(
        std::fs::read_to_string(worktree.root.join("scratch.txt")).expect("scratch file"),
        "hello\nreview\n"
    );
    assert!(
        worktree.branch.starts_with("centola/review-"),
        "branch was {}",
        worktree.branch
    );
    assert!(
        worktree
            .root
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("centola-review-")),
        "worktree was {}",
        worktree.root.display()
    );
    // The reviewed checkout is untouched.
    assert!(!root.join("scratch.txt").exists());

    let worktree_root = worktree.root.clone();
    assert!(manager.delete(&root, &id).await);
    assert!(
        !worktree_root.exists(),
        "deleting the session discards the worktree"
    );
}

#[tokio::test]
async fn required_sandbox_failure_discards_the_review_worktree() {
    let (_directory, root, changes) = fixture();
    let manager = ReviewManager::new(root.join("sessions"));
    let provider = provider("http://127.0.0.1:1");
    let parent = root.parent().expect("parent").to_path_buf();
    let config = ReviewSandboxConfig {
        enabled: true,
        dockerfile: String::new(),
        runtime: crate::agent::sandbox::SandboxRuntime::Docker,
        network_allowed: false,
        memory_mb: 4096,
        cpus: 2,
        tmpfs_mb: 512,
        gpu: false,
        docker_in_docker: false,
        vnc_enabled: false,
        exec_timeout_ms: 120_000,
        worktree_root: Some(parent.clone()),
        git_write: false,
    };
    let error = manager
        .start(
            root.clone(),
            changes,
            &provider,
            "",
            None,
            config,
            FunctionPlugins::default(),
            &CancellationToken::new(),
        )
        .await
        .expect_err("required sandbox must fail the review");
    assert!(error.to_string().contains("Dockerfile"), "{error}");
    let leaked = std::fs::read_dir(&parent)
        .expect("parent")
        .filter_map(Result::ok)
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("centola-review-")
        });
    assert!(
        !leaked,
        "worktree must be discarded when sandbox start fails"
    );
}

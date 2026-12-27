use super::*;
use crate::common::*;

#[tokio::test]
async fn deletes_tags() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);

    let home = tempfile::tempdir().expect("home");
    let mut backend = backend(home.path());
    let cancel = CancellationToken::new();
    let repo = repo_id(
        backend
            .execute(
                Command::OpenRepo {
                    path: fixture.root.clone(),
                },
                &cancel,
            )
            .await
            .expect("open"),
    );

    backend
        .execute(
            Command::CreateTag {
                repo,
                name: "v1".to_owned(),
                target: None,
            },
            &cancel,
        )
        .await
        .expect("create tag");

    let CommandResult::TagDeleted { name } = backend
        .execute(
            Command::DeleteTag {
                repo,
                name: "v1".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("delete tag")
    else {
        panic!("expected tag deleted");
    };
    assert_eq!(name, "v1");

    let CommandResult::Refs { refs } = backend
        .execute(Command::Refs { repo }, &cancel)
        .await
        .expect("refs")
    else {
        panic!("expected refs");
    };
    assert!(
        !refs
            .iter()
            .any(|item| item.kind == RefKind::Tag && item.name == "v1")
    );
}

#[tokio::test]
async fn resolves_a_conflict_by_choosing_a_side() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    git(&fixture.root, &["branch", "feature"]);
    git(&fixture.root, &["checkout", "feature"]);
    fixture.write("README.md", "feature\n");
    git(&fixture.root, &["commit", "-am", "Feature"]);
    git(&fixture.root, &["checkout", "main"]);
    fixture.write("README.md", "main\n");
    git(&fixture.root, &["commit", "-am", "Main"]);

    let home = tempfile::tempdir().expect("home");
    let mut backend = backend(home.path());
    let cancel = CancellationToken::new();
    let repo = repo_id(
        backend
            .execute(
                Command::OpenRepo {
                    path: fixture.root.clone(),
                },
                &cancel,
            )
            .await
            .expect("open"),
    );

    backend
        .execute(
            Command::MergeBranch {
                repo,
                branch: "feature".to_owned(),
                no_ff: true,
            },
            &cancel,
        )
        .await
        .expect_err("merge must conflict");

    let CommandResult::ConflictSideResolved { path } = backend
        .execute(
            Command::ResolveConflictSide {
                repo,
                path: "README.md".to_owned(),
                side: git_centola_types::ConflictResolution::Ours,
            },
            &cancel,
        )
        .await
        .expect("resolve ours")
    else {
        panic!("expected conflict side resolved");
    };
    assert_eq!(path, "README.md");
    assert_eq!(
        fs::read_to_string(fixture.root.join("README.md")).expect("read"),
        "main\n"
    );

    let CommandResult::Conflicts { conflicts } = backend
        .execute(Command::Conflicts { repo }, &cancel)
        .await
        .expect("conflicts")
    else {
        panic!("expected conflicts");
    };
    assert!(conflicts.is_empty());
}

/// Spawn an OpenAI-compatible endpoint that returns the scripted tool calls in
/// order and repeats the last one.
async fn spawn_agent_server(responses: Vec<serde_json::Value>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let mut index = 0usize;
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = vec![0u8; 1 << 20];
            let _ = socket.read(&mut buffer).await;
            let body = responses
                .get(index)
                .or_else(|| responses.last())
                .cloned()
                .unwrap_or_else(|| {
                    serde_json::json!({
                        "choices": [{
                            "message": {
                                "content": "",
                                "tool_calls": [{
                                    "id": "call_x",
                                    "type": "function",
                                    "function": { "name": "finish", "arguments": "{\"summary\":\"done\"}" }
                                }]
                            }
                        }],
                        "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
                    })
                })
                .to_string();
            index += 1;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    format!("http://{address}")
}

fn agent_tool_calls(calls: Vec<(&str, serde_json::Value)>) -> serde_json::Value {
    let calls: Vec<serde_json::Value> = calls
        .into_iter()
        .enumerate()
        .map(|(index, (name, args))| {
            serde_json::json!({
                "id": format!("call_{index}"),
                "type": "function",
                "function": { "name": name, "arguments": args.to_string() }
            })
        })
        .collect();
    serde_json::json!({
        "choices": [{
            "message": { "content": "", "tool_calls": calls },
            "finish_reason": "tool_calls"
        }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
    })
}

/// StartAgentJob with fix_conflicts resolves every conflicted file of an
/// interrupted cherry-pick in the repository's own checkout and continues it.
#[tokio::test]
async fn fixes_a_conflicted_cherry_pick_with_a_live_coder_session() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "base a\n");
    fixture.write("b.txt", "base b\n");
    git(&fixture.root, &["add", "a.txt", "b.txt"]);
    git(&fixture.root, &["commit", "-m", "Base"]);

    git(&fixture.root, &["checkout", "-q", "-b", "feature"]);
    fixture.write("a.txt", "feature a\n");
    fixture.write("b.txt", "feature b\n");
    git(&fixture.root, &["add", "a.txt", "b.txt"]);
    git(&fixture.root, &["commit", "-m", "Feature"]);
    let feature_id = String::from_utf8(git(&fixture.root, &["rev-parse", "HEAD"]).stdout)
        .expect("utf8")
        .trim()
        .to_owned();

    git(&fixture.root, &["checkout", "-q", "main"]);
    fixture.write("a.txt", "main a\n");
    fixture.write("b.txt", "main b\n");
    git(&fixture.root, &["add", "a.txt", "b.txt"]);
    git(&fixture.root, &["commit", "-m", "Main"]);

    let home = tempfile::tempdir().expect("home");
    let mut backend = backend(home.path());
    let cancel = CancellationToken::new();
    let repo = repo_id(
        backend
            .execute(
                Command::OpenRepo {
                    path: fixture.root.clone(),
                },
                &cancel,
            )
            .await
            .expect("open"),
    );
    backend
        .execute(
            Command::CherryPick {
                repo,
                id: feature_id,
                mainline: None,
                record: false,
            },
            &cancel,
        )
        .await
        .expect_err("cherry-pick must conflict");

    let CommandResult::Conflicts { conflicts } = backend
        .execute(Command::Conflicts { repo }, &cancel)
        .await
        .expect("conflicts")
    else {
        panic!("expected conflicts");
    };
    assert_eq!(conflicts.len(), 2, "{conflicts:?}");

    let base = spawn_agent_server(vec![
        agent_tool_calls(vec![
            (
                "write_file",
                serde_json::json!({ "path": "a.txt", "content": "merged a\n" }),
            ),
            (
                "write_file",
                serde_json::json!({ "path": "b.txt", "content": "merged b\n" }),
            ),
        ]),
        agent_tool_calls(vec![("continue_operation", serde_json::json!({}))]),
        agent_tool_calls(vec![(
            "finish",
            serde_json::json!({ "summary": "resolved" }),
        )]),
    ])
    .await;
    backend
        .execute(
            Command::UpdateSettings {
                patch: Box::new(git_centola_types::SettingsPatch {
                    ai: Some(git_centola_types::AiSettingsPatch {
                        enabled: None,
                        providers: Some(vec![git_centola_types::ProviderPatch {
                            id: Some("p1".to_owned()),
                            name: Some("Test".to_owned()),
                            base_url: Some(format!("{base}/v1")),
                            models: Some(vec![git_centola_types::ProviderModel {
                                id: "test-model".to_owned(),
                                context_window: 8192,
                                max_tokens: 512,
                                tool_result_chars: 0,
                            }]),
                            ..git_centola_types::ProviderPatch::default()
                        }]),
                        preferred_model: Some(Some(git_centola_types::ModelRef {
                            provider_id: "p1".to_owned(),
                            model_id: "test-model".to_owned(),
                        })),
                    }),
                    ..git_centola_types::SettingsPatch::default()
                }),
            },
            &cancel,
        )
        .await
        .expect("settings");

    let CommandResult::AgentStarted { job } = backend
        .execute(
            Command::StartAgentJob {
                repo,
                mode: git_centola_types::AgentTaskMode::Build,
                task: String::new(),
                images: Vec::new(),
                base_ref: None,
                provider_id: None,
                model: None,
                network_allowed: Some(false),
                test_command: None,
                merge_on_finish: false,
                fix_conflicts: true,
                main_worktree: true,
            },
            &cancel,
        )
        .await
        .expect("start conflict fix")
    else {
        panic!("expected agent started");
    };
    // The task names both conflicted files and the operation so the session
    // knows exactly what to resolve and how to finish it.
    assert!(job.title.contains("cherry-pick"), "{}", job.title);
    assert!(job.title.contains("a.txt"), "{}", job.title);
    assert!(job.title.contains("b.txt"), "{}", job.title);

    let mut finished = job;
    for _ in 0..200 {
        let CommandResult::AgentStatus { job } = backend
            .execute(
                Command::AgentStatus {
                    repo,
                    job_id: finished.id.clone(),
                },
                &cancel,
            )
            .await
            .expect("status")
        else {
            panic!("expected agent status");
        };
        finished = job;
        match finished.state {
            git_centola_types::AgentJobState::Done { .. }
            | git_centola_types::AgentJobState::Failed { .. } => break,
            _ => tokio::time::sleep(Duration::from_millis(25)).await,
        }
    }
    assert!(
        matches!(
            finished.state,
            git_centola_types::AgentJobState::Done { .. }
        ),
        "{finished:?}"
    );

    assert_eq!(
        fs::read_to_string(fixture.root.join("a.txt")).expect("a"),
        "merged a\n"
    );
    assert_eq!(
        fs::read_to_string(fixture.root.join("b.txt")).expect("b"),
        "merged b\n"
    );
    let CommandResult::Conflicts { conflicts } = backend
        .execute(Command::Conflicts { repo }, &cancel)
        .await
        .expect("conflicts")
    else {
        panic!("expected conflicts");
    };
    assert!(conflicts.is_empty());
    let subject = String::from_utf8(git(&fixture.root, &["log", "-1", "--format=%s"]).stdout)
        .expect("utf8")
        .trim()
        .to_owned();
    assert_eq!(subject, "Feature");
    let status = String::from_utf8(git(&fixture.root, &["status", "--porcelain"]).stdout)
        .expect("utf8")
        .trim()
        .to_owned();
    assert!(status.is_empty(), "worktree must be clean: {status}");
}

/// `fix_conflicts` with nothing in progress is rejected.
#[tokio::test]
async fn fix_conflicts_requires_an_operation_in_progress() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);

    let home = tempfile::tempdir().expect("home");
    let mut backend = backend(home.path());
    let cancel = CancellationToken::new();
    let repo = repo_id(
        backend
            .execute(
                Command::OpenRepo {
                    path: fixture.root.clone(),
                },
                &cancel,
            )
            .await
            .expect("open"),
    );

    let error = backend
        .execute(
            Command::StartAgentJob {
                repo,
                mode: git_centola_types::AgentTaskMode::Build,
                task: String::new(),
                images: Vec::new(),
                base_ref: None,
                provider_id: None,
                model: None,
                network_allowed: Some(false),
                test_command: None,
                merge_on_finish: false,
                fix_conflicts: true,
                main_worktree: true,
            },
            &cancel,
        )
        .await
        .expect_err("no operation in progress");
    assert!(
        error
            .to_string()
            .contains("no merge, rebase, cherry-pick, or revert"),
        "{error}"
    );
}

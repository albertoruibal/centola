use super::*;
use crate::common::*;

async fn spawn_review_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 65536];
                let _ = socket.read(&mut buffer).await;
                let body = serde_json::json!({
                    "choices": [{
                        "message": {
                            "content": "",
                            "tool_calls": [{
                                "id": "call_1",
                                "type": "function",
                                "function": { "name": "finish_batch", "arguments": "{}" }
                            }]
                        }
                    }]
                })
                .to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });
    format!("http://{address}")
}

#[tokio::test]
async fn runs_pauses_and_inspects_a_review_through_commands() {
    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Initial commit"]);

    let home = tempfile::tempdir().expect("home");
    let mut backend = backend(home.path());
    backend.set_review_sandbox_enabled(false);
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
    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 1 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    let head = commits[0].id.clone();

    let base = spawn_review_server().await;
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

    let CommandResult::ReviewStartedWithChanges { job, changes } = backend
        .execute(
            Command::StartCommitReview {
                repo,
                hash: head.clone(),
                provider_id: None,
                model: None,
                rule: None,
            },
            &cancel,
        )
        .await
        .expect("start review")
    else {
        panic!("expected review started");
    };
    assert_eq!(
        changes.commit.as_ref().map(|commit| commit.hash.clone()),
        Some(head.clone())
    );
    let id = job.id.clone();

    let mut status = job;
    for _ in 0..100 {
        let CommandResult::ReviewStatus { job } = backend
            .execute(
                Command::ReviewStatus {
                    repo,
                    job_id: id.clone(),
                },
                &cancel,
            )
            .await
            .expect("status")
        else {
            panic!("expected review status");
        };
        status = job;
        if status.state != git_centola_types::ReviewJobState::Running {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(status.state, git_centola_types::ReviewJobState::Done);
    assert_eq!(status.prompts.len(), 1);

    let CommandResult::ReviewLog { prompt } = backend
        .execute(
            Command::ReviewLog {
                repo,
                job_id: id.clone(),
                index: 0,
            },
            &cancel,
        )
        .await
        .expect("log")
    else {
        panic!("expected review log");
    };
    assert!(prompt.text.contains("\"tools\""));

    let CommandResult::ReviewSessions { sessions } = backend
        .execute(Command::ListReviewSessions { repo }, &cancel)
        .await
        .expect("sessions")
    else {
        panic!("expected sessions");
    };
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, id);

    let CommandResult::SavedSessions { sessions } = backend
        .execute(Command::ListSavedSessions { repo }, &cancel)
        .await
        .expect("saved sessions")
    else {
        panic!("expected saved sessions");
    };
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, id);
    assert_eq!(sessions[0].kind, git_centola_types::SessionKind::Reviewer);

    let CommandResult::ReviewSessionLoaded { view } = backend
        .execute(
            Command::LoadReviewSession {
                repo,
                session_id: id.clone(),
            },
            &cancel,
        )
        .await
        .expect("load session")
    else {
        panic!("expected session");
    };
    assert_eq!(view.job.state, git_centola_types::ReviewJobState::Done);

    let CommandResult::ReviewPaused { paused } = backend
        .execute(
            Command::PauseReview {
                repo,
                job_id: id.clone(),
            },
            &cancel,
        )
        .await
        .expect("pause")
    else {
        panic!("expected pause result");
    };
    assert!(!paused, "a finished review cannot be paused");

    let error = backend
        .execute(
            Command::PostReviewComments {
                repo,
                iid: 0,
                comments: Vec::new(),
                diff_refs: git_centola_types::DiffRefs {
                    base_sha: String::new(),
                    head_sha: head,
                    start_sha: String::new(),
                },
                forge: None,
            },
            &cancel,
        )
        .await
        .expect_err("local commit reviews cannot post");
    assert!(error.to_string().contains("Missing request number"));

    let CommandResult::SavedSessionDeleted {
        id: deleted_id,
        deleted,
    } = backend
        .execute(
            Command::DeleteSavedSession {
                repo,
                id: id.clone(),
            },
            &cancel,
        )
        .await
        .expect("delete saved session")
    else {
        panic!("expected delete");
    };
    assert!(deleted);
    assert_eq!(deleted_id, id);
    let CommandResult::SavedSessions { sessions } = backend
        .execute(Command::ListSavedSessions { repo }, &cancel)
        .await
        .expect("saved sessions after delete")
    else {
        panic!("expected saved sessions");
    };
    assert!(sessions.is_empty());
}

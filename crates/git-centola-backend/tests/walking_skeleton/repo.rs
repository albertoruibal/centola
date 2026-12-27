use super::*;
use crate::common::*;

#[tokio::test]
async fn opens_inspects_and_reports_activity() {
    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Initial commit"]);
    fixture.write("README.md", "hello\nsecond\n");
    git(&fixture.root, &["commit", "-am", "Second commit"]);
    git(&fixture.root, &["branch", "feature"]);
    git(&fixture.root, &["tag", "v1.0.0"]);
    fixture.write("README.md", "hello\nsecond\nstashed\n");
    git(&fixture.root, &["stash", "push", "-m", "WIP fixture"]);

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

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!(status.branch.as_deref(), Some("main"));
    assert!(status.clean);

    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].summary, "Second commit");
    assert!(commits[0].refs.iter().any(|name| name.contains("main")));
    let head = commits[0].id.clone();

    let CommandResult::CommitDetails { details } = backend
        .execute(
            Command::CommitDetails {
                repo,
                id: head.clone(),
            },
            &cancel,
        )
        .await
        .expect("commit details")
    else {
        panic!("expected commit details");
    };
    assert_eq!(details.commit.id, head);
    assert_eq!(details.message, "Second commit");
    assert_eq!(details.files.len(), 1);
    assert_eq!(details.files[0].path, "README.md");
    assert_eq!(details.files[0].additions, 1);

    let CommandResult::Diff { path, patch } = backend
        .execute(
            Command::Diff {
                repo,
                id: head,
                path: "README.md".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("diff")
    else {
        panic!("expected diff");
    };
    assert_eq!(path, "README.md");
    assert!(patch.contains("+second"));

    let CommandResult::Refs { refs } = backend
        .execute(Command::Refs { repo }, &cancel)
        .await
        .expect("refs")
    else {
        panic!("expected refs");
    };
    assert!(
        refs.iter()
            .any(|item| item.kind == RefKind::Branch && item.name == "feature")
    );
    assert!(
        refs.iter()
            .any(|item| item.kind == RefKind::Tag && item.name == "v1.0.0")
    );

    let CommandResult::Stashes { stashes } = backend
        .execute(Command::Stashes { repo }, &cancel)
        .await
        .expect("stashes")
    else {
        panic!("expected stashes");
    };
    assert_eq!(stashes.len(), 1);
    assert!(stashes[0].message.contains("WIP fixture"));

    let stash = stashes[0].clone();
    let CommandResult::CommitDetails { details } = backend
        .execute(
            Command::CommitDetails {
                repo,
                id: stash.id.clone(),
            },
            &cancel,
        )
        .await
        .expect("stash details")
    else {
        panic!("expected stash details");
    };
    assert_eq!(details.commit.id, stash.id);
    assert!(details.files.iter().any(|file| file.path == "README.md"));

    let CommandResult::Diff { path, patch } = backend
        .execute(
            Command::Diff {
                repo,
                id: stash.id,
                path: "README.md".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("stash diff")
    else {
        panic!("expected stash diff");
    };
    assert_eq!(path, "README.md");
    assert!(patch.contains("+stashed"));
    assert!(!patch.contains("diff --cc"));

    let event = backend
        .handle(
            CommandEnvelope::new(RequestId(7), Command::Status { repo }),
            &cancel,
        )
        .await;
    assert!(matches!(event, Event::CommandCompleted { .. }));
    let activity = backend.activity().snapshot();
    let last = activity.last.expect("last");
    assert_eq!(last.command, "status");
    assert_eq!(last.success, Some(true));

    let event = backend
        .handle(
            CommandEnvelope::new(RequestId(8), Command::Activity),
            &cancel,
        )
        .await;
    assert!(matches!(
        event,
        Event::CommandCompleted {
            result: CommandResult::Activity { .. },
            ..
        }
    ));
    let activity = backend.activity().snapshot();
    assert!(activity.running.is_none());
    assert_eq!(
        activity.last.expect("last").command,
        "status",
        "polling activity must not replace the last real command"
    );
}

#[tokio::test]
async fn status_does_not_rewrite_the_index() {
    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Initial commit"]);
    fixture.write("README.md", "hello\nsecond\n");

    let index = fixture.root.join(".git/index");
    let old = SystemTime::now() - Duration::from_secs(3600);
    fs::OpenOptions::new()
        .write(true)
        .open(&index)
        .expect("index")
        .set_modified(old)
        .expect("set index mtime");
    let before = fs::metadata(&index)
        .expect("index metadata")
        .modified()
        .expect("mtime");

    let cancel = CancellationToken::new();
    git_centola_backend::repo::status(&fixture.root, &cancel)
        .await
        .expect("status");

    let after = fs::metadata(&index)
        .expect("index metadata")
        .modified()
        .expect("mtime");
    assert_eq!(after, before, "status must not refresh the index");
}

#[tokio::test]
async fn status_reports_worktree_line_counts() {
    let fixture = Fixture::new();
    fixture.write("README.md", "one\ntwo\nthree\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Initial commit"]);
    fixture.write("README.md", "one\nchanged\nthree\nfour\n");
    fixture.write("notes.txt", "alpha\nbeta\n");
    fixture.write("staged.txt", "new file\n");
    fixture.write("image.bin", "abc\0def");
    git(&fixture.root, &["add", "staged.txt"]);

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
    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };

    let file = |path: &str| {
        status
            .files
            .iter()
            .find(|file| file.path == path)
            .unwrap_or_else(|| panic!("{path} missing"))
    };
    let readme = file("README.md");
    assert_eq!(
        (readme.additions, readme.deletions, readme.binary),
        (2, 1, false)
    );
    let notes = file("notes.txt");
    assert_eq!(
        (notes.additions, notes.deletions, notes.binary),
        (2, 0, false)
    );
    let staged = file("staged.txt");
    assert_eq!(
        (staged.additions, staged.deletions, staged.binary),
        (1, 0, false)
    );
    let image = file("image.bin");
    assert_eq!(
        (image.additions, image.deletions, image.binary),
        (0, 0, true)
    );
}

#[tokio::test]
async fn log_includes_commits_from_diverged_branches() {
    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Initial commit"]);
    git(&fixture.root, &["checkout", "-b", "feature"]);
    fixture.write("feature.txt", "feature\n");
    git(&fixture.root, &["add", "feature.txt"]);
    git(&fixture.root, &["commit", "-m", "Feature work"]);
    git(&fixture.root, &["checkout", "main"]);
    fixture.write("main.txt", "main\n");
    git(&fixture.root, &["add", "main.txt"]);
    git(&fixture.root, &["commit", "-m", "Main work"]);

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

    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };

    assert!(
        commits
            .iter()
            .any(|commit| commit.summary == "Feature work")
    );
    assert!(commits.iter().any(|commit| commit.summary == "Main work"));
    assert!(commits.iter().any(|commit| {
        commit.summary == "Feature work"
            && commit.refs.iter().any(|name| name == "refs/heads/feature")
    }));
}

#[tokio::test]
async fn log_ignores_commits_only_reachable_from_internal_refs() {
    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Initial commit"]);
    git(&fixture.root, &["checkout", "-b", "rewritten-away"]);
    fixture.write("lost.txt", "lost\n");
    git(&fixture.root, &["add", "lost.txt"]);
    git(&fixture.root, &["commit", "-m", "Rewritten away"]);
    let lost = rev(&fixture.root, "HEAD");
    git(&fixture.root, &["checkout", "main"]);
    git(&fixture.root, &["branch", "-D", "rewritten-away"]);
    git(
        &fixture.root,
        &["update-ref", "refs/original/refs/heads/main", &lost],
    );
    fixture.write("main.txt", "main\n");
    git(&fixture.root, &["add", "main.txt"]);
    git(&fixture.root, &["commit", "-m", "Main work"]);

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

    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };

    assert!(commits.iter().any(|commit| commit.summary == "Main work"));
    assert!(
        !commits
            .iter()
            .any(|commit| commit.summary == "Rewritten away")
    );
}

#[tokio::test]
async fn pages_through_log_history() {
    let fixture = Fixture::new();
    fixture.write("README.md", "one\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "One"]);
    fixture.write("README.md", "two\n");
    git(&fixture.root, &["commit", "-am", "Two"]);
    fixture.write("README.md", "three\n");
    git(&fixture.root, &["commit", "-am", "Three"]);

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

    let CommandResult::LogPage {
        commits,
        skip,
        done,
    } = backend
        .execute(
            Command::LogPage {
                repo,
                skip: 0,
                limit: 2,
            },
            &cancel,
        )
        .await
        .expect("first page")
    else {
        panic!("expected log page");
    };
    assert_eq!(skip, 0);
    assert_eq!(commits.len(), 2);
    assert!(!done);

    let first_ids: Vec<_> = commits.iter().map(|commit| commit.id.clone()).collect();
    let CommandResult::LogPage {
        commits,
        skip,
        done,
    } = backend
        .execute(
            Command::LogPage {
                repo,
                skip: 2,
                limit: 2,
            },
            &cancel,
        )
        .await
        .expect("second page")
    else {
        panic!("expected log page");
    };
    assert_eq!(skip, 2);
    assert_eq!(commits.len(), 1);
    assert!(done);
    assert_eq!(commits[0].summary, "One");
    assert!(commits.iter().all(|commit| !first_ids.contains(&commit.id)));
}

#[tokio::test]
async fn initializes_and_opens_repository() {
    let home = tempfile::tempdir().expect("home");
    let mut backend = backend(home.path());
    let cancel = CancellationToken::new();
    let workspace = tempfile::tempdir().expect("workspace");
    let path = workspace.path().join("new-repo");

    let CommandResult::RepoOpened { repo } = backend
        .execute(Command::InitRepo { path: path.clone() }, &cancel)
        .await
        .expect("init repo")
    else {
        panic!("expected opened repo");
    };

    assert!(path.join(".git").is_dir());
    assert!(same_path(&repo.path, &path));
    assert_eq!(repo.name, "new-repo");

    let CommandResult::Log { commits } = backend
        .execute(
            Command::Log {
                repo: repo.id,
                limit: 10,
            },
            &cancel,
        )
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    assert!(commits.is_empty());

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo: repo.id }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert!(status.clean);
    assert!(status.branch.is_some());
}

/// A repo with a running agent session cannot be closed; cancelling the
/// session unblocks the close and tears down the live job.
#[tokio::test]
async fn refuses_to_close_a_repo_with_an_active_agent_session() {
    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Initial commit"]);

    // An endpoint that accepts the request and never answers, so the agent
    // session stays running until it is cancelled.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let mut sockets = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            sockets.push(socket);
        }
    });

    let home = tempfile::tempdir().expect("home");
    let mut backend = backend(home.path());
    let cancel = CancellationToken::new();
    backend
        .execute(
            Command::UpdateSettings {
                patch: Box::new(git_centola_types::SettingsPatch {
                    ai: Some(git_centola_types::AiSettingsPatch {
                        enabled: None,
                        providers: Some(vec![git_centola_types::ProviderPatch {
                            id: Some("p1".to_owned()),
                            name: Some("Test".to_owned()),
                            base_url: Some(format!("http://{address}/v1")),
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
    let CommandResult::AgentStarted { job } = backend
        .execute(
            Command::StartAgentJob {
                repo,
                mode: git_centola_types::AgentTaskMode::Ask,
                task: "describe the project".to_owned(),
                images: Vec::new(),
                base_ref: None,
                provider_id: None,
                model: None,
                network_allowed: Some(false),
                test_command: None,
                merge_on_finish: false,
                fix_conflicts: false,
                main_worktree: false,
            },
            &cancel,
        )
        .await
        .expect("start agent")
    else {
        panic!("expected agent started");
    };

    let error = backend
        .execute(Command::CloseRepo { repo }, &cancel)
        .await
        .expect_err("closing must be refused while the session is active");
    assert!(
        error.to_string().contains("still active"),
        "unexpected error: {error}"
    );
    assert!(
        backend
            .execute(Command::RepoInfo { repo }, &cancel)
            .await
            .is_ok(),
        "the repository must stay registered"
    );

    backend
        .execute(
            Command::CancelAgent {
                repo,
                job_id: job.id.clone(),
            },
            &cancel,
        )
        .await
        .expect("cancel agent");
    backend
        .execute(Command::CloseRepo { repo }, &cancel)
        .await
        .expect("close after cancelling");
    assert!(
        backend
            .execute(Command::RepoInfo { repo }, &cancel)
            .await
            .is_err(),
        "the repository must be forgotten"
    );
}

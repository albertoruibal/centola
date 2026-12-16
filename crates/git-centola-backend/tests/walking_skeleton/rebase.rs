use super::*;
use crate::common::*;

#[tokio::test]
async fn rebases_onto_an_upstream() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    git(&fixture.root, &["branch", "feature"]);
    git(&fixture.root, &["checkout", "feature"]);
    fixture.write("feature.txt", "feature\n");
    git(&fixture.root, &["add", "feature.txt"]);
    git(&fixture.root, &["commit", "-m", "Feature"]);
    git(&fixture.root, &["checkout", "main"]);
    fixture.write("main.txt", "main\n");
    git(&fixture.root, &["add", "main.txt"]);
    git(&fixture.root, &["commit", "-m", "Main"]);
    git(&fixture.root, &["checkout", "feature"]);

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

    let CommandResult::RebaseStarted { upstream } = backend
        .execute(
            Command::Rebase {
                repo,
                upstream: "main".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("rebase")
    else {
        panic!("expected rebase started");
    };
    assert_eq!(upstream, "main");

    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    assert_eq!(commits.len(), 3);
    assert_eq!(commits[0].summary, "Feature");
    assert_eq!(commits[1].summary, "Main");
    assert_eq!(commits[0].parents, vec![commits[1].id.clone()]);

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!(status.branch.as_deref(), Some("feature"));
    assert_eq!(status.operation, None);
    assert!(status.clean);
}

#[tokio::test]
async fn continues_a_conflicting_rebase_after_resolution() {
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
    git(&fixture.root, &["checkout", "feature"]);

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
            Command::Rebase {
                repo,
                upstream: "main".to_owned(),
            },
            &cancel,
        )
        .await
        .expect_err("rebase must conflict");

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!(status.operation, Some(OperationKind::Rebase));

    let CommandResult::ConflictSides { sides } = backend
        .execute(
            Command::ConflictSides {
                repo,
                path: "README.md".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("conflict sides")
    else {
        panic!("expected conflict sides");
    };
    assert_eq!(sides.base.as_deref(), Some("base\n"));
    assert!(sides.ours.is_some());
    assert!(sides.theirs.is_some());

    backend
        .execute(
            Command::ResolveConflict {
                repo,
                path: "README.md".to_owned(),
                content: "resolved\n".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("resolve");
    let CommandResult::OperationContinued { operation } = backend
        .execute(Command::ContinueOperation { repo }, &cancel)
        .await
        .expect("continue")
    else {
        panic!("expected operation continued");
    };
    assert_eq!(operation, OperationKind::Rebase);

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!(status.operation, None);
    assert_eq!(status.branch.as_deref(), Some("feature"));
    assert!(status.clean);
}

#[tokio::test]
async fn continues_a_conflicting_rebase_with_comment_like_message() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    git(&fixture.root, &["branch", "feature"]);
    git(&fixture.root, &["checkout", "feature"]);
    fixture.write("README.md", "feature\n");
    git(&fixture.root, &["commit", "-am", "#123 Feature"]);
    git(&fixture.root, &["checkout", "main"]);
    fixture.write("README.md", "main\n");
    git(&fixture.root, &["commit", "-am", "Main"]);
    git(&fixture.root, &["checkout", "feature"]);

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
            Command::Rebase {
                repo,
                upstream: "main".to_owned(),
            },
            &cancel,
        )
        .await
        .expect_err("rebase must conflict");

    backend
        .execute(
            Command::ResolveConflict {
                repo,
                path: "README.md".to_owned(),
                content: "resolved\n".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("resolve");
    backend
        .execute(Command::ContinueOperation { repo }, &cancel)
        .await
        .expect("continue");

    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    assert_eq!(commits[0].summary, "#123 Feature");
}

#[tokio::test]
async fn interactive_rebase_keeps_message_files_while_paused() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "base\n");
    git(&fixture.root, &["add", "a.txt"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    git(&fixture.root, &["checkout", "-b", "feature"]);
    fixture.write("a.txt", "feature\n");
    git(&fixture.root, &["commit", "-am", "Feature"]);
    let feature_id = String::from_utf8(git(&fixture.root, &["rev-parse", "HEAD"]).stdout)
        .expect("utf8")
        .trim()
        .to_owned();
    git(&fixture.root, &["checkout", "main"]);
    fixture.write("a.txt", "main\n");
    git(&fixture.root, &["commit", "-am", "Main"]);
    git(&fixture.root, &["checkout", "feature"]);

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

    let result = backend
        .execute(
            Command::ExecuteRebase {
                repo,
                onto: "main".to_owned(),
                items: vec![git_centola_types::RebaseTodoItem {
                    hash: feature_id,
                    subject: "Feature".to_owned(),
                    author: String::new(),
                    timestamp: 0,
                    action: git_centola_types::RebaseAction::Reword,
                    message: Some("reworded".to_owned()),
                }],
            },
            &cancel,
        )
        .await;
    assert!(result.is_err(), "rebase should stop on conflict");

    let git_dir = fixture.root.join(".git");
    let rebase_dir = fs::read_dir(&git_dir)
        .expect("git dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("centola-rebase-"))
        })
        .expect("rebase helper dir");
    assert!(
        rebase_dir.join("msg-0").is_file(),
        "reword message must survive the paused rebase"
    );

    fixture.write("a.txt", "resolved\n");
    git(&fixture.root, &["add", "a.txt"]);
    backend
        .execute(Command::ContinueOperation { repo }, &cancel)
        .await
        .expect("continue");

    let subject =
        String::from_utf8(git(&fixture.root, &["log", "-1", "--pretty=%s"]).stdout).expect("utf8");
    assert_eq!(subject.trim(), "reworded");
    assert!(
        !fs::read_dir(&git_dir)
            .expect("git dir")
            .filter_map(Result::ok)
            .any(|entry| entry
                .file_name()
                .to_string_lossy()
                .starts_with("centola-rebase-")),
        "helper dir should be cleaned after the rebase finishes"
    );
}

#[tokio::test]
async fn skips_a_conflicting_rebase_commit() {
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
    git(&fixture.root, &["checkout", "feature"]);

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
            Command::Rebase {
                repo,
                upstream: "main".to_owned(),
            },
            &cancel,
        )
        .await
        .expect_err("rebase must conflict");

    let CommandResult::OperationSkipped { operation } = backend
        .execute(Command::SkipOperation { repo }, &cancel)
        .await
        .expect("skip")
    else {
        panic!("expected operation skipped");
    };
    assert_eq!(operation, OperationKind::Rebase);

    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    assert_eq!(commits[0].summary, "Main");
    assert!(!commits.iter().any(|commit| commit.summary == "Feature"));

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!(status.operation, None);
    assert!(status.clean);
}

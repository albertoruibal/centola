use super::*;
use crate::common::*;

#[tokio::test]
async fn plans_and_executes_an_interactive_rebase() {
    let fixture = Fixture::new();
    fixture.write("base.txt", "base\n");
    git(&fixture.root, &["add", "base.txt"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    for (file, message) in [
        ("a.txt", "A"),
        ("b.txt", "B"),
        ("c.txt", "C"),
        ("d.txt", "D"),
    ] {
        fixture.write(file, &format!("{message}\n"));
        git(&fixture.root, &["add", file]);
        git(&fixture.root, &["commit", "-m", message]);
    }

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

    let CommandResult::RebasePlan { plan } = backend
        .execute(
            Command::RebasePlan {
                repo,
                onto: "HEAD~4".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("rebase plan")
    else {
        panic!("expected rebase plan");
    };
    assert_eq!(plan.items.len(), 4);
    assert_eq!(
        plan.items
            .iter()
            .map(|item| item.subject.as_str())
            .collect::<Vec<_>>(),
        vec!["A", "B", "C", "D"]
    );

    let todo = vec![
        git_centola_types::RebaseTodoItem {
            hash: plan.items[0].hash.clone(),
            subject: plan.items[0].subject.clone(),
            author: plan.items[0].author.clone(),
            timestamp: plan.items[0].timestamp,
            action: git_centola_types::RebaseAction::Reword,
            message: Some("A reworded".to_owned()),
        },
        git_centola_types::RebaseTodoItem {
            hash: plan.items[1].hash.clone(),
            subject: plan.items[1].subject.clone(),
            author: plan.items[1].author.clone(),
            timestamp: plan.items[1].timestamp,
            action: git_centola_types::RebaseAction::Squash,
            message: Some("B squashed".to_owned()),
        },
        git_centola_types::RebaseTodoItem {
            hash: plan.items[2].hash.clone(),
            subject: plan.items[2].subject.clone(),
            author: plan.items[2].author.clone(),
            timestamp: plan.items[2].timestamp,
            action: git_centola_types::RebaseAction::Pick,
            message: None,
        },
        git_centola_types::RebaseTodoItem {
            hash: plan.items[3].hash.clone(),
            subject: plan.items[3].subject.clone(),
            author: plan.items[3].author.clone(),
            timestamp: plan.items[3].timestamp,
            action: git_centola_types::RebaseAction::Drop,
            message: None,
        },
    ];
    let CommandResult::RebaseExecuted { .. } = backend
        .execute(
            Command::ExecuteRebase {
                repo,
                onto: "HEAD~4".to_owned(),
                items: todo,
            },
            &cancel,
        )
        .await
        .expect("execute rebase")
    else {
        panic!("expected rebase executed");
    };

    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    assert_eq!(
        commits
            .iter()
            .map(|commit| commit.summary.as_str())
            .collect::<Vec<_>>(),
        vec!["C", "B squashed", "Base"]
    );
    assert!(fixture.root.join("a.txt").is_file());
    assert!(fixture.root.join("b.txt").is_file());
    assert!(fixture.root.join("c.txt").is_file());
    assert!(!fixture.root.join("d.txt").exists());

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

#[tokio::test]
async fn rejects_interactive_rebase_plans_with_bad_actions() {
    let fixture = Fixture::new();
    fixture.write("base.txt", "base\n");
    git(&fixture.root, &["add", "base.txt"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    fixture.write("a.txt", "a\n");
    git(&fixture.root, &["add", "a.txt"]);
    git(&fixture.root, &["commit", "-m", "A"]);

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

    let CommandResult::RebasePlan { plan } = backend
        .execute(
            Command::RebasePlan {
                repo,
                onto: "HEAD~1".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("rebase plan")
    else {
        panic!("expected rebase plan");
    };

    let missing_message = backend
        .execute(
            Command::ExecuteRebase {
                repo,
                onto: "HEAD~1".to_owned(),
                items: vec![git_centola_types::RebaseTodoItem {
                    hash: plan.items[0].hash.clone(),
                    subject: plan.items[0].subject.clone(),
                    author: plan.items[0].author.clone(),
                    timestamp: plan.items[0].timestamp,
                    action: git_centola_types::RebaseAction::Reword,
                    message: None,
                }],
            },
            &cancel,
        )
        .await;
    assert!(missing_message.is_err());

    let first_squash = backend
        .execute(
            Command::ExecuteRebase {
                repo,
                onto: "HEAD~1".to_owned(),
                items: vec![git_centola_types::RebaseTodoItem {
                    hash: plan.items[0].hash.clone(),
                    subject: plan.items[0].subject.clone(),
                    author: plan.items[0].author.clone(),
                    timestamp: plan.items[0].timestamp,
                    action: git_centola_types::RebaseAction::Squash,
                    message: Some("squashed".to_owned()),
                }],
            },
            &cancel,
        )
        .await;
    assert!(first_squash.is_err());

    let unknown = backend
        .execute(
            Command::ExecuteRebase {
                repo,
                onto: "HEAD~1".to_owned(),
                items: vec![git_centola_types::RebaseTodoItem {
                    hash: "0000000000000000000000000000000000000000".to_owned(),
                    subject: String::new(),
                    author: String::new(),
                    timestamp: 0,
                    action: git_centola_types::RebaseAction::Pick,
                    message: None,
                }],
            },
            &cancel,
        )
        .await;
    assert!(unknown.is_err());
}

#[tokio::test]
async fn guards_dirty_worktrees_before_history_rewrites() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    let base_id = String::from_utf8(git(&fixture.root, &["rev-parse", "HEAD"]).stdout)
        .expect("utf8")
        .trim()
        .to_owned();
    git(&fixture.root, &["branch", "feature"]);
    git(&fixture.root, &["checkout", "feature"]);
    fixture.write("feature.txt", "feature\n");
    git(&fixture.root, &["add", "feature.txt"]);
    git(&fixture.root, &["commit", "-m", "Feature"]);
    let feature_id = String::from_utf8(git(&fixture.root, &["rev-parse", "HEAD"]).stdout)
        .expect("utf8")
        .trim()
        .to_owned();
    git(&fixture.root, &["checkout", "main"]);
    fixture.write("README.md", "base\ndirty\n");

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

    let attempts = [
        Command::Rebase {
            repo,
            upstream: "feature".to_owned(),
        },
        Command::RebasePlan {
            repo,
            onto: "feature".to_owned(),
        },
        Command::ExecuteRebase {
            repo,
            onto: "feature".to_owned(),
            items: vec![git_centola_types::RebaseTodoItem {
                hash: feature_id.clone(),
                subject: "Feature".to_owned(),
                author: String::new(),
                timestamp: 0,
                action: git_centola_types::RebaseAction::Pick,
                message: None,
            }],
        },
        Command::MergeBranch {
            repo,
            branch: "feature".to_owned(),
            no_ff: false,
        },
        Command::CherryPick {
            repo,
            id: feature_id.clone(),
            mainline: None,
            record: false,
        },
        Command::Revert {
            repo,
            id: feature_id,
            mainline: None,
        },
    ];
    for command in attempts {
        let error = backend
            .execute(command, &cancel)
            .await
            .expect_err("dirty worktree must be rejected");
        assert!(
            error.to_string().contains("uncommitted"),
            "unexpected error: {error}"
        );
    }

    let CommandResult::Refs { refs } = backend
        .execute(Command::Refs { repo }, &cancel)
        .await
        .expect("refs")
    else {
        panic!("expected refs");
    };
    let main = refs
        .iter()
        .find(|reference| reference.full_name == "refs/heads/main")
        .expect("main ref");
    assert_eq!(main.target, base_id, "history rewrites must not move main");
    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    assert!(
        commits.iter().any(|commit| commit.summary == "Base"),
        "log should still contain the base commit"
    );
}

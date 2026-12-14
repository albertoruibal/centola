use super::*;
use crate::common::*;

#[tokio::test]
async fn commits_pushes_and_pulls_against_a_local_bare_remote() {
    let remote = tempfile::tempdir().expect("remote");
    git(remote.path(), &["init", "--bare", "--initial-branch=main"]);

    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Initial commit"]);
    git(
        &fixture.root,
        &[
            "remote",
            "add",
            "origin",
            &remote.path().display().to_string(),
        ],
    );
    git(&fixture.root, &["push", "-u", "origin", "main"]);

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

    fixture.write("notes.txt", "local\n");
    let CommandResult::CommitCreated { id } = backend
        .execute(
            Command::Commit {
                repo,
                message: "Local change".to_owned(),
                all: true,
            },
            &cancel,
        )
        .await
        .expect("commit")
    else {
        panic!("expected commit");
    };
    assert_eq!(id.len(), 40);

    backend
        .execute(
            Command::Push {
                repo,
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
                set_upstream: true,
                force_with_lease: false,
            },
            &cancel,
        )
        .await
        .expect("push");

    let second = tempfile::tempdir().expect("second");
    let second_path = second.path().join("clone");
    let output = ProcessCommand::new("git")
        .args([
            "clone",
            &remote.path().display().to_string(),
            &second_path.display().to_string(),
        ])
        .output()
        .expect("clone");
    assert!(
        output.status.success(),
        "clone failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    git(&second_path, &["config", "user.name", "Centola Fixture"]);
    git(
        &second_path,
        &["config", "user.email", "fixture@example.com"],
    );
    fs::write(second_path.join("remote.txt"), "remote\n").expect("write");
    git(&second_path, &["add", "remote.txt"]);
    git(&second_path, &["commit", "-m", "Remote change"]);
    git(&second_path, &["push", "origin", "main"]);

    backend
        .execute(
            Command::Pull {
                repo,
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("pull");

    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    assert_eq!(commits.len(), 3);
    assert_eq!(commits[0].summary, "Remote change");
}

#[tokio::test]
async fn fetches_all_remote_branches_and_prunes_deleted_ones() {
    let remote = tempfile::tempdir().expect("remote");
    git(remote.path(), &["init", "--bare", "--initial-branch=main"]);

    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Initial commit"]);
    git(
        &fixture.root,
        &[
            "remote",
            "add",
            "origin",
            &remote.path().display().to_string(),
        ],
    );
    git(&fixture.root, &["push", "-u", "origin", "main"]);

    let second = tempfile::tempdir().expect("second");
    let second_path = second.path().join("clone");
    let output = ProcessCommand::new("git")
        .args([
            "clone",
            &remote.path().display().to_string(),
            &second_path.display().to_string(),
        ])
        .output()
        .expect("clone");
    assert!(
        output.status.success(),
        "clone failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    git(&second_path, &["push", "origin", "main:feature"]);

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
        .execute(Command::Fetch { repo }, &cancel)
        .await
        .expect("fetch");
    let CommandResult::Refs { refs } = backend
        .execute(Command::Refs { repo }, &cancel)
        .await
        .expect("refs")
    else {
        panic!("expected refs");
    };
    assert!(
        refs.iter().any(|reference| {
            reference.kind == RefKind::RemoteBranch && reference.name == "origin/feature"
        }),
        "fetch must add every remote branch to the refs"
    );

    git(&second_path, &["push", "origin", "--delete", "feature"]);
    backend
        .execute(Command::Fetch { repo }, &cancel)
        .await
        .expect("fetch after delete");
    let CommandResult::Refs { refs } = backend
        .execute(Command::Refs { repo }, &cancel)
        .await
        .expect("refs")
    else {
        panic!("expected refs");
    };
    assert!(
        refs.iter()
            .all(|reference| reference.name != "origin/feature"),
        "fetch must prune deleted remote branches"
    );
}

#[tokio::test]
async fn creates_branches_tags_and_manages_stashes() {
    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Initial commit"]);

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
            Command::CreateBranch {
                repo,
                name: "topic".to_owned(),
                start_point: None,
            },
            &cancel,
        )
        .await
        .expect("create branch");
    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!(status.branch.as_deref(), Some("topic"));
    backend
        .execute(
            Command::CheckoutBranch {
                repo,
                name: "topic".to_owned(),
                remote: false,
                update: false,
            },
            &cancel,
        )
        .await
        .expect("checkout branch");
    backend
        .execute(
            Command::CreateTag {
                repo,
                name: "v0.2.0".to_owned(),
                target: None,
            },
            &cancel,
        )
        .await
        .expect("create tag");

    let CommandResult::Refs { refs } = backend
        .execute(Command::Refs { repo }, &cancel)
        .await
        .expect("refs")
    else {
        panic!("expected refs");
    };
    assert!(
        refs.iter()
            .any(|item| item.kind == RefKind::Branch && item.name == "topic")
    );
    assert!(
        refs.iter()
            .any(|item| item.kind == RefKind::Tag && item.name == "v0.2.0")
    );

    fixture.write("untracked.txt", "new\n");
    fixture.write("README.md", "hello\nchanged\n");
    backend
        .execute(
            Command::StashPush {
                repo,
                message: "WIP".to_owned(),
                include_untracked: true,
            },
            &cancel,
        )
        .await
        .expect("stash push");

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert!(status.clean);

    let CommandResult::Stashes { stashes } = backend
        .execute(Command::Stashes { repo }, &cancel)
        .await
        .expect("stashes")
    else {
        panic!("expected stashes");
    };
    assert_eq!(stashes.len(), 1);
    let selector = stashes[0].selector.clone();

    backend
        .execute(
            Command::StashPop {
                repo,
                selector: selector.clone(),
            },
            &cancel,
        )
        .await
        .expect("stash pop");

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert!(!status.clean);
    assert!(status.files.iter().any(|file| file.path == "untracked.txt"));
    assert!(status.files.iter().any(|file| file.path == "README.md"));

    backend
        .execute(
            Command::StashPush {
                repo,
                message: "WIP again".to_owned(),
                include_untracked: true,
            },
            &cancel,
        )
        .await
        .expect("stash push again");
    let CommandResult::Stashes { stashes } = backend
        .execute(Command::Stashes { repo }, &cancel)
        .await
        .expect("stashes")
    else {
        panic!("expected stashes");
    };
    backend
        .execute(
            Command::StashDrop {
                repo,
                selector: stashes[0].selector.clone(),
            },
            &cancel,
        )
        .await
        .expect("stash drop");
    let CommandResult::Stashes { stashes } = backend
        .execute(Command::Stashes { repo }, &cancel)
        .await
        .expect("stashes")
    else {
        panic!("expected stashes");
    };
    assert!(stashes.is_empty());
}

#[tokio::test]
async fn merges_resets_cherry_picks_reverts_and_deletes_branches() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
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

    let CommandResult::MergeCompleted { branch } = backend
        .execute(
            Command::MergeBranch {
                repo,
                branch: "feature".to_owned(),
                no_ff: true,
            },
            &cancel,
        )
        .await
        .expect("merge")
    else {
        panic!("expected merge result");
    };
    assert_eq!(branch, "feature");
    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    assert_eq!(commits.len(), 3);
    assert_eq!(commits[0].parents.len(), 2);

    backend
        .execute(
            Command::DeleteBranch {
                repo,
                name: "feature".to_owned(),
                force: false,
                remote: false,
            },
            &cancel,
        )
        .await
        .expect("delete branch");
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
            .any(|item| item.kind == RefKind::Branch && item.name == "feature")
    );

    let CommandResult::ResetCompleted { target, mode } = backend
        .execute(
            Command::Reset {
                repo,
                target: "HEAD~1".to_owned(),
                mode: git_centola_types::ResetMode::Hard,
            },
            &cancel,
        )
        .await
        .expect("reset")
    else {
        panic!("expected reset result");
    };
    assert_eq!(target, "HEAD~1");
    assert_eq!(mode, git_centola_types::ResetMode::Hard);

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
        .expect("cherry-pick");
    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].summary, "Feature");
    let cherry_picked = commits[0].id.clone();

    backend
        .execute(
            Command::Revert {
                repo,
                id: cherry_picked,
                mainline: None,
            },
            &cancel,
        )
        .await
        .expect("revert");
    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    assert_eq!(commits.len(), 3);
    assert!(commits[0].summary.starts_with("Revert"));
}

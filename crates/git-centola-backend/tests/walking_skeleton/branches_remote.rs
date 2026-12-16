use super::*;
use crate::common::*;

#[tokio::test]
async fn auto_stashes_and_reapplies_changes_on_checkout() {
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
    fixture.write("README.md", "dirty\n");
    fixture.write("notes.txt", "untracked\n");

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

    let CommandResult::BranchCheckedOut {
        branch,
        auto_stashed,
        reapply_warning,
    } = backend
        .execute(
            Command::CheckoutBranch {
                repo,
                name: "feature".to_owned(),
                remote: false,
                update: false,
            },
            &cancel,
        )
        .await
        .expect("checkout")
    else {
        panic!("expected branch checked out");
    };
    assert_eq!(branch, "feature");
    assert!(auto_stashed);
    assert!(reapply_warning.is_none());

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!(status.branch.as_deref(), Some("feature"));
    assert!(
        status
            .files
            .iter()
            .any(|file| file.path == "README.md" && file.status.worktree == 'M')
    );
    assert!(
        status
            .files
            .iter()
            .any(|file| file.path == "notes.txt" && file.status.worktree == '?')
    );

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
async fn fast_forwards_a_local_branch_to_its_remote_without_switching() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    git(&fixture.root, &["checkout", "-b", "feature"]);
    fixture.write("feature.txt", "one\n");
    git(&fixture.root, &["add", "feature.txt"]);
    git(&fixture.root, &["commit", "-m", "Feature one"]);
    let feature_one = rev(&fixture.root, "HEAD");
    fixture.write("feature.txt", "two\n");
    git(&fixture.root, &["commit", "-am", "Feature two"]);
    let feature_two = rev(&fixture.root, "HEAD");
    git(&fixture.root, &["checkout", "main"]);
    fixture.write("main.txt", "main\n");
    git(&fixture.root, &["add", "main.txt"]);
    git(&fixture.root, &["commit", "-m", "Main"]);
    let main_head = rev(&fixture.root, "HEAD");
    git(&fixture.root, &["branch", "-f", "feature", &feature_one]);
    git(
        &fixture.root,
        &["update-ref", "refs/remotes/origin/feature", &feature_two],
    );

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

    let CommandResult::BranchFastForwarded {
        branch,
        target,
        updated,
    } = backend
        .execute(
            Command::FastForwardBranch {
                repo,
                name: "feature".to_owned(),
                target: "origin/feature".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("fast-forward")
    else {
        panic!("expected branch fast-forwarded");
    };
    assert_eq!(branch, "feature");
    assert_eq!(target, "origin/feature");
    assert!(updated);
    assert_eq!(rev(&fixture.root, "refs/heads/feature"), feature_two);
    assert_eq!(rev(&fixture.root, "HEAD"), main_head);

    let CommandResult::BranchFastForwarded { updated, .. } = backend
        .execute(
            Command::FastForwardBranch {
                repo,
                name: "feature".to_owned(),
                target: "origin/feature".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("already up to date")
    else {
        panic!("expected branch fast-forwarded");
    };
    assert!(!updated);

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!(status.branch.as_deref(), Some("main"));
}

#[tokio::test]
async fn fast_forward_refuses_a_diverged_branch() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    git(&fixture.root, &["checkout", "-b", "feature"]);
    fixture.write("feature.txt", "feature\n");
    git(&fixture.root, &["add", "feature.txt"]);
    git(&fixture.root, &["commit", "-m", "Feature"]);
    let feature_head = rev(&fixture.root, "HEAD");
    git(&fixture.root, &["checkout", "main"]);
    fixture.write("main.txt", "main\n");
    git(&fixture.root, &["add", "main.txt"]);
    git(&fixture.root, &["commit", "-m", "Main"]);
    let main_head = rev(&fixture.root, "HEAD");
    git(
        &fixture.root,
        &["update-ref", "refs/remotes/origin/feature", &main_head],
    );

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
            Command::FastForwardBranch {
                repo,
                name: "feature".to_owned(),
                target: "origin/feature".to_owned(),
            },
            &cancel,
        )
        .await
        .expect_err("diverged branch must not be fast-forwarded");
    assert_eq!(rev(&fixture.root, "refs/heads/feature"), feature_head);
}

#[tokio::test]
async fn checking_out_a_remote_branch_updates_the_local_branch() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    let base = rev(&fixture.root, "HEAD");
    git(&fixture.root, &["branch", "feature"]);
    fixture.write("feature.txt", "one\n");
    git(&fixture.root, &["add", "feature.txt"]);
    git(&fixture.root, &["commit", "-m", "Feature"]);
    let feature_head = rev(&fixture.root, "HEAD");
    git(
        &fixture.root,
        &["update-ref", "refs/remotes/origin/feature", &feature_head],
    );
    git(&fixture.root, &["branch", "-f", "feature", &base]);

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

    let CommandResult::BranchCheckedOut { branch, .. } = backend
        .execute(
            Command::CheckoutBranch {
                repo,
                name: "origin/feature".to_owned(),
                remote: true,
                update: true,
            },
            &cancel,
        )
        .await
        .expect("checkout and update remote branch")
    else {
        panic!("expected checkout result");
    };
    assert_eq!(branch, "origin/feature");
    assert_eq!(rev(&fixture.root, "refs/heads/feature"), feature_head);

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!(status.branch.as_deref(), Some("feature"));
}

#[tokio::test]
async fn pushes_with_force_lease_after_fetching_diverged_remote() {
    let remote = tempfile::tempdir().expect("remote");
    git(remote.path(), &["init", "--bare", "--initial-branch=main"]);

    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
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

    fixture.write("local.txt", "local\n");
    backend
        .execute(
            Command::Commit {
                repo,
                message: "Local".to_owned(),
                all: true,
            },
            &cancel,
        )
        .await
        .expect("commit");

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
    git(&second_path, &["commit", "-m", "Remote"]);
    git(&second_path, &["push", "origin", "main"]);

    let rejected = backend
        .execute(
            Command::Push {
                repo,
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
                set_upstream: false,
                force_with_lease: false,
            },
            &cancel,
        )
        .await;
    assert!(matches!(rejected, Err(BackendError::PushRejected(_))));

    git(&fixture.root, &["fetch", "origin"]);
    backend
        .execute(
            Command::Push {
                repo,
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
                set_upstream: false,
                force_with_lease: true,
            },
            &cancel,
        )
        .await
        .expect("force-with-lease push");

    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 1 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    let remote_head =
        String::from_utf8(git(remote.path(), &["rev-parse", "main"]).stdout).expect("utf8");
    assert_eq!(commits[0].id, remote_head.trim());
}

#[tokio::test]
async fn renames_a_local_branch() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    git(&fixture.root, &["branch", "topic"]);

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

    let CommandResult::BranchRenamed { name, new_name } = backend
        .execute(
            Command::RenameBranch {
                repo,
                name: "topic".to_owned(),
                new_name: "renamed".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("rename branch")
    else {
        panic!("expected branch renamed");
    };
    assert_eq!(name, "topic");
    assert_eq!(new_name, "renamed");

    let CommandResult::Refs { refs } = backend
        .execute(Command::Refs { repo }, &cancel)
        .await
        .expect("refs")
    else {
        panic!("expected refs");
    };
    assert!(
        refs.iter()
            .any(|item| item.kind == RefKind::Branch && item.name == "renamed")
    );
    assert!(
        !refs
            .iter()
            .any(|item| item.kind == RefKind::Branch && item.name == "topic")
    );
}

#[tokio::test]
async fn renames_a_remote_branch_and_retargets_the_local_branch() {
    let remote = tempfile::tempdir().expect("remote");
    git(remote.path(), &["init", "--bare", "--initial-branch=main"]);

    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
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
    git(&fixture.root, &["branch", "feature"]);
    git(&fixture.root, &["push", "-u", "origin", "feature"]);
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

    let CommandResult::RemoteBranchRenamed {
        remote: renamed_remote,
        name,
        new_name,
    } = backend
        .execute(
            Command::RenameRemoteBranch {
                repo,
                remote: "origin".to_owned(),
                name: "feature".to_owned(),
                new_name: "renamed".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("rename remote branch")
    else {
        panic!("expected remote branch renamed");
    };
    assert_eq!(renamed_remote, "origin");
    assert_eq!(name, "feature");
    assert_eq!(new_name, "renamed");

    let remote_refs = git(remote.path(), &["show-ref"]);
    let remote_refs = String::from_utf8(remote_refs.stdout).expect("utf8");
    assert!(remote_refs.contains("refs/heads/renamed"));
    assert!(!remote_refs.contains("refs/heads/feature"));

    let CommandResult::Refs { refs } = backend
        .execute(Command::Refs { repo }, &cancel)
        .await
        .expect("refs")
    else {
        panic!("expected refs");
    };
    assert!(
        refs.iter()
            .any(|item| item.kind == RefKind::Branch && item.name == "renamed")
    );
    assert!(
        !refs
            .iter()
            .any(|item| item.kind == RefKind::Branch && item.name == "feature")
    );
    assert!(
        refs.iter()
            .any(|item| { item.kind == RefKind::RemoteBranch && item.name == "origin/renamed" })
    );
    assert!(
        !refs
            .iter()
            .any(|item| { item.kind == RefKind::RemoteBranch && item.name == "origin/feature" })
    );

    backend
        .execute(
            Command::CheckoutBranch {
                repo,
                name: "renamed".to_owned(),
                remote: false,
                update: false,
            },
            &cancel,
        )
        .await
        .expect("checkout renamed");
    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!(status.branch.as_deref(), Some("renamed"));
    assert_eq!(status.upstream.as_deref(), Some("origin/renamed"));
}

#[tokio::test]
async fn pulls_with_local_changes_after_auto_stash() {
    let remote = tempfile::tempdir().expect("remote");
    git(remote.path(), &["init", "--bare", "--initial-branch=main"]);

    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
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
    git(&second_path, &["config", "user.name", "Centola Fixture"]);
    git(
        &second_path,
        &["config", "user.email", "fixture@example.com"],
    );
    fs::write(second_path.join("remote.txt"), "remote\n").expect("write");
    git(&second_path, &["add", "remote.txt"]);
    git(&second_path, &["commit", "-m", "Remote change"]);
    git(&second_path, &["push", "origin", "main"]);

    fixture.write("README.md", "dirty\n");
    fixture.write("local.txt", "local\n");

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

    let CommandResult::PullCompleted {
        auto_stashed,
        reapply_warning,
    } = backend
        .execute(
            Command::Pull {
                repo,
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("pull")
    else {
        panic!("expected pull completed");
    };
    assert!(auto_stashed);
    assert!(reapply_warning.is_none());

    assert!(fixture.root.join("remote.txt").is_file());
    assert_eq!(
        fs::read_to_string(fixture.root.join("README.md")).expect("read"),
        "dirty\n"
    );
    assert!(fixture.root.join("local.txt").is_file());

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
async fn reads_submodule_history() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);

    let source = fixture._directory.path().join("submodule-source");
    fs::create_dir(&source).expect("submodule source");
    git(&source, &["init", "--initial-branch=main"]);
    fs::write(source.join("lib.txt"), "v1\n").expect("write lib");
    git(&source, &["add", "lib.txt"]);
    git(&source, &["commit", "-m", "Library v1"]);
    fs::write(source.join("lib.txt"), "v2\n").expect("write lib");
    git(&source, &["commit", "-am", "Library v2"]);
    git(
        &fixture.root,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            &source.display().to_string(),
            "vendor/lib",
        ],
    );
    git(&fixture.root, &["commit", "-m", "Add submodule"]);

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

    let CommandResult::SubmoduleLog { path, commits } = backend
        .execute(
            Command::SubmoduleLog {
                repo,
                path: "vendor/lib".to_owned(),
                limit: 10,
            },
            &cancel,
        )
        .await
        .expect("submodule log")
    else {
        panic!("expected submodule log");
    };
    assert_eq!(path, "vendor/lib");
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].summary, "Library v2");
    assert_eq!(commits[1].summary, "Library v1");
}

#[tokio::test]
async fn pull_updates_other_remote_branch_heads() {
    let remote = tempfile::tempdir().expect("remote");
    git(remote.path(), &["init", "--bare", "--initial-branch=main"]);

    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    git(&fixture.root, &["branch", "feature"]);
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
    git(&fixture.root, &["push", "origin", "feature"]);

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
    git(&second_path, &["checkout", "feature"]);
    fs::write(second_path.join("feature.txt"), "updated\n").expect("write");
    git(&second_path, &["add", "feature.txt"]);
    git(&second_path, &["commit", "-m", "Advance feature"]);
    let feature_head = rev(&second_path, "HEAD");
    git(&second_path, &["push", "origin", "feature"]);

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
            Command::Pull {
                repo,
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("pull");

    assert_eq!(
        rev(&fixture.root, "refs/remotes/origin/feature"),
        feature_head,
        "pull must update the heads of other remote branches"
    );
}

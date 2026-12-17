use super::*;
use crate::common::*;

#[tokio::test]
async fn detects_and_aborts_a_merge_conflict() {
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

    let merge = backend
        .execute(
            Command::MergeBranch {
                repo,
                branch: "feature".to_owned(),
                no_ff: true,
            },
            &cancel,
        )
        .await;
    assert!(merge.is_err());

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!(status.operation, Some(OperationKind::Merge));
    assert!(!status.clean);

    let CommandResult::OperationAborted { operation } = backend
        .execute(Command::AbortOperation { repo }, &cancel)
        .await
        .expect("abort")
    else {
        panic!("expected abort result");
    };
    assert_eq!(operation, OperationKind::Merge);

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
async fn reads_and_writes_working_tree_files() {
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

    let CommandResult::FileSaved { path } = backend
        .execute(
            Command::WriteFile {
                repo,
                path: "notes/edited.txt".to_owned(),
                content: "hello editor\n".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("write")
    else {
        panic!("expected file saved");
    };
    assert_eq!(path, "notes/edited.txt");

    let CommandResult::FileContent { path, content } = backend
        .execute(
            Command::ReadFile {
                repo,
                path: "notes/edited.txt".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("read")
    else {
        panic!("expected file content");
    };
    assert_eq!(path, "notes/edited.txt");
    assert_eq!(content, "hello editor\n");

    let outside = backend
        .execute(
            Command::ReadFile {
                repo,
                path: "../outside.txt".to_owned(),
            },
            &cancel,
        )
        .await;
    assert!(outside.is_err());
}

#[tokio::test]
async fn stages_and_unstages_selected_paths() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "a\n");
    fixture.write("b.txt", "b\n");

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

    let CommandResult::PathsStaged { paths } = backend
        .execute(
            Command::StagePaths {
                repo,
                paths: vec!["a.txt".to_owned()],
            },
            &cancel,
        )
        .await
        .expect("stage")
    else {
        panic!("expected paths staged");
    };
    assert_eq!(paths, vec!["a.txt"]);

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    let a = status
        .files
        .iter()
        .find(|file| file.path == "a.txt")
        .expect("a.txt");
    assert_eq!(a.status.index, 'A');
    let b = status
        .files
        .iter()
        .find(|file| file.path == "b.txt")
        .expect("b.txt");
    assert_eq!(b.status.index, '?');

    backend
        .execute(
            Command::UnstagePaths {
                repo,
                paths: vec!["a.txt".to_owned()],
            },
            &cancel,
        )
        .await
        .expect("unstage on unborn HEAD");
    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    let a = status
        .files
        .iter()
        .find(|file| file.path == "a.txt")
        .expect("a.txt");
    assert_eq!(a.status.index, '?');

    git(&fixture.root, &["add", "a.txt", "b.txt"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    fixture.write("a.txt", "a\nchanged\n");
    backend
        .execute(
            Command::StagePaths {
                repo,
                paths: vec!["a.txt".to_owned()],
            },
            &cancel,
        )
        .await
        .expect("stage tracked change");
    backend
        .execute(
            Command::UnstagePaths {
                repo,
                paths: vec!["a.txt".to_owned()],
            },
            &cancel,
        )
        .await
        .expect("unstage tracked change");
    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    let a = status
        .files
        .iter()
        .find(|file| file.path == "a.txt")
        .expect("a.txt");
    assert_eq!(a.status.index, ' ');
    assert_eq!(a.status.worktree, 'M');
}

#[tokio::test]
async fn reverts_selected_paths_to_head() {
    let fixture = Fixture::new();
    fixture.write("tracked.txt", "base\n");
    fixture.write("deleted.txt", "keep\n");
    fixture.write("keep.txt", "keep\n");
    git(
        &fixture.root,
        &["add", "tracked.txt", "deleted.txt", "keep.txt"],
    );
    git(&fixture.root, &["commit", "-m", "Base"]);

    fixture.write("tracked.txt", "changed\n");
    git(&fixture.root, &["add", "tracked.txt"]);
    fs::remove_file(fixture.root.join("deleted.txt")).expect("remove deleted.txt");
    git(&fixture.root, &["add", "deleted.txt"]);
    fixture.write("added.txt", "new\n");
    git(&fixture.root, &["add", "added.txt"]);
    fixture.write("untracked.txt", "temp\n");
    fixture.write("keep.txt", "keep changed\n");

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

    let paths = vec![
        "tracked.txt".to_owned(),
        "deleted.txt".to_owned(),
        "added.txt".to_owned(),
        "untracked.txt".to_owned(),
    ];
    let CommandResult::PathsReverted { paths: reverted } = backend
        .execute(
            Command::RevertPaths {
                repo,
                paths: paths.clone(),
            },
            &cancel,
        )
        .await
        .expect("revert paths")
    else {
        panic!("expected paths reverted");
    };
    assert_eq!(reverted, paths);

    assert_eq!(
        fs::read_to_string(fixture.root.join("tracked.txt")).expect("tracked"),
        "base\n"
    );
    assert_eq!(
        fs::read_to_string(fixture.root.join("deleted.txt")).expect("restored"),
        "keep\n"
    );
    assert!(!fixture.root.join("added.txt").exists());
    assert!(!fixture.root.join("untracked.txt").exists());
    assert_eq!(
        fs::read_to_string(fixture.root.join("keep.txt")).expect("keep"),
        "keep changed\n"
    );

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!(status.files.len(), 1);
    assert_eq!(status.files[0].path, "keep.txt");
}

#[tokio::test]
async fn reverts_a_staged_rename_to_the_original_path() {
    let fixture = Fixture::new();
    fixture.write("old.txt", "base\n");
    git(&fixture.root, &["add", "old.txt"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    git(&fixture.root, &["mv", "old.txt", "new.txt"]);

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
            Command::RevertPaths {
                repo,
                paths: vec!["old.txt".to_owned(), "new.txt".to_owned()],
            },
            &cancel,
        )
        .await
        .expect("revert rename");
    assert_eq!(
        fs::read_to_string(fixture.root.join("old.txt")).expect("old"),
        "base\n"
    );
    assert!(!fixture.root.join("new.txt").exists());

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert!(status.clean);
}

#[tokio::test]
async fn reverts_paths_on_unborn_head_and_rejects_outside_paths() {
    let fixture = Fixture::new();
    fixture.write("staged.txt", "staged\n");
    fixture.write("untracked.txt", "untracked\n");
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

    backend
        .execute(
            Command::RevertPaths {
                repo,
                paths: vec!["staged.txt".to_owned(), "untracked.txt".to_owned()],
            },
            &cancel,
        )
        .await
        .expect("revert unborn");
    assert!(!fixture.root.join("staged.txt").exists());
    assert!(!fixture.root.join("untracked.txt").exists());

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert!(status.clean);

    assert!(
        backend
            .execute(
                Command::RevertPaths {
                    repo,
                    paths: vec!["../outside.txt".to_owned()],
                },
                &cancel,
            )
            .await
            .is_err()
    );
}

#[tokio::test]
async fn lists_and_resolves_conflicts() {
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

    let CommandResult::Conflicts { conflicts } = backend
        .execute(Command::Conflicts { repo }, &cancel)
        .await
        .expect("conflicts")
    else {
        panic!("expected conflicts");
    };
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].path, "README.md");
    assert_eq!(conflicts[0].status.index, 'U');
    assert_eq!(conflicts[0].status.worktree, 'U');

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
    assert_eq!(sides.ours.as_deref(), Some("main\n"));
    assert_eq!(sides.theirs.as_deref(), Some("feature\n"));
    assert!(sides.result.contains("<<<<<<<"));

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
    let CommandResult::Conflicts { conflicts } = backend
        .execute(Command::Conflicts { repo }, &cancel)
        .await
        .expect("conflicts")
    else {
        panic!("expected conflicts");
    };
    assert!(conflicts.is_empty());
    assert_eq!(
        fs::read_to_string(fixture.root.join("README.md")).expect("read"),
        "resolved\n"
    );

    let CommandResult::OperationAborted { operation } = backend
        .execute(Command::AbortOperation { repo }, &cancel)
        .await
        .expect("abort")
    else {
        panic!("expected abort");
    };
    assert_eq!(operation, OperationKind::Merge);
}

#[tokio::test]
async fn lists_remotes_submodules_and_worktrees() {
    let remote = tempfile::tempdir().expect("remote");
    git(remote.path(), &["init", "--bare", "--initial-branch=main"]);

    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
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

    let source = fixture._directory.path().join("submodule-source");
    fs::create_dir(&source).expect("submodule source");
    git(&source, &["init", "--initial-branch=main"]);
    fs::write(source.join("lib.txt"), "lib\n").expect("write lib");
    git(&source, &["add", "lib.txt"]);
    git(&source, &["commit", "-m", "Library"]);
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

    let worktree_path = fixture._directory.path().join("feature-worktree");
    git(
        &fixture.root,
        &[
            "worktree",
            "add",
            &worktree_path.display().to_string(),
            "feature",
        ],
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

    let CommandResult::Remotes { remotes } = backend
        .execute(Command::Remotes { repo }, &cancel)
        .await
        .expect("remotes")
    else {
        panic!("expected remotes");
    };
    assert_eq!(remotes.len(), 1);
    assert_eq!(remotes[0].name, "origin");
    assert_eq!(remotes[0].fetch_url, remote.path().display().to_string());

    let CommandResult::Submodules { submodules } = backend
        .execute(Command::Submodules { repo }, &cancel)
        .await
        .expect("submodules")
    else {
        panic!("expected submodules");
    };
    assert_eq!(submodules.len(), 1);
    assert_eq!(submodules[0].path, "vendor/lib");
    assert_eq!(submodules[0].id.len(), 40);
    assert_eq!(
        submodules[0].state,
        git_centola_types::SubmoduleState::Current
    );

    let CommandResult::Worktrees { worktrees } = backend
        .execute(Command::Worktrees { repo }, &cancel)
        .await
        .expect("worktrees")
    else {
        panic!("expected worktrees");
    };
    assert_eq!(worktrees.len(), 2);
    assert!(
        worktrees
            .iter()
            .any(|worktree| worktree.branch.as_deref() == Some("main"))
    );
    assert!(worktrees.iter().any(|worktree| {
        worktree.branch.as_deref() == Some("feature") && same_path(&worktree.path, &worktree_path)
    }));
}

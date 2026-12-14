use super::*;
use crate::common::*;

#[tokio::test]
async fn adds_syncs_and_deinitializes_submodules() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);

    let source = fixture._directory.path().join("submodule-source");
    fs::create_dir(&source).expect("submodule source");
    git(&source, &["init", "--initial-branch=main"]);
    fs::write(source.join("lib.txt"), "lib\n").expect("write lib");
    git(&source, &["add", "lib.txt"]);
    git(&source, &["commit", "-m", "Library"]);
    git(&fixture.root, &["config", "protocol.file.allow", "always"]);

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

    let CommandResult::SubmoduleAdded { path } = backend
        .execute(
            Command::AddSubmodule {
                repo,
                url: source.display().to_string(),
                path: Some("vendor/lib".to_owned()),
                branch: Some("main".to_owned()),
            },
            &cancel,
        )
        .await
        .expect("add submodule")
    else {
        panic!("expected submodule added");
    };
    assert_eq!(path.as_deref(), Some("vendor/lib"));
    assert!(fixture.root.join("vendor/lib/lib.txt").is_file());

    backend
        .execute(Command::SyncSubmodules { repo }, &cancel)
        .await
        .expect("sync submodules");

    let CommandResult::Submodules { submodules } = backend
        .execute(Command::Submodules { repo }, &cancel)
        .await
        .expect("submodules")
    else {
        panic!("expected submodules");
    };
    assert!(
        submodules
            .iter()
            .any(|submodule| submodule.path == "vendor/lib")
    );

    let CommandResult::SubmoduleDeinitialized { path } = backend
        .execute(
            Command::DeinitSubmodule {
                repo,
                path: "vendor/lib".to_owned(),
                force: true,
            },
            &cancel,
        )
        .await
        .expect("deinit submodule")
    else {
        panic!("expected submodule deinitialized");
    };
    assert_eq!(path, "vendor/lib");
    assert!(!fixture.root.join("vendor/lib/lib.txt").exists());
}

#[tokio::test]
async fn locks_unlocks_and_moves_worktrees() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    git(&fixture.root, &["branch", "feature"]);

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

    let linked = fixture._directory.path().join("linked");
    backend
        .execute(
            Command::AddWorktree {
                repo,
                path: linked.clone(),
                branch: "feature".to_owned(),
                create_branch: false,
                start_point: None,
            },
            &cancel,
        )
        .await
        .expect("add worktree");

    let CommandResult::WorktreeLocked { path } = backend
        .execute(
            Command::LockWorktree {
                repo,
                path: linked.clone(),
                reason: Some("busy".to_owned()),
            },
            &cancel,
        )
        .await
        .expect("lock worktree")
    else {
        panic!("expected worktree locked");
    };
    assert_eq!(path, linked);

    let CommandResult::Worktrees { worktrees } = backend
        .execute(Command::Worktrees { repo }, &cancel)
        .await
        .expect("worktrees")
    else {
        panic!("expected worktrees");
    };
    let entry = worktrees
        .iter()
        .find(|worktree| same_path(&worktree.path, &linked))
        .expect("linked worktree");
    assert_eq!(entry.locked.as_deref(), Some("busy"));

    backend
        .execute(
            Command::UnlockWorktree {
                repo,
                path: linked.clone(),
            },
            &cancel,
        )
        .await
        .expect("unlock worktree");

    let moved = fixture._directory.path().join("linked-moved");
    let CommandResult::WorktreeMoved { path, to } = backend
        .execute(
            Command::MoveWorktree {
                repo,
                path: linked.clone(),
                to: moved.clone(),
            },
            &cancel,
        )
        .await
        .expect("move worktree")
    else {
        panic!("expected worktree moved");
    };
    assert_eq!(path, linked);
    assert_eq!(to, moved);
    assert!(moved.join("README.md").is_file());

    let CommandResult::Worktrees { worktrees } = backend
        .execute(Command::Worktrees { repo }, &cancel)
        .await
        .expect("worktrees")
    else {
        panic!("expected worktrees");
    };
    assert!(worktrees.iter().any(|worktree| {
        same_path(&worktree.path, &moved) && worktree.branch.as_deref() == Some("feature")
    }));
}

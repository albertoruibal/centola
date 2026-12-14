use super::*;
use crate::common::*;

#[tokio::test]
async fn adds_removes_and_prunes_worktrees() {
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
    let CommandResult::WorktreeAdded { path, branch } = backend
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
        .expect("add worktree")
    else {
        panic!("expected worktree added");
    };
    assert_eq!(path, linked);
    assert_eq!(branch, "feature");
    assert!(linked.join("README.md").is_file());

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
            .any(|worktree| same_path(&worktree.path, &linked)
                && worktree.branch.as_deref() == Some("feature"))
    );

    backend
        .execute(
            Command::RemoveWorktree {
                repo,
                path: fixture.root.clone(),
                force: false,
            },
            &cancel,
        )
        .await
        .expect_err("cannot remove the current worktree");

    backend
        .execute(
            Command::RemoveWorktree {
                repo,
                path: linked.clone(),
                force: false,
            },
            &cancel,
        )
        .await
        .expect("remove worktree");
    assert!(!linked.exists());

    let created = fixture._directory.path().join("created");
    let CommandResult::WorktreeAdded { branch, .. } = backend
        .execute(
            Command::AddWorktree {
                repo,
                path: created.clone(),
                branch: "topic".to_owned(),
                create_branch: true,
                start_point: None,
            },
            &cancel,
        )
        .await
        .expect("add created worktree")
    else {
        panic!("expected worktree added");
    };
    assert_eq!(branch, "topic");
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

    backend
        .execute(
            Command::RemoveWorktree {
                repo,
                path: created,
                force: false,
            },
            &cancel,
        )
        .await
        .expect("remove created worktree");
    let CommandResult::WorktreesPruned = backend
        .execute(Command::PruneWorktrees { repo }, &cancel)
        .await
        .expect("prune worktrees")
    else {
        panic!("expected worktrees pruned");
    };
}

#[tokio::test]
async fn updates_an_uninitialized_submodule() {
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
    git(&fixture.root, &["config", "protocol.file.allow", "always"]);
    git(&fixture.root, &["submodule", "deinit", "-f", "vendor/lib"]);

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

    let CommandResult::Submodules { submodules } = backend
        .execute(Command::Submodules { repo }, &cancel)
        .await
        .expect("submodules")
    else {
        panic!("expected submodules");
    };
    assert_eq!(
        submodules[0].state,
        git_centola_types::SubmoduleState::Uninitialized
    );

    let CommandResult::SubmoduleUpdated { path } = backend
        .execute(
            Command::UpdateSubmodule {
                repo,
                path: Some("vendor/lib".to_owned()),
                remote: false,
                init: true,
            },
            &cancel,
        )
        .await
        .expect("update submodule")
    else {
        panic!("expected submodule updated");
    };
    assert_eq!(path.as_deref(), Some("vendor/lib"));

    let CommandResult::Submodules { submodules } = backend
        .execute(Command::Submodules { repo }, &cancel)
        .await
        .expect("submodules")
    else {
        panic!("expected submodules");
    };
    assert_eq!(
        submodules[0].state,
        git_centola_types::SubmoduleState::Current
    );
    assert!(fixture.root.join("vendor/lib/lib.txt").is_file());
}

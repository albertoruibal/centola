use super::*;
use crate::common::*;

#[tokio::test]
async fn reads_the_full_commit_message() {
    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
    git(&fixture.root, &["add", "README.md"]);
    git(
        &fixture.root,
        &["commit", "-m", "Subject", "-m", "Body line"],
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
    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 1 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };

    let CommandResult::CommitMessageRead { id, message } = backend
        .execute(
            Command::ReadCommitMessage {
                repo,
                id: commits[0].id.clone(),
            },
            &cancel,
        )
        .await
        .expect("read commit message")
    else {
        panic!("expected commit message");
    };
    assert_eq!(id, commits[0].id);
    assert_eq!(message, "Subject\n\nBody line");
}

#[tokio::test]
async fn amends_the_tip_without_committing_staged_changes() {
    let fixture = Fixture::new();
    fixture.write("base.txt", "base\n");
    git(&fixture.root, &["add", "base.txt"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    fixture.write("tip.txt", "tip\n");
    git(&fixture.root, &["add", "tip.txt"]);
    git(&fixture.root, &["commit", "-m", "Tip"]);
    fixture.write("staged.txt", "staged\n");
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
    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 1 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    let old_id = commits[0].id.clone();

    let CommandResult::CommitMessageEdited { id } = backend
        .execute(
            Command::EditCommitMessage {
                repo,
                id: old_id.clone(),
                message: "Amended tip\n\nNew body".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("edit commit message")
    else {
        panic!("expected edited commit");
    };
    assert_ne!(id, old_id);

    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 2 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    assert_eq!(commits[0].id, id);
    assert_eq!(commits[0].summary, "Amended tip");
    assert_eq!(commits[1].summary, "Base");

    let show = git(
        &fixture.root,
        &["show", "--name-only", "--pretty=format:", "HEAD"],
    );
    let files = String::from_utf8(show.stdout).expect("utf8");
    assert!(files.contains("tip.txt"));
    assert!(
        !files.contains("staged.txt"),
        "amend must not commit staged changes"
    );

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert!(
        status.files.iter().any(|file| file.path == "staged.txt"),
        "staged change should remain staged after a message-only amend"
    );
}

#[tokio::test]
async fn rewords_a_previous_commit_and_returns_its_new_id() {
    let fixture = Fixture::new();
    fixture.write("base.txt", "base\n");
    git(&fixture.root, &["add", "base.txt"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    for (file, message) in [("a.txt", "A"), ("b.txt", "B"), ("c.txt", "C")] {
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
    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    let target = commits
        .iter()
        .find(|commit| commit.summary == "A")
        .expect("A commit")
        .id
        .clone();

    let CommandResult::CommitMessageEdited { id } = backend
        .execute(
            Command::EditCommitMessage {
                repo,
                id: target,
                message: "A reworded".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("edit commit message")
    else {
        panic!("expected edited commit");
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
        vec!["C", "B", "A reworded", "Base"]
    );
    assert_eq!(commits[2].id, id);
    for file in ["base.txt", "a.txt", "b.txt", "c.txt"] {
        assert!(fixture.root.join(file).is_file(), "{file} should remain");
    }
}

#[tokio::test]
async fn rewords_the_root_commit() {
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
    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    let root_id = commits.last().expect("root commit").id.clone();

    let CommandResult::CommitMessageEdited { id } = backend
        .execute(
            Command::EditCommitMessage {
                repo,
                id: root_id,
                message: "Base reworded".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("edit root commit message")
    else {
        panic!("expected edited commit");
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
        vec!["A", "Base reworded"]
    );
    assert_eq!(commits[1].id, id);
}

#[tokio::test]
async fn rejects_empty_messages_and_merge_histories() {
    let fixture = Fixture::new();
    fixture.write("base.txt", "base\n");
    git(&fixture.root, &["add", "base.txt"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    git(&fixture.root, &["checkout", "-b", "feature"]);
    fixture.write("feature.txt", "feature\n");
    git(&fixture.root, &["add", "feature.txt"]);
    git(&fixture.root, &["commit", "-m", "Feature"]);
    git(&fixture.root, &["checkout", "main"]);
    fixture.write("main.txt", "main\n");
    git(&fixture.root, &["add", "main.txt"]);
    git(&fixture.root, &["commit", "-m", "Main"]);
    git(
        &fixture.root,
        &["merge", "--no-ff", "feature", "-m", "Merge feature"],
    );
    let merge_id = rev(&fixture.root, "HEAD");
    fixture.write("after.txt", "after\n");
    git(&fixture.root, &["add", "after.txt"]);
    git(&fixture.root, &["commit", "-m", "After"]);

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

    let empty = backend
        .execute(
            Command::EditCommitMessage {
                repo,
                id: merge_id.clone(),
                message: "   ".to_owned(),
            },
            &cancel,
        )
        .await;
    assert!(empty.is_err());

    let merge = backend
        .execute(
            Command::EditCommitMessage {
                repo,
                id: merge_id,
                message: "Renamed merge".to_owned(),
            },
            &cancel,
        )
        .await
        .expect_err("merge commits cannot be reworded in place");
    assert!(
        merge.to_string().contains("merge"),
        "unexpected error: {merge}"
    );
}

#[tokio::test]
async fn checks_which_commit_messages_cannot_be_rewritten() {
    let fixture = Fixture::new();
    fixture.write("base.txt", "base\n");
    git(&fixture.root, &["add", "base.txt"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    fixture.write("a.txt", "a\n");
    git(&fixture.root, &["add", "a.txt"]);
    git(&fixture.root, &["commit", "-m", "A"]);
    fixture.write("b.txt", "b\n");
    git(&fixture.root, &["add", "b.txt"]);
    git(&fixture.root, &["commit", "-m", "B"]);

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
    let a = commits
        .iter()
        .find(|commit| commit.summary == "A")
        .expect("A commit")
        .id
        .clone();
    let tip = commits[0].id.clone();

    let CommandResult::CommitMessageEditChecked {
        id,
        blocker,
        warning,
    } = backend
        .execute(
            Command::CheckCommitMessageEdit {
                repo,
                id: a.clone(),
            },
            &cancel,
        )
        .await
        .expect("check")
    else {
        panic!("expected check result");
    };
    assert_eq!(id, a);
    assert!(blocker.is_none(), "clean linear history should be allowed");
    assert!(warning.is_none(), "unpublished history needs no warning");

    fixture.write("dirty.txt", "dirty\n");
    let CommandResult::CommitMessageEditChecked { blocker, .. } = backend
        .execute(
            Command::CheckCommitMessageEdit {
                repo,
                id: a.clone(),
            },
            &cancel,
        )
        .await
        .expect("check dirty")
    else {
        panic!("expected check result");
    };
    assert!(
        blocker
            .as_deref()
            .is_some_and(|message| message.contains("uncommitted")),
        "expected dirty warning, got {blocker:?}"
    );

    let CommandResult::CommitMessageEditChecked { blocker, .. } = backend
        .execute(
            Command::CheckCommitMessageEdit {
                repo,
                id: tip.clone(),
            },
            &cancel,
        )
        .await
        .expect("check tip")
    else {
        panic!("expected check result");
    };
    assert!(
        blocker.is_none(),
        "amending the tip does not rebase and should be allowed"
    );
}

#[tokio::test]
async fn warns_before_rewriting_a_published_commit() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "a\n");
    git(&fixture.root, &["add", "a.txt"]);
    git(&fixture.root, &["commit", "-m", "A"]);
    let head = rev(&fixture.root, "HEAD");
    git(
        &fixture.root,
        &["update-ref", "refs/remotes/origin/main", &head],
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

    let CommandResult::CommitMessageEditChecked {
        blocker, warning, ..
    } = backend
        .execute(Command::CheckCommitMessageEdit { repo, id: head }, &cancel)
        .await
        .expect("check")
    else {
        panic!("expected check result");
    };
    assert!(blocker.is_none());
    let warning = warning.expect("published commit warning");
    assert!(warning.contains("origin/main"), "{warning}");
    assert!(warning.contains("force push"), "{warning}");
}

#[tokio::test]
async fn edits_an_arbitrary_file_in_a_past_commit() {
    let fixture = Fixture::new();
    fixture.write("unchanged.txt", "original\n");
    fixture.write("base.txt", "base\n");
    git(&fixture.root, &["add", "."]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    fixture.write("a.txt", "a\n");
    git(&fixture.root, &["add", "a.txt"]);
    git(&fixture.root, &["commit", "-m", "A"]);
    fixture.write("b.txt", "b\n");
    git(&fixture.root, &["add", "b.txt"]);
    git(&fixture.root, &["commit", "-m", "B"]);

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
    let target = commits
        .iter()
        .find(|commit| commit.summary == "A")
        .expect("A commit")
        .id
        .clone();

    let CommandResult::CommitFileEditLoaded {
        id,
        path,
        content,
        blocker,
        warning,
    } = backend
        .execute(
            Command::ReadCommitFileEdit {
                repo,
                id: target.clone(),
                path: "unchanged.txt".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("read commit file")
    else {
        panic!("expected loaded file");
    };
    assert_eq!(id, target);
    assert_eq!(path, "unchanged.txt");
    assert_eq!(content.as_deref(), Some("original\n"));
    assert!(blocker.is_none(), "unexpected blocker: {blocker:?}");
    assert!(warning.is_none());

    let CommandResult::CommitFileEdited { id: new_id } = backend
        .execute(
            Command::EditCommitFile {
                repo,
                id: target.clone(),
                path: "unchanged.txt".to_owned(),
                content: "edited\n".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("edit commit file")
    else {
        panic!("expected edited file");
    };
    assert_ne!(new_id, target);

    let shown = git(&fixture.root, &["show", &format!("{new_id}:unchanged.txt")]);
    assert_eq!(String::from_utf8_lossy(&shown.stdout), "edited\n");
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
        vec!["B", "A", "Base"]
    );
    assert_eq!(commits[1].id, new_id);
    for file in ["base.txt", "unchanged.txt", "a.txt", "b.txt"] {
        assert!(fixture.root.join(file).is_file(), "{file} should remain");
    }
}

#[tokio::test]
async fn edits_a_file_in_head_and_preserves_other_changes() {
    let fixture = Fixture::new();
    fixture.write("target.txt", "old\n");
    fixture.write("staged.txt", "base\n");
    fixture.write("unstaged.txt", "base\n");
    git(&fixture.root, &["add", "."]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    fixture.write("staged.txt", "staged\n");
    git(&fixture.root, &["add", "staged.txt"]);
    fixture.write("unstaged.txt", "unstaged\n");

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
    let head = rev(&fixture.root, "HEAD");

    let CommandResult::CommitFileEdited { id } = backend
        .execute(
            Command::EditCommitFile {
                repo,
                id: head,
                path: "target.txt".to_owned(),
                content: "new\n".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("edit head file")
    else {
        panic!("expected edited file");
    };
    assert_eq!(
        String::from_utf8_lossy(&git(&fixture.root, &["show", &format!("{id}:target.txt")]).stdout),
        "new\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&git(&fixture.root, &["log", "-1", "--format=%s"]).stdout).trim(),
        "Base"
    );
    let cached = git(&fixture.root, &["diff", "--cached", "--name-only"]);
    assert!(
        String::from_utf8_lossy(&cached.stdout)
            .lines()
            .any(|line| line == "staged.txt"),
        "staged changes must remain staged"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("staged.txt")).expect("staged file"),
        "staged\n"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.root.join("unstaged.txt")).expect("unstaged file"),
        "unstaged\n"
    );

    fixture.write("target.txt", "dirty\n");
    let err = backend
        .execute(
            Command::ReadCommitFileEdit {
                repo,
                id,
                path: "target.txt".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("read dirty target");
    let CommandResult::CommitFileEditLoaded { blocker, .. } = err else {
        panic!("expected loaded file");
    };
    assert!(
        blocker
            .as_deref()
            .is_some_and(|message| message.contains("uncommitted changes")),
        "unexpected blocker: {blocker:?}"
    );
}

#[tokio::test]
async fn rejects_missing_binary_and_merge_commit_file_edits() {
    let fixture = Fixture::new();
    fixture.write("text.txt", "hello\n");
    std::fs::write(fixture.root.join("binary.bin"), b"hello\0world").expect("binary");
    git(&fixture.root, &["add", "."]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    git(&fixture.root, &["checkout", "-b", "feature"]);
    fixture.write("feature.txt", "feature\n");
    git(&fixture.root, &["add", "feature.txt"]);
    git(&fixture.root, &["commit", "-m", "Feature"]);
    git(&fixture.root, &["checkout", "main"]);
    fixture.write("main.txt", "main\n");
    git(&fixture.root, &["add", "main.txt"]);
    git(&fixture.root, &["commit", "-m", "Main"]);
    git(
        &fixture.root,
        &["merge", "--no-ff", "feature", "-m", "Merge feature"],
    );
    let merge_id = rev(&fixture.root, "HEAD");
    fixture.write("after.txt", "after\n");
    git(&fixture.root, &["add", "after.txt"]);
    git(&fixture.root, &["commit", "-m", "After"]);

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

    let CommandResult::CommitFileEditLoaded { blocker, .. } = backend
        .execute(
            Command::ReadCommitFileEdit {
                repo,
                id: merge_id.clone(),
                path: "text.txt".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("read merge file")
    else {
        panic!("expected loaded file");
    };
    assert!(
        blocker
            .as_deref()
            .is_some_and(|message| message.contains("merge commit")),
        "unexpected blocker: {blocker:?}"
    );

    for (path, needle) in [("missing.txt", "does not exist"), ("binary.bin", "binary")] {
        let CommandResult::CommitFileEditLoaded { blocker, .. } = backend
            .execute(
                Command::ReadCommitFileEdit {
                    repo,
                    id: merge_id.clone(),
                    path: path.to_owned(),
                },
                &cancel,
            )
            .await
            .expect("read file")
        else {
            panic!("expected loaded file");
        };
        assert!(
            blocker
                .as_deref()
                .is_some_and(|message| message.contains(needle)),
            "expected {needle} in {blocker:?}"
        );
    }
}

#[tokio::test]
async fn edits_a_file_in_the_root_commit() {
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
    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    let root_id = commits.last().expect("root commit").id.clone();

    let CommandResult::CommitFileEdited { id } = backend
        .execute(
            Command::EditCommitFile {
                repo,
                id: root_id,
                path: "base.txt".to_owned(),
                content: "base edited\n".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("edit root file")
    else {
        panic!("expected edited file");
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
        vec!["A", "Base"]
    );
    assert_eq!(commits[1].id, id);
    assert_eq!(
        String::from_utf8_lossy(&git(&fixture.root, &["show", &format!("{id}:base.txt")]).stdout),
        "base edited\n"
    );
}

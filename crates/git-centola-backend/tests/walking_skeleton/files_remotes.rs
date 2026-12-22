use super::*;
use crate::common::*;

#[tokio::test]
async fn reads_file_contents_and_worktree_diffs() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "old\n");
    git(&fixture.root, &["add", "a.txt"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    let base = String::from_utf8(git(&fixture.root, &["rev-parse", "HEAD"]).stdout)
        .expect("utf8")
        .trim()
        .to_owned();
    fixture.write("a.txt", "new\n");
    fixture.write("b.txt", "untracked\n");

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

    let CommandResult::WorktreeDiff { path, patch } = backend
        .execute(
            Command::WorktreeDiff {
                repo,
                path: "a.txt".to_owned(),
                old_path: None,
            },
            &cancel,
        )
        .await
        .expect("worktree diff")
    else {
        panic!("expected worktree diff");
    };
    assert_eq!(path, "a.txt");
    assert!(patch.contains("+new"));

    let CommandResult::WorktreeDiff { patch, .. } = backend
        .execute(
            Command::WorktreeDiff {
                repo,
                path: "b.txt".to_owned(),
                old_path: None,
            },
            &cancel,
        )
        .await
        .expect("untracked worktree diff")
    else {
        panic!("expected worktree diff");
    };
    assert!(patch.contains("+untracked"));

    let CommandResult::FileContents { contents } = backend
        .execute(
            Command::FileContents {
                repo,
                hash: None,
                path: "a.txt".to_owned(),
                old_path: None,
            },
            &cancel,
        )
        .await
        .expect("working file contents")
    else {
        panic!("expected file contents");
    };
    assert_eq!(contents.original.as_deref(), Some("old\n"));
    assert_eq!(contents.modified.as_deref(), Some("new\n"));
    assert!(!contents.binary);

    let CommandResult::FileContents { contents } = backend
        .execute(
            Command::FileContents {
                repo,
                hash: Some(base),
                path: "a.txt".to_owned(),
                old_path: None,
            },
            &cancel,
        )
        .await
        .expect("commit file contents")
    else {
        panic!("expected file contents");
    };
    assert_eq!(contents.original, None);
    assert_eq!(contents.modified.as_deref(), Some("old\n"));

    let CommandResult::FileContents { contents } = backend
        .execute(
            Command::FileContents {
                repo,
                hash: None,
                path: "b.txt".to_owned(),
                old_path: None,
            },
            &cancel,
        )
        .await
        .expect("untracked file contents")
    else {
        panic!("expected file contents");
    };
    assert_eq!(contents.original, None);
    assert_eq!(contents.modified.as_deref(), Some("untracked\n"));
}

#[tokio::test]
async fn reports_remote_status_and_tests_remotes() {
    let remote = tempfile::tempdir().expect("remote");
    git(remote.path(), &["init", "--bare", "--initial-branch=main"]);

    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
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

    let CommandResult::RemoteStatus { status } = backend
        .execute(Command::RemoteStatus { repo }, &cancel)
        .await
        .expect("remote status")
    else {
        panic!("expected remote status");
    };
    assert_eq!(status.current_branch.as_deref(), Some("main"));
    assert_eq!(status.upstream.as_deref(), Some("origin/main"));
    assert_eq!(status.ahead, 0);
    assert_eq!(status.behind, 0);
    assert_eq!(status.remotes.len(), 1);
    assert_eq!(status.remotes[0].name, "origin");

    fixture.write("local.txt", "local\n");
    git(&fixture.root, &["add", "local.txt"]);
    git(&fixture.root, &["commit", "-m", "Local"]);

    let CommandResult::RemoteStatus { status } = backend
        .execute(Command::RemoteStatus { repo }, &cancel)
        .await
        .expect("remote status")
    else {
        panic!("expected remote status");
    };
    assert_eq!(status.ahead, 1);
    assert_eq!(status.behind, 0);

    backend
        .execute(
            Command::TestRemote {
                repo,
                remote: "origin".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("test remote");
    backend
        .execute(
            Command::TestRemote {
                repo,
                remote: "missing".to_owned(),
            },
            &cancel,
        )
        .await
        .expect_err("unknown remote");
}

#[tokio::test]
async fn checks_out_and_deletes_remote_branches() {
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
    git(&fixture.root, &["push", "origin", "main", "feature"]);
    git(&fixture.root, &["branch", "-D", "feature"]);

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
                name: "origin/feature".to_owned(),
                remote: true,
                update: false,
            },
            &cancel,
        )
        .await
        .expect("checkout remote branch")
    else {
        panic!("expected checkout result");
    };
    assert_eq!(branch, "origin/feature");
    assert!(!auto_stashed);
    assert!(reapply_warning.is_none());

    let CommandResult::Status { status } = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!(status.branch.as_deref(), Some("feature"));
    assert_eq!(status.upstream.as_deref(), Some("origin/feature"));

    backend
        .execute(
            Command::DeleteBranch {
                repo,
                name: "origin/feature".to_owned(),
                force: false,
                remote: true,
            },
            &cancel,
        )
        .await
        .expect("delete remote branch");

    let listed = String::from_utf8(
        git(
            remote.path(),
            &["for-each-ref", "--format=%(refname:short)"],
        )
        .stdout,
    )
    .expect("utf8");
    assert!(!listed.lines().any(|line| line == "feature"));
}

#[tokio::test]
async fn cherry_picks_with_record_and_validates_mainline() {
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

    backend
        .execute(
            Command::CherryPick {
                repo,
                id: feature_id.clone(),
                mainline: None,
                record: true,
            },
            &cancel,
        )
        .await
        .expect("cherry-pick record");
    let body =
        String::from_utf8(git(&fixture.root, &["log", "-1", "--format=%B"]).stdout).expect("utf8");
    assert!(body.contains("(cherry picked from commit"));

    let invalid = backend
        .execute(
            Command::CherryPick {
                repo,
                id: feature_id,
                mainline: Some(0),
                record: false,
            },
            &cancel,
        )
        .await;
    assert!(invalid.is_err());
}

#[tokio::test]
async fn blames_committed_and_working_files() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "first\nsecond\n");
    git(&fixture.root, &["add", "a.txt"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    let base = String::from_utf8(git(&fixture.root, &["rev-parse", "HEAD"]).stdout)
        .expect("utf8")
        .trim()
        .to_owned();
    fixture.write("a.txt", "first\nchanged\n");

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

    let CommandResult::FileBlame { path, hash, lines } = backend
        .execute(
            Command::BlameFile {
                repo,
                hash: Some(base.clone()),
                path: "a.txt".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("blame commit")
    else {
        panic!("expected blame");
    };
    assert_eq!(path, "a.txt");
    assert_eq!(hash.as_deref(), Some(base.as_str()));
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].line, 1);
    assert_eq!(lines[0].commit, base);
    assert_eq!(lines[0].author, "Centola Fixture");
    assert_eq!(lines[0].author_email, "fixture@example.com");
    assert!(lines[0].author_time > 0);
    assert_eq!(lines[0].summary, "Base");
    assert!(!lines[0].uncommitted);

    let CommandResult::FileBlame { lines, .. } = backend
        .execute(
            Command::BlameFile {
                repo,
                hash: None,
                path: "a.txt".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("blame worktree")
    else {
        panic!("expected blame");
    };
    assert_eq!(lines.len(), 2);
    assert!(!lines[0].uncommitted);
    assert!(lines[1].uncommitted);
    assert_eq!(lines[1].author, "Not Committed Yet");
}

#[tokio::test]
async fn adds_updates_and_removes_remotes() {
    let fetch = tempfile::tempdir().expect("fetch remote");
    git(fetch.path(), &["init", "--bare", "--initial-branch=main"]);
    let push = tempfile::tempdir().expect("push remote");
    git(push.path(), &["init", "--bare", "--initial-branch=main"]);

    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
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

    let fetch_url = fetch.path().display().to_string();
    let push_url = push.path().display().to_string();
    let CommandResult::RemoteAdded { name } = backend
        .execute(
            Command::AddRemote {
                repo,
                name: "upstream".to_owned(),
                fetch_url: fetch_url.clone(),
                push_url: Some(push_url.clone()),
            },
            &cancel,
        )
        .await
        .expect("add remote")
    else {
        panic!("expected remote added");
    };
    assert_eq!(name, "upstream");

    let CommandResult::Remotes { remotes } = backend
        .execute(Command::Remotes { repo }, &cancel)
        .await
        .expect("remotes")
    else {
        panic!("expected remotes");
    };
    assert_eq!(remotes.len(), 1);
    assert_eq!(remotes[0].name, "upstream");
    assert_eq!(remotes[0].fetch_url, fetch_url);
    assert_eq!(remotes[0].push_url, push_url);

    backend
        .execute(
            Command::AddRemote {
                repo,
                name: "upstream".to_owned(),
                fetch_url: fetch_url.clone(),
                push_url: None,
            },
            &cancel,
        )
        .await
        .expect_err("duplicate remote");
    backend
        .execute(
            Command::AddRemote {
                repo,
                name: "bad name".to_owned(),
                fetch_url: fetch_url.clone(),
                push_url: None,
            },
            &cancel,
        )
        .await
        .expect_err("invalid remote name");

    let CommandResult::RemoteUpdated { name, new_name } = backend
        .execute(
            Command::UpdateRemote {
                repo,
                name: "upstream".to_owned(),
                new_name: "origin".to_owned(),
                fetch_url: push_url.clone(),
                push_url: None,
            },
            &cancel,
        )
        .await
        .expect("update remote")
    else {
        panic!("expected remote updated");
    };
    assert_eq!(name, "upstream");
    assert_eq!(new_name, "origin");

    let CommandResult::Remotes { remotes } = backend
        .execute(Command::Remotes { repo }, &cancel)
        .await
        .expect("remotes")
    else {
        panic!("expected remotes");
    };
    assert_eq!(remotes.len(), 1);
    assert_eq!(remotes[0].name, "origin");
    assert_eq!(remotes[0].fetch_url, push_url);
    assert_eq!(remotes[0].push_url, push_url);

    backend
        .execute(
            Command::UpdateRemote {
                repo,
                name: "missing".to_owned(),
                new_name: "upstream".to_owned(),
                fetch_url: fetch_url.clone(),
                push_url: None,
            },
            &cancel,
        )
        .await
        .expect_err("unknown remote");

    let CommandResult::RemoteRemoved { name } = backend
        .execute(
            Command::RemoveRemote {
                repo,
                name: "origin".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("remove remote")
    else {
        panic!("expected remote removed");
    };
    assert_eq!(name, "origin");
    let CommandResult::Remotes { remotes } = backend
        .execute(Command::Remotes { repo }, &cancel)
        .await
        .expect("remotes")
    else {
        panic!("expected remotes");
    };
    assert!(remotes.is_empty());
    backend
        .execute(
            Command::RemoveRemote {
                repo,
                name: "origin".to_owned(),
            },
            &cancel,
        )
        .await
        .expect_err("unknown remote");
}

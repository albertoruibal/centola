use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output};
use std::time::{Duration, SystemTime};

use git_centola_backend::{AppPaths, Backend, BackendError};
use git_centola_types::{
    Command, CommandEnvelope, CommandResult, Event, OperationKind, RefKind, RequestId,
};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

struct Fixture {
    _directory: TempDir,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("repo");
        fs::create_dir(&root).expect("repo dir");
        git(&root, &["init", "--initial-branch=main"]);
        git(&root, &["config", "core.autocrlf", "false"]);
        git(&root, &["config", "user.name", "Centola Fixture"]);
        git(&root, &["config", "user.email", "fixture@example.com"]);
        Self {
            _directory: directory,
            root,
        }
    }

    fn write(&self, path: &str, contents: &str) {
        fs::write(self.root.join(path), contents).expect("write file");
    }
}

fn git(cwd: &Path, args: &[&str]) -> Output {
    let output = ProcessCommand::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_AUTHOR_NAME", "Centola Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
        .env("GIT_COMMITTER_NAME", "Centola Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00+0000")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00+0000")
        .env("TZ", "UTC")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn rev(cwd: &Path, reference: &str) -> String {
    String::from_utf8(git(cwd, &["rev-parse", reference]).stdout)
        .expect("utf8")
        .trim()
        .to_owned()
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn backend(home: &Path) -> Backend {
    Backend::new(AppPaths::from_roots(
        home.join("config"),
        home.join("state"),
    ))
    .expect("backend")
}

async fn spawn_completion_server(content: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 8192];
                let _ = socket.read(&mut buffer).await;
                let body = serde_json::json!({
                    "choices": [{ "message": { "content": content } }]
                })
                .to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });
    format!("http://{address}")
}

fn repo_id(result: CommandResult) -> git_centola_types::RepoId {
    let CommandResult::RepoOpened { repo } = result else {
        panic!("expected RepoOpened");
    };
    repo.id
}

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
        commit.summary == "Feature work" && commit.refs.iter().any(|name| name == "feature")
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
async fn persists_settings_and_preserves_omitted_secrets() {
    let home = tempfile::tempdir().expect("home");
    let mut first = backend(home.path());
    let cancel = CancellationToken::new();

    let CommandResult::SettingsLoaded { settings } = first
        .execute(Command::GetSettings, &cancel)
        .await
        .expect("get settings")
    else {
        panic!("expected settings loaded");
    };
    assert_eq!(settings.forge, git_centola_types::ForgePreference::Auto);
    assert!(settings.ai.providers.is_empty());
    assert!(!settings.github.has_token);

    let patch = git_centola_types::SettingsPatch {
        ai: Some(git_centola_types::AiSettingsPatch {
            enabled: None,
            providers: Some(vec![git_centola_types::ProviderPatch {
                id: Some("p1".to_owned()),
                name: Some("Local".to_owned()),
                base_url: Some("http://localhost:11434/v1".to_owned()),
                model: Some("llama".to_owned()),
                api_key: Some("secret".to_owned()),
                ..git_centola_types::ProviderPatch::default()
            }]),
            active_provider_id: Some(Some("p1".to_owned())),
        }),
        github: Some(git_centola_types::GitHubPatch {
            token: Some("gh-secret".to_owned()),
            ..git_centola_types::GitHubPatch::default()
        }),
        forge: Some(git_centola_types::ForgePreference::GitHub),
        ..git_centola_types::SettingsPatch::default()
    };
    let CommandResult::SettingsUpdated { settings } = first
        .execute(
            Command::UpdateSettings {
                patch: Box::new(patch),
            },
            &cancel,
        )
        .await
        .expect("update settings")
    else {
        panic!("expected settings updated");
    };
    assert_eq!(settings.ai.providers[0].id, "p1");
    assert_eq!(settings.ai.providers[0].name, "Local");
    assert!(settings.ai.providers[0].has_key);
    assert!(settings.github.has_token);
    assert_eq!(settings.forge, git_centola_types::ForgePreference::GitHub);

    let mut reloaded = backend(home.path());
    let CommandResult::SettingsLoaded { settings } = reloaded
        .execute(Command::GetSettings, &cancel)
        .await
        .expect("reload settings")
    else {
        panic!("expected settings loaded");
    };
    assert!(settings.ai.providers[0].has_key);
    assert!(settings.github.has_token);

    let patch = git_centola_types::SettingsPatch {
        ai: Some(git_centola_types::AiSettingsPatch {
            enabled: None,
            providers: Some(vec![git_centola_types::ProviderPatch {
                id: Some("p1".to_owned()),
                name: Some("Renamed".to_owned()),
                ..git_centola_types::ProviderPatch::default()
            }]),
            active_provider_id: None,
        }),
        github: Some(git_centola_types::GitHubPatch {
            token: Some(String::new()),
            ..git_centola_types::GitHubPatch::default()
        }),
        ..git_centola_types::SettingsPatch::default()
    };
    let CommandResult::SettingsUpdated { settings } = reloaded
        .execute(
            Command::UpdateSettings {
                patch: Box::new(patch),
            },
            &cancel,
        )
        .await
        .expect("update settings again")
    else {
        panic!("expected settings updated");
    };
    assert_eq!(settings.ai.providers[0].name, "Renamed");
    assert!(settings.ai.providers[0].has_key);
    assert!(!settings.github.has_token);

    let serialized = serde_json::to_string(&settings).expect("serialize");
    assert!(!serialized.contains("secret"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(home.path().join("config/centola/config.json"))
            .expect("config metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[tokio::test]
async fn resolves_forge_from_preference_origin_and_tokens() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);
    git(
        &fixture.root,
        &["remote", "add", "origin", "git@github.com:owner/repo.git"],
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

    let CommandResult::ForgeResolved { forge } = backend
        .execute(Command::ResolveForge { repo }, &cancel)
        .await
        .expect("resolve forge")
    else {
        panic!("expected forge resolved");
    };
    assert_eq!(forge.kind, git_centola_types::ForgeKind::GitHub);
    assert_eq!(forge.label, "pull request");
    assert_eq!(forge.short_label, "PR");

    git(
        &fixture.root,
        &[
            "remote",
            "set-url",
            "origin",
            "https://unknown.example/owner/repo.git",
        ],
    );
    let CommandResult::ForgeResolved { forge } = backend
        .execute(Command::ResolveForge { repo }, &cancel)
        .await
        .expect("resolve forge")
    else {
        panic!("expected forge resolved");
    };
    assert_eq!(forge.kind, git_centola_types::ForgeKind::GitLab);

    backend
        .execute(
            Command::UpdateSettings {
                patch: Box::new(git_centola_types::SettingsPatch {
                    github: Some(git_centola_types::GitHubPatch {
                        token: Some("gh-token".to_owned()),
                        ..git_centola_types::GitHubPatch::default()
                    }),
                    ..git_centola_types::SettingsPatch::default()
                }),
            },
            &cancel,
        )
        .await
        .expect("set github token");
    let CommandResult::ForgeResolved { forge } = backend
        .execute(Command::ResolveForge { repo }, &cancel)
        .await
        .expect("resolve forge")
    else {
        panic!("expected forge resolved");
    };
    assert_eq!(forge.kind, git_centola_types::ForgeKind::GitHub);

    git(
        &fixture.root,
        &[
            "remote",
            "set-url",
            "origin",
            "git@github.com:owner/repo.git",
        ],
    );
    backend
        .execute(
            Command::UpdateSettings {
                patch: Box::new(git_centola_types::SettingsPatch {
                    forge: Some(git_centola_types::ForgePreference::GitLab),
                    ..git_centola_types::SettingsPatch::default()
                }),
            },
            &cancel,
        )
        .await
        .expect("force gitlab");
    let CommandResult::ForgeResolved { forge } = backend
        .execute(Command::ResolveForge { repo }, &cancel)
        .await
        .expect("resolve forge")
    else {
        panic!("expected forge resolved");
    };
    assert_eq!(forge.kind, git_centola_types::ForgeKind::GitLab);
    assert_eq!(forge.label, "merge request");
    assert_eq!(forge.short_label, "MR");
}

#[tokio::test]
async fn saves_lists_reads_and_deletes_sessions() {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Base"]);

    let home = tempfile::tempdir().expect("home");
    let mut first = backend(home.path());
    let cancel = CancellationToken::new();
    let repo = repo_id(
        first
            .execute(
                Command::OpenRepo {
                    path: fixture.root.clone(),
                },
                &cancel,
            )
            .await
            .expect("open"),
    );

    let mut content = serde_json::Map::new();
    content.insert("budget".to_owned(), serde_json::json!(1234));
    content.insert(
        "job".to_owned(),
        serde_json::json!({ "state": "done", "error": null }),
    );
    let session = git_centola_types::StoredSession {
        id: "s1".to_owned(),
        repo_path: PathBuf::from("/wrong/repo"),
        created_at: 10,
        updated_at: 20,
        content,
    };

    let CommandResult::SessionSaved { id } = first
        .execute(
            Command::SaveSession {
                repo,
                session: session.clone(),
            },
            &cancel,
        )
        .await
        .expect("save session")
    else {
        panic!("expected session saved");
    };
    assert_eq!(id, "s1");

    let CommandResult::Sessions { sessions } = first
        .execute(Command::ListSessions { repo }, &cancel)
        .await
        .expect("list sessions")
    else {
        panic!("expected sessions");
    };
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, "s1");
    assert!(same_path(&sessions[0].repo_path, &fixture.root));
    assert_eq!(sessions[0].content["budget"], serde_json::json!(1234));

    let CommandResult::SessionLoaded { session: loaded } = first
        .execute(
            Command::ReadSession {
                repo: Some(repo),
                id: "s1".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("read session")
    else {
        panic!("expected session loaded");
    };
    assert_eq!(
        loaded.as_ref().map(|session| session.id.as_str()),
        Some("s1")
    );

    let other_fixture = Fixture::new();
    let other_repo = repo_id(
        first
            .execute(
                Command::OpenRepo {
                    path: other_fixture.root.clone(),
                },
                &cancel,
            )
            .await
            .expect("open other repo"),
    );
    let CommandResult::SessionLoaded { session: hidden } = first
        .execute(
            Command::ReadSession {
                repo: Some(other_repo),
                id: "s1".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("read session through other repo")
    else {
        panic!("expected session loaded");
    };
    assert!(hidden.is_none(), "sessions must be repo-scoped");

    let CommandResult::SessionDeleted { id, deleted } = first
        .execute(
            Command::DeleteSession {
                repo: Some(repo),
                id: "s1".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("delete session")
    else {
        panic!("expected session deleted");
    };
    assert_eq!(id, "s1");
    assert!(deleted);

    let sessions_dir = home.path().join("config/centola/sessions");
    let interrupted = serde_json::json!({
        "id": "s2",
        "repoPath": fixture.root,
        "createdAt": 1,
        "updatedAt": 2,
        "job": { "state": "running", "error": "old" }
    });
    fs::write(
        sessions_dir.join("s2.json"),
        serde_json::to_vec_pretty(&interrupted).expect("json"),
    )
    .expect("write interrupted session");

    let mut reopened = backend(home.path());
    let CommandResult::SessionLoaded { session: loaded } = reopened
        .execute(
            Command::ReadSession {
                repo: None,
                id: "s2".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("read interrupted session")
    else {
        panic!("expected session loaded");
    };
    let loaded = loaded.expect("session");
    assert_eq!(
        loaded.job_state(),
        Some(git_centola_types::SessionState::Paused)
    );
    assert!(loaded.content["job"]["error"].is_null());
}

#[tokio::test]
async fn fetches_and_checks_out_a_review_head() {
    let remote = tempfile::tempdir().expect("remote");
    git(remote.path(), &["init", "--bare", "--initial-branch=main"]);

    let source_dir = tempfile::tempdir().expect("source");
    let source = source_dir.path().join("source");
    fs::create_dir(&source).expect("source dir");
    git(&source, &["init", "--initial-branch=main"]);
    fs::write(source.join("README.md"), "base\n").expect("write");
    git(&source, &["add", "README.md"]);
    git(&source, &["commit", "-m", "Base"]);
    git(&source, &["branch", "feature"]);
    git(&source, &["checkout", "feature"]);
    fs::write(source.join("feature.txt"), "feature\n").expect("write");
    git(&source, &["add", "feature.txt"]);
    git(&source, &["commit", "-m", "Feature"]);
    let feature_sha = String::from_utf8(git(&source, &["rev-parse", "HEAD"]).stdout)
        .expect("utf8")
        .trim()
        .to_owned();
    git(&source, &["checkout", "main"]);
    git(
        &source,
        &[
            "remote",
            "add",
            "origin",
            &remote.path().display().to_string(),
        ],
    );
    git(&source, &["push", "-u", "origin", "main"]);
    git(
        &source,
        &["push", "origin", "feature:refs/merge-requests/7/head"],
    );

    let clone_dir = tempfile::tempdir().expect("clone");
    let clone = clone_dir.path().join("clone");
    let output = ProcessCommand::new("git")
        .args([
            "clone",
            "--no-local",
            &remote.path().display().to_string(),
            &clone.display().to_string(),
        ])
        .output()
        .expect("clone");
    assert!(
        output.status.success(),
        "clone failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    git(&clone, &["config", "user.name", "Centola Fixture"]);
    git(&clone, &["config", "user.email", "fixture@example.com"]);
    git(&clone, &["config", "core.autocrlf", "false"]);

    let has_head = ProcessCommand::new("git")
        .args(["cat-file", "-e", &format!("{feature_sha}^{{commit}}")])
        .current_dir(&clone)
        .output()
        .expect("cat-file");
    assert!(!has_head.status.success());

    let home = tempfile::tempdir().expect("home");
    let mut backend = backend(home.path());
    let cancel = CancellationToken::new();
    let repo = repo_id(
        backend
            .execute(
                Command::OpenRepo {
                    path: clone.clone(),
                },
                &cancel,
            )
            .await
            .expect("open"),
    );

    let changes = git_centola_types::ReviewChanges {
        forge: git_centola_types::ForgeKind::GitLab,
        mr: git_centola_types::ReviewRequest {
            iid: 7,
            title: "Feature".to_owned(),
            author: "Ada".to_owned(),
            source_branch: "feature".to_owned(),
            target_branch: "main".to_owned(),
            state: "opened".to_owned(),
            web_url: String::new(),
            updated_at: String::new(),
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        },
        files: Vec::new(),
        diff_refs: git_centola_types::DiffRefs {
            base_sha: String::new(),
            head_sha: feature_sha.clone(),
            start_sha: String::new(),
        },
        commit: None,
        compare: None,
    };

    let CommandResult::ReviewRefsEnsured { fetched } = backend
        .execute(
            Command::EnsureReviewRefs {
                repo,
                changes: Box::new(changes),
            },
            &cancel,
        )
        .await
        .expect("ensure refs")
    else {
        panic!("expected review refs ensured");
    };
    assert!(fetched);

    let hidden =
        String::from_utf8(git(&clone, &["rev-parse", "refs/centola/mr/7"]).stdout).expect("utf8");
    assert_eq!(hidden.trim(), feature_sha);

    fs::write(clone.join("README.md"), "dirty\n").expect("dirty");
    let error = backend
        .execute(
            Command::CheckoutReviewBranch {
                repo,
                iid: 7,
                kind: Some(git_centola_types::ForgeKind::GitLab),
                branch: "feature".to_owned(),
            },
            &cancel,
        )
        .await
        .expect_err("dirty worktree must be rejected");
    assert!(error.to_string().contains("uncommitted"), "{error}");
    assert_eq!(
        fs::read_to_string(clone.join("README.md")).expect("read dirty"),
        "dirty\n"
    );
    git(&clone, &["checkout", "--", "README.md"]);

    let CommandResult::ReviewBranchCheckedOut { branch, message } = backend
        .execute(
            Command::CheckoutReviewBranch {
                repo,
                iid: 7,
                kind: Some(git_centola_types::ForgeKind::GitLab),
                branch: "feature".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("checkout review branch")
    else {
        panic!("expected review branch checked out");
    };
    assert_eq!(branch, "feature");
    assert!(message.is_empty());
    assert!(clone.join("feature.txt").is_file());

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
async fn golden_repo_reads() {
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

    let status = backend
        .execute(Command::Status { repo }, &cancel)
        .await
        .expect("status");
    insta::assert_json_snapshot!("golden_status", status);

    let log = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log");
    insta::assert_json_snapshot!("golden_log", log);

    let refs = backend
        .execute(Command::Refs { repo }, &cancel)
        .await
        .expect("refs");
    insta::assert_json_snapshot!("golden_refs", refs);

    let stashes = backend
        .execute(Command::Stashes { repo }, &cancel)
        .await
        .expect("stashes");
    insta::assert_json_snapshot!("golden_stashes", stashes);
}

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

#[tokio::test]
async fn deletes_tags() {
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

    backend
        .execute(
            Command::CreateTag {
                repo,
                name: "v1".to_owned(),
                target: None,
            },
            &cancel,
        )
        .await
        .expect("create tag");

    let CommandResult::TagDeleted { name } = backend
        .execute(
            Command::DeleteTag {
                repo,
                name: "v1".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("delete tag")
    else {
        panic!("expected tag deleted");
    };
    assert_eq!(name, "v1");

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
            .any(|item| item.kind == RefKind::Tag && item.name == "v1")
    );
}

#[tokio::test]
async fn proposes_and_applies_an_ai_conflict_fix() {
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

    let base_url = spawn_completion_server("Merged both sides.\n<<<MERGED>>>\nmerged\n").await;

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
            Command::UpdateSettings {
                patch: Box::new(git_centola_types::SettingsPatch {
                    ai: Some(git_centola_types::AiSettingsPatch {
                        enabled: None,
                        providers: Some(vec![git_centola_types::ProviderPatch {
                            id: Some("p1".to_owned()),
                            name: Some("Local".to_owned()),
                            base_url: Some(format!("{base_url}/v1")),
                            model: Some("model".to_owned()),
                            ..git_centola_types::ProviderPatch::default()
                        }]),
                        active_provider_id: Some(Some("p1".to_owned())),
                    }),
                    ..git_centola_types::SettingsPatch::default()
                }),
            },
            &cancel,
        )
        .await
        .expect("update settings");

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

    let CommandResult::ConflictFixProposed { fix } = backend
        .execute(
            Command::ProposeConflictFix {
                repo,
                path: "README.md".to_owned(),
                provider_id: None,
            },
            &cancel,
        )
        .await
        .expect("propose conflict fix")
    else {
        panic!("expected conflict fix proposed");
    };
    assert_eq!(fix.kind, git_centola_types::ConflictFixKind::Content);
    assert_eq!(fix.content.as_deref(), Some("merged"));
    assert_eq!(fix.explanation, "Merged both sides.");
    assert_eq!(fix.model, "model");

    let CommandResult::ConflictFixApplied { path } = backend
        .execute(
            Command::ApplyConflictFix {
                repo,
                path: "README.md".to_owned(),
                kind: git_centola_types::ConflictFixKind::Content,
                content: Some("merged\n".to_owned()),
            },
            &cancel,
        )
        .await
        .expect("apply conflict fix")
    else {
        panic!("expected conflict fix applied");
    };
    assert_eq!(path, "README.md");
    assert_eq!(
        fs::read_to_string(fixture.root.join("README.md")).expect("read"),
        "merged\n"
    );

    let CommandResult::Conflicts { conflicts } = backend
        .execute(Command::Conflicts { repo }, &cancel)
        .await
        .expect("conflicts")
    else {
        panic!("expected conflicts");
    };
    assert!(conflicts.is_empty());
}

#[tokio::test]
async fn resolves_a_conflict_by_choosing_a_side() {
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

    let CommandResult::ConflictSideResolved { path } = backend
        .execute(
            Command::ResolveConflictSide {
                repo,
                path: "README.md".to_owned(),
                side: git_centola_types::ConflictResolution::Ours,
            },
            &cancel,
        )
        .await
        .expect("resolve ours")
    else {
        panic!("expected conflict side resolved");
    };
    assert_eq!(path, "README.md");
    assert_eq!(
        fs::read_to_string(fixture.root.join("README.md")).expect("read"),
        "main\n"
    );

    let CommandResult::Conflicts { conflicts } = backend
        .execute(Command::Conflicts { repo }, &cancel)
        .await
        .expect("conflicts")
    else {
        panic!("expected conflicts");
    };
    assert!(conflicts.is_empty());
}

async fn spawn_review_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 65536];
                let _ = socket.read(&mut buffer).await;
                let body = serde_json::json!({
                    "choices": [{
                        "message": {
                            "content": "",
                            "tool_calls": [{
                                "id": "call_1",
                                "type": "function",
                                "function": { "name": "finish_batch", "arguments": "{}" }
                            }]
                        }
                    }]
                })
                .to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });
    format!("http://{address}")
}

#[tokio::test]
async fn runs_pauses_and_inspects_a_review_through_commands() {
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
    let CommandResult::Log { commits } = backend
        .execute(Command::Log { repo, limit: 1 }, &cancel)
        .await
        .expect("log")
    else {
        panic!("expected log");
    };
    let head = commits[0].id.clone();

    let base = spawn_review_server().await;
    backend
        .execute(
            Command::UpdateSettings {
                patch: Box::new(git_centola_types::SettingsPatch {
                    ai: Some(git_centola_types::AiSettingsPatch {
                        enabled: None,
                        providers: Some(vec![git_centola_types::ProviderPatch {
                            id: Some("p1".to_owned()),
                            name: Some("Test".to_owned()),
                            base_url: Some(format!("{base}/v1")),
                            model: Some("test-model".to_owned()),
                            context_window: Some(8192),
                            max_tokens: Some(512),
                            ..git_centola_types::ProviderPatch::default()
                        }]),
                        active_provider_id: Some(Some("p1".to_owned())),
                    }),
                    ..git_centola_types::SettingsPatch::default()
                }),
            },
            &cancel,
        )
        .await
        .expect("settings");

    let CommandResult::ReviewStartedWithChanges { job, changes } = backend
        .execute(
            Command::StartCommitReview {
                repo,
                hash: head.clone(),
                provider_id: None,
                rule: None,
            },
            &cancel,
        )
        .await
        .expect("start review")
    else {
        panic!("expected review started");
    };
    assert_eq!(
        changes.commit.as_ref().map(|commit| commit.hash.clone()),
        Some(head.clone())
    );
    let id = job.id.clone();

    let mut status = job;
    for _ in 0..100 {
        let CommandResult::ReviewStatus { job } = backend
            .execute(
                Command::ReviewStatus {
                    repo,
                    job_id: id.clone(),
                },
                &cancel,
            )
            .await
            .expect("status")
        else {
            panic!("expected review status");
        };
        status = job;
        if status.state != git_centola_types::ReviewJobState::Running {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(status.state, git_centola_types::ReviewJobState::Done);
    assert_eq!(status.prompts.len(), 1);

    let CommandResult::ReviewLog { prompt } = backend
        .execute(
            Command::ReviewLog {
                repo,
                job_id: id.clone(),
                index: 0,
            },
            &cancel,
        )
        .await
        .expect("log")
    else {
        panic!("expected review log");
    };
    assert!(prompt.text.contains("\"tools\""));

    let CommandResult::ReviewSessions { sessions } = backend
        .execute(Command::ListReviewSessions { repo }, &cancel)
        .await
        .expect("sessions")
    else {
        panic!("expected sessions");
    };
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, id);

    let CommandResult::ReviewSessionLoaded { view } = backend
        .execute(
            Command::LoadReviewSession {
                repo,
                session_id: id.clone(),
            },
            &cancel,
        )
        .await
        .expect("load session")
    else {
        panic!("expected session");
    };
    assert_eq!(view.job.state, git_centola_types::ReviewJobState::Done);

    let CommandResult::ReviewPaused { paused } = backend
        .execute(
            Command::PauseReview {
                repo,
                job_id: id.clone(),
            },
            &cancel,
        )
        .await
        .expect("pause")
    else {
        panic!("expected pause result");
    };
    assert!(!paused, "a finished review cannot be paused");

    let error = backend
        .execute(
            Command::PostReviewComments {
                repo,
                iid: 0,
                comments: Vec::new(),
                diff_refs: git_centola_types::DiffRefs {
                    base_sha: String::new(),
                    head_sha: head,
                    start_sha: String::new(),
                },
                forge: None,
            },
            &cancel,
        )
        .await
        .expect_err("local commit reviews cannot post");
    assert!(error.to_string().contains("Missing request number"));

    let CommandResult::ReviewSessionDeleted { deleted } = backend
        .execute(
            Command::DeleteReviewSession {
                repo,
                session_id: id,
            },
            &cancel,
        )
        .await
        .expect("delete")
    else {
        panic!("expected delete");
    };
    assert!(deleted);
}

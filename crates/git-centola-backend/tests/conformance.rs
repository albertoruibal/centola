use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output};

use git_centola_backend::{AppPaths, Backend};
use git_centola_types::{Command, CommandKind, CommandResult};
use tempfile::TempDir;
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

fn backend(home: &Path) -> Backend {
    Backend::new(AppPaths::from_roots(
        home.join("config"),
        home.join("state"),
    ))
    .expect("backend")
}

fn repo_id(result: CommandResult) -> git_centola_types::RepoId {
    let CommandResult::RepoOpened { repo } = result else {
        panic!("expected RepoOpened");
    };
    repo.id
}

/// Golden fixtures for the read-only command surface. These snapshots are the
/// recorded parity evidence for the backend routes that the desktop app and the
/// headless CLI both consume.
#[tokio::test]
async fn golden_read_commands() {
    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Initial commit"]);
    fixture.write("README.md", "hello\nsecond\n");
    git(&fixture.root, &["commit", "-am", "Second commit"]);
    git(&fixture.root, &["branch", "feature"]);
    git(&fixture.root, &["tag", "v1.0.0"]);
    git(
        &fixture.root,
        &["remote", "add", "origin", "https://example.com/repo.git"],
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

    let log = backend
        .execute(Command::Log { repo, limit: 10 }, &cancel)
        .await
        .expect("log");
    let CommandResult::Log { commits } = &log else {
        panic!("expected log");
    };
    let head = commits[0].id.clone();

    let details = backend
        .execute(
            Command::CommitDetails {
                repo,
                id: head.clone(),
            },
            &cancel,
        )
        .await
        .expect("commit details");
    insta::assert_json_snapshot!("golden_commit_details", details);

    let diff = backend
        .execute(
            Command::Diff {
                repo,
                id: head.clone(),
                path: "README.md".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("diff");
    insta::assert_json_snapshot!("golden_diff", diff);

    let contents = backend
        .execute(
            Command::FileContents {
                repo,
                hash: Some(head),
                path: "README.md".to_owned(),
                old_path: None,
            },
            &cancel,
        )
        .await
        .expect("file contents");
    insta::assert_json_snapshot!("golden_file_contents", contents);

    let refs = backend
        .execute(Command::Refs { repo }, &cancel)
        .await
        .expect("refs");
    insta::assert_json_snapshot!("golden_refs", refs);

    let remotes = backend
        .execute(Command::Remotes { repo }, &cancel)
        .await
        .expect("remotes");
    insta::assert_json_snapshot!("golden_remotes", remotes);

    let plan = backend
        .execute(
            Command::RebasePlan {
                repo,
                onto: "HEAD~1".to_owned(),
            },
            &cancel,
        )
        .await
        .expect("rebase plan");
    insta::assert_json_snapshot!("golden_rebase_plan", plan);

    fixture.write("README.md", "hello\nsecond\nworktree\n");
    let worktree_diff = backend
        .execute(
            Command::WorktreeDiff {
                repo,
                path: "README.md".to_owned(),
                old_path: None,
            },
            &cancel,
        )
        .await
        .expect("worktree diff");
    insta::assert_json_snapshot!("golden_worktree_diff", worktree_diff);

    let settings = backend
        .execute(Command::GetSettings, &cancel)
        .await
        .expect("settings");
    insta::assert_json_snapshot!("golden_settings", settings);

    let sessions = backend
        .execute(Command::ListSessions { repo }, &cancel)
        .await
        .expect("sessions");
    insta::assert_json_snapshot!("golden_sessions", sessions);
}

/// The parity matrix is the cutover checklist. Keep every command kind listed
/// with its wire-facing name so the document cannot silently fall out of date as
/// the command surface grows.
#[test]
fn every_command_kind_is_in_the_parity_matrix() {
    let matrix = include_str!("../../../docs/parity.md");
    let mut missing = Vec::new();
    for kind in CommandKind::ALL {
        if !matrix.contains(&format!("`{}`", kind.as_str())) {
            missing.push(kind.as_str());
        }
    }
    assert!(
        missing.is_empty(),
        "commands missing from docs/parity.md: {missing:?}"
    );

    let unique: std::collections::BTreeSet<_> =
        CommandKind::ALL.iter().map(|kind| kind.as_str()).collect();
    assert_eq!(
        unique.len(),
        CommandKind::ALL.len(),
        "every command kind needs a unique display name"
    );
}

#[tokio::test]
async fn settings_never_serialize_secrets_over_the_wire() {
    let fixture = Fixture::new();
    fixture.write("README.md", "hello\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-m", "Initial commit"]);

    let home = tempfile::tempdir().expect("home");
    let mut backend = backend(home.path());
    let cancel = CancellationToken::new();
    backend
        .execute(
            Command::UpdateSettings {
                patch: Box::new(git_centola_types::SettingsPatch {
                    ai: Some(git_centola_types::AiSettingsPatch {
                        providers: Some(vec![git_centola_types::ProviderPatch {
                            api_key: Some("sk-super-secret".to_owned()),
                            ..git_centola_types::ProviderPatch::default()
                        }]),
                        ..git_centola_types::AiSettingsPatch::default()
                    }),
                    gitlab: Some(git_centola_types::GitLabPatch {
                        token: Some("gitlab-secret".to_owned()),
                        ..git_centola_types::GitLabPatch::default()
                    }),
                    github: Some(git_centola_types::GitHubPatch {
                        token: Some("github-secret".to_owned()),
                        ..git_centola_types::GitHubPatch::default()
                    }),
                    ..git_centola_types::SettingsPatch::default()
                }),
            },
            &cancel,
        )
        .await
        .expect("update settings");

    let settings = backend
        .execute(Command::GetSettings, &cancel)
        .await
        .expect("settings");
    insta::assert_json_snapshot!("golden_masked_settings", settings);
    let wire = serde_json::to_string(&settings).expect("json");
    for secret in ["sk-super-secret", "gitlab-secret", "github-secret"] {
        assert!(!wire.contains(secret), "wire leaked {secret}: {wire}");
    }
    assert!(wire.contains("\"has_token\":true"), "{wire}");
}

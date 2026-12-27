use super::*;
use crate::common::*;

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
                models: Some(vec![git_centola_types::ProviderModel {
                    id: "llama".to_owned(),
                    context_window: 8192,
                    max_tokens: 1024,
                    tool_result_chars: 2048,
                }]),
                api_key: Some("secret".to_owned()),
            }]),
            preferred_model: Some(Some(git_centola_types::ModelRef {
                provider_id: "p1".to_owned(),
                model_id: "llama".to_owned(),
            })),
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
            preferred_model: None,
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
    assert!(!serialized.contains("\"secret\""), "{serialized}");
    assert!(!serialized.contains("gh-secret"), "{serialized}");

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
async fn persists_firecrawl_and_dockerfile_before_firecrawl_is_usable() {
    let home = tempfile::tempdir().expect("home");
    let mut first = backend(home.path());
    let cancel = CancellationToken::new();

    first
        .execute(
            Command::UpdateSettings {
                patch: Box::new(git_centola_types::SettingsPatch {
                    dockerfile: Some("FROM custom-image\n".to_owned()),
                    docker_network: Some(false),
                    function_plugins: Some(git_centola_types::FunctionPluginsPatch {
                        firecrawl: Some(git_centola_types::FirecrawlPluginPatch {
                            enabled: Some(true),
                            url: Some("http://localhost:3002/".to_owned()),
                            api_key: Some("fc-secret".to_owned()),
                        }),
                        ask_user: None,
                        browser: None,
                    }),
                    ..git_centola_types::SettingsPatch::default()
                }),
            },
            &cancel,
        )
        .await
        .expect("update settings");

    let mut reloaded = backend(home.path());
    let CommandResult::SettingsLoaded { settings } = reloaded
        .execute(Command::GetSettings, &cancel)
        .await
        .expect("reload settings")
    else {
        panic!("expected settings loaded");
    };
    assert_eq!(settings.dockerfile, "FROM custom-image\n");
    assert!(settings.function_plugins.firecrawl.enabled);
    assert_eq!(
        settings.function_plugins.firecrawl.url,
        "http://localhost:3002"
    );
    assert!(settings.function_plugins.firecrawl.has_api_key);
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

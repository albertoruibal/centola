use super::*;
use crate::common::*;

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
                            models: Some(vec![git_centola_types::ProviderModel {
                                id: "model".to_owned(),
                                context_window: 8192,
                                max_tokens: 1024,
                                tool_result_chars: 2048,
                            }]),
                            ..git_centola_types::ProviderPatch::default()
                        }]),
                        preferred_model: Some(Some(git_centola_types::ModelRef {
                            provider_id: "p1".to_owned(),
                            model_id: "model".to_owned(),
                        })),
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
                instructions: None,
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

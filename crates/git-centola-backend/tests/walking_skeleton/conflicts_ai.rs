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

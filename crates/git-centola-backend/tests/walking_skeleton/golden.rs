use super::*;
use crate::common::*;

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

use super::*;

pub(crate) struct Fixture {
    pub(crate) _directory: TempDir,
    pub(crate) root: PathBuf,
}

impl Fixture {
    pub(crate) fn new() -> Self {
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

    pub(crate) fn write(&self, path: &str, contents: &str) {
        fs::write(self.root.join(path), contents).expect("write file");
    }
}

pub(crate) fn git(cwd: &Path, args: &[&str]) -> Output {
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

pub(crate) fn rev(cwd: &Path, reference: &str) -> String {
    String::from_utf8(git(cwd, &["rev-parse", reference]).stdout)
        .expect("utf8")
        .trim()
        .to_owned()
}

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

pub(crate) fn backend(home: &Path) -> Backend {
    Backend::new(AppPaths::from_roots(
        home.join("config"),
        home.join("state"),
    ))
    .expect("backend")
}

pub(crate) async fn spawn_completion_server(content: &'static str) -> String {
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

pub(crate) fn repo_id(result: CommandResult) -> git_centola_types::RepoId {
    let CommandResult::RepoOpened { repo } = result else {
        panic!("expected RepoOpened");
    };
    repo.id
}

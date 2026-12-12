use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;

#[derive(Clone)]
struct Route {
    path: &'static str,
    status: u16,
    body: &'static str,
}

async fn spawn_server(routes: Vec<Route>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let routes = routes.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 8192];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let path = request
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .split('?')
                    .next()
                    .unwrap_or("/")
                    .to_owned();
                let route = routes
                    .into_iter()
                    .find(|route| route.path == path)
                    .unwrap_or(Route {
                        path: "/",
                        status: 404,
                        body: "{}",
                    });
                let status = match route.status {
                    200 => "200 OK",
                    422 => "422 Unprocessable Entity",
                    _ => "500 Internal Server Error",
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    route.body.len(),
                    route.body
                );
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });
    format!("http://{address}")
}

fn account(kind: ForgeKind, base_url: String, project: &str) -> ForgeAccount {
    ForgeAccount {
        kind,
        base_url,
        token: "token".to_owned(),
        project: Some(project.to_owned()),
    }
}

#[tokio::test]
async fn lists_gitlab_requests() {
    let base = spawn_server(vec![
            Route {
                path: "/api/v4/projects/group%2Fproject/merge_requests",
                status: 200,
                body: r#"[{"iid":3,"title":"Add feature","author":{"name":"Ada"},"source_branch":"topic","target_branch":"main","state":"opened","web_url":"https://gitlab.com/group/project/-/merge_requests/3","updated_at":"2026-01-01","draft":true}]"#,
            },
            Route {
                path: "/api/v4/projects/group%2Fproject/merge_requests/3/approvals",
                status: 200,
                body: r#"{"approved":true,"approvals_required":2,"approved_by":[{"user":{"username":"ada"}},{"user":{"username":"grace"}}]}"#,
            },
        ])
        .await;

    let requests = list_requests(
        &account(ForgeKind::GitLab, base, "group/project"),
        &CancellationToken::new(),
    )
    .await
    .expect("requests");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].iid, 3);
    assert_eq!(requests[0].author, "Ada");
    assert!(requests[0].draft);
    assert!(requests[0].approved);
    assert_eq!(requests[0].approvals, 2);
    assert_eq!(requests[0].approvals_required, 2);
}

#[tokio::test]
async fn lists_github_requests_with_approvals() {
    let base = spawn_server(vec![
            Route {
                path: "/repos/owner/repo/pulls",
                status: 200,
                body: r#"[{"number":4,"title":"Fix","user":{"login":"octocat"},"head":{"ref":"topic","sha":"head"},"base":{"ref":"main","sha":"base"},"state":"open","html_url":"https://github.com/owner/repo/pull/4","updated_at":"2026-01-01","draft":false}]"#,
            },
            Route {
                path: "/repos/owner/repo/pulls/4/reviews",
                status: 200,
                body: r#"[{"id":1,"state":"APPROVED","user":{"login":"ada"}},{"id":2,"state":"COMMENTED","user":{"login":"grace"}}]"#,
            },
        ])
        .await;

    let requests = list_requests(
        &account(ForgeKind::GitHub, base, "owner/repo"),
        &CancellationToken::new(),
    )
    .await
    .expect("requests");
    assert_eq!(requests.len(), 1);
    assert!(requests[0].approved);
    assert_eq!(requests[0].approvals, 1);
    assert_eq!(requests[0].approvals_required, 0);
}

#[tokio::test]
async fn github_changes_requested_blocks_approval() {
    let base = spawn_server(vec![
            Route {
                path: "/repos/owner/repo/pulls",
                status: 200,
                body: r#"[{"number":4,"title":"Fix","user":{"login":"octocat"},"head":{"ref":"topic","sha":"head"},"base":{"ref":"main","sha":"base"},"state":"open","html_url":"https://github.com/owner/repo/pull/4","updated_at":"2026-01-01","draft":false}]"#,
            },
            Route {
                path: "/repos/owner/repo/pulls/4/reviews",
                status: 200,
                body: r#"[{"id":1,"state":"APPROVED","user":{"login":"ada"}},{"id":2,"state":"CHANGES_REQUESTED","user":{"login":"grace"}}]"#,
            },
        ])
        .await;

    let requests = list_requests(
        &account(ForgeKind::GitHub, base, "owner/repo"),
        &CancellationToken::new(),
    )
    .await
    .expect("requests");
    assert!(!requests[0].approved);
    assert_eq!(requests[0].approvals, 1);
}

#[tokio::test]
async fn fetches_gitlab_changes() {
    let base = spawn_server(vec![Route {
            path: "/api/v4/projects/group%2Fproject/merge_requests/3/changes",
            status: 200,
            body: r#"{"iid":3,"title":"Add feature","author":{"name":"Ada"},"source_branch":"topic","target_branch":"main","state":"opened","web_url":"https://gitlab.com/group/project/-/merge_requests/3","updated_at":"2026-01-01","draft":false,"changes":[{"old_path":"a.txt","new_path":"a.txt","new_file":false,"deleted_file":false,"renamed_file":false,"diff":"@@ -1 +1 @@"}],"diff_refs":{"base_sha":"base","head_sha":"head","start_sha":"start"}}"#,
        }])
        .await;

    let changes = get_changes(
        &account(ForgeKind::GitLab, base, "group/project"),
        3,
        &CancellationToken::new(),
    )
    .await
    .expect("changes");
    assert_eq!(changes.forge, ForgeKind::GitLab);
    assert_eq!(changes.mr.iid, 3);
    assert_eq!(changes.files.len(), 1);
    assert_eq!(changes.diff_refs.head_sha, "head");
}

#[tokio::test]
async fn fetches_github_changes_with_files() {
    let base = spawn_server(vec![
            Route {
                path: "/repos/owner/repo/pulls/4",
                status: 200,
                body: r#"{"number":4,"title":"Fix","user":{"login":"octocat"},"head":{"ref":"topic","sha":"head"},"base":{"ref":"main","sha":"base"},"state":"open","html_url":"https://github.com/owner/repo/pull/4","updated_at":"2026-01-01","draft":false}"#,
            },
            Route {
                path: "/repos/owner/repo/pulls/4/files",
                status: 200,
                body: r#"[{"filename":"src/main.rs","status":"modified","patch":"@@ -1 +1 @@"}]"#,
            },
        ])
        .await;

    let changes = get_changes(
        &account(ForgeKind::GitHub, base, "owner/repo"),
        4,
        &CancellationToken::new(),
    )
    .await
    .expect("changes");
    assert_eq!(changes.forge, ForgeKind::GitHub);
    assert_eq!(changes.mr.state, "opened");
    assert_eq!(changes.files[0].new_path, "src/main.rs");
    assert_eq!(changes.diff_refs.base_sha, "base");
    assert_eq!(changes.diff_refs.start_sha, "base");
}

#[tokio::test]
async fn tests_and_approves_github() {
    let base = spawn_server(vec![
        Route {
            path: "/user",
            status: 200,
            body: r#"{"login":"octocat"}"#,
        },
        Route {
            path: "/repos/owner/repo/pulls/4/reviews",
            status: 200,
            body: r#"{}"#,
        },
    ])
    .await;
    let account = account(ForgeKind::GitHub, base, "owner/repo");

    let username = test(&account, &CancellationToken::new())
        .await
        .expect("test");
    assert_eq!(username, "octocat");
    approve(&account, 4, &CancellationToken::new())
        .await
        .expect("approve");
}

#[tokio::test]
async fn preserves_forge_error_text() {
    let base = spawn_server(vec![Route {
        path: "/repos/owner/repo/pulls/4/reviews",
        status: 422,
        body: r#"{"message":"review not allowed"}"#,
    }])
    .await;

    let error = approve(
        &account(ForgeKind::GitHub, base, "owner/repo"),
        4,
        &CancellationToken::new(),
    )
    .await
    .expect_err("must fail");
    assert!(
        error.to_string().contains(
            "GitHub POST /repos/owner/repo/pulls/4/reviews → 422: \"review not allowed\""
        )
    );
}

#[test]
fn extracts_upstream_error_messages() {
    assert_eq!(upstream_message(r#"{"message":"bad"}"#), "\"bad\"");
    assert_eq!(upstream_message(r#"{"error":"nope"}"#), "nope");
    assert_eq!(upstream_message("plain text"), "plain text");
}

#[test]
fn encodes_projects_and_repos() {
    assert_eq!(encode_component("group/project"), "group%2Fproject");
    assert_eq!(encode_repo("owner/repo"), "owner/repo");
    assert_eq!(encode_component("a b"), "a%20b");
}

#[test]
fn maps_gitlab_and_github_requests() {
    let gitlab = serde_json::json!({
        "iid": 3,
        "title": "Title",
        "author": { "name": "Ada" },
        "source_branch": "topic",
        "target_branch": "main",
        "state": "opened",
        "web_url": "https://gitlab.com/o/r/-/merge_requests/3",
        "updated_at": "2026-01-01",
        "draft": true
    });
    let request = map_gitlab_request(gitlab.as_object().expect("object"));
    assert_eq!(request.iid, 3);
    assert_eq!(request.author, "Ada");
    assert!(request.draft);

    let github = serde_json::json!({
        "number": 4,
        "title": "Title",
        "user": { "login": "octocat" },
        "head": { "ref": "topic", "sha": "head" },
        "base": { "ref": "main", "sha": "base" },
        "state": "open",
        "html_url": "https://github.com/o/r/pull/4",
        "updated_at": "2026-01-01",
        "draft": false
    });
    let request = map_github_request(github.as_object().expect("object"));
    assert_eq!(request.iid, 4);
    assert_eq!(request.state, "opened");
    assert_eq!(request.source_branch, "topic");
}

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::*;
use crate::agent::plugins::FunctionPlugins;
use crate::agent::tools::ToolCall;
use crate::agent::workspace::AgentWorkspace;
use crate::error::BackendError;
use crate::exec::run_git_checked;

fn no_plugins() -> &'static FunctionPlugins {
    static PLUGINS: std::sync::OnceLock<FunctionPlugins> = std::sync::OnceLock::new();
    PLUGINS.get_or_init(FunctionPlugins::default)
}

async fn fixture() -> (tempfile::TempDir, tempfile::TempDir, AgentWorkspace) {
    let repo = tempfile::tempdir().expect("repo");
    git(repo.path(), &["init", "-q"]).await;
    git(repo.path(), &["config", "user.email", "test@example.com"]).await;
    git(repo.path(), &["config", "user.name", "Test"]).await;
    fs::write(repo.path().join("tracked.txt"), "tracked\n").expect("file");
    git(repo.path(), &["add", "-A"]).await;
    git(repo.path(), &["commit", "-qm", "init"]).await;

    let parent = tempfile::tempdir().expect("worktree parent");
    let workspace = AgentWorkspace::provision(repo.path(), "HEAD", "tools", Some(parent.path()))
        .await
        .expect("workspace");
    (repo, parent, workspace)
}

async fn git(repo: &Path, args: &[&str]) {
    let cancel = CancellationToken::new();
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    run_git_checked(repo, &args, &cancel)
        .await
        .expect("git command");
}

fn call(name: &str, args: Value) -> ToolCall {
    ToolCall {
        id: "call-1".to_owned(),
        name: name.to_owned(),
        args,
    }
}

async fn run(
    context: &AgentToolContext<'_>,
    name: &str,
    args: Value,
) -> Result<AgentToolOutcome, BackendError> {
    execute(context, &call(name, args), &CancellationToken::new()).await
}

#[tokio::test]
async fn writes_reads_and_edits_inside_the_worktree() {
    let (_repo, _parent, workspace) = fixture().await;
    let context = AgentToolContext {
        workspace: &workspace,
        sandbox: None,
        plugins: no_plugins(),
        exec_timeout_ms: 120_000,
        tool_result_chars: 10_000,
        mode: None,
    };

    let outcome = run(
        &context,
        "write_file",
        json!({ "path": "src/new.rs", "content": "fn a() {}\n" }),
    )
    .await
    .expect("write");
    assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("src/new.rs")));
    assert_eq!(
        fs::read_to_string(workspace.root.join("src/new.rs")).expect("file"),
        "fn a() {}\n"
    );

    let outcome = run(&context, "read_file", json!({ "path": "src/new.rs" }))
        .await
        .expect("read");
    assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("fn a()")));

    let outcome = run(
        &context,
        "edit_file",
        json!({
            "path": "src/new.rs",
            "old_string": "fn a()",
            "new_string": "fn b()"
        }),
    )
    .await
    .expect("edit");
    assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("applied edit")));
    assert_eq!(
        fs::read_to_string(workspace.root.join("src/new.rs")).expect("file"),
        "fn b() {}\n"
    );

    workspace.discard().await.expect("discard");
}

#[tokio::test]
async fn reads_see_uncommitted_edits_and_list_includes_untracked() {
    let (_repo, _parent, workspace) = fixture().await;
    let context = AgentToolContext {
        workspace: &workspace,
        sandbox: None,
        plugins: no_plugins(),
        exec_timeout_ms: 120_000,
        tool_result_chars: 10_000,
        mode: None,
    };

    run(
        &context,
        "write_file",
        json!({ "path": "fresh.txt", "content": "needle\n" }),
    )
    .await
    .expect("write");

    let outcome = run(&context, "read_file", json!({ "path": "fresh.txt" }))
        .await
        .expect("read");
    assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("needle")));

    let outcome = run(&context, "list_files", json!({})).await.expect("list");
    assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("fresh.txt")));

    let outcome = run(&context, "search_code", json!({ "pattern": "needle" }))
        .await
        .expect("search");
    assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("fresh.txt")));

    workspace.discard().await.expect("discard");
}

#[tokio::test]
async fn rejects_paths_outside_the_worktree() {
    let (_repo, _parent, workspace) = fixture().await;
    let context = AgentToolContext {
        workspace: &workspace,
        sandbox: None,
        plugins: no_plugins(),
        exec_timeout_ms: 120_000,
        tool_result_chars: 10_000,
        mode: None,
    };

    let error = run(
        &context,
        "write_file",
        json!({ "path": "../evil.txt", "content": "x" }),
    )
    .await
    .expect_err("outside path");
    assert!(error.to_string().contains("outside"));

    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().expect("outside");
        std::os::unix::fs::symlink(outside.path(), workspace.root.join("escape")).expect("symlink");
        let error = run(
            &context,
            "write_file",
            json!({ "path": "escape/evil.txt", "content": "x" }),
        )
        .await
        .expect_err("symlink escape");
        assert!(error.to_string().contains("outside"));
        assert!(!outside.path().join("evil.txt").exists());
    }

    workspace.discard().await.expect("discard");
}

#[tokio::test]
async fn edit_requires_a_unique_match() {
    let (_repo, _parent, workspace) = fixture().await;
    let context = AgentToolContext {
        workspace: &workspace,
        sandbox: None,
        plugins: no_plugins(),
        exec_timeout_ms: 120_000,
        tool_result_chars: 10_000,
        mode: None,
    };

    run(
        &context,
        "write_file",
        json!({ "path": "dup.txt", "content": "aa\naa\n" }),
    )
    .await
    .expect("write");

    let outcome = run(
        &context,
        "edit_file",
        json!({ "path": "dup.txt", "old_string": "aa", "new_string": "bb" }),
    )
    .await
    .expect("edit");
    assert!(
        matches!(outcome, AgentToolOutcome::Result(text) if text.contains("matches 2 times at lines 1, 2")
            && text.contains("replace_all=true"))
    );
    assert_eq!(
        fs::read_to_string(workspace.root.join("dup.txt")).expect("file"),
        "aa\naa\n"
    );

    workspace.discard().await.expect("discard");
}

#[tokio::test]
async fn edit_not_found_reports_closest_current_lines() {
    let (_repo, _parent, workspace) = fixture().await;
    let context = AgentToolContext {
        workspace: &workspace,
        sandbox: None,
        plugins: no_plugins(),
        exec_timeout_ms: 120_000,
        tool_result_chars: 10_000,
        mode: None,
    };

    run(
        &context,
        "write_file",
        json!({ "path": "stale.txt", "content": "fn alpha() {\n    let value = 1;\n}\n" }),
    )
    .await
    .expect("write");

    let outcome = run(
        &context,
        "edit_file",
        json!({
            "path": "stale.txt",
            "old_string": "fn alpha() {\n    let value = 2;\n}",
            "new_string": "fn alpha() {\n    let value = 3;\n}"
        }),
    )
    .await
    .expect("stale edit");
    let AgentToolOutcome::Result(text) = outcome else {
        panic!("expected result, got {outcome:?}");
    };
    assert!(text.contains("old_string not found in stale.txt"), "{text}");
    assert!(text.contains("Closest match starts at line 1"), "{text}");
    assert!(text.contains("First difference is at line 2"), "{text}");
    assert!(text.contains("let value = 2;"), "{text}");
    assert!(text.contains("let value = 1;"), "{text}");
    assert!(text.contains("read_file"), "{text}");
    assert_eq!(
        fs::read_to_string(workspace.root.join("stale.txt")).expect("file"),
        "fn alpha() {\n    let value = 1;\n}\n"
    );

    workspace.discard().await.expect("discard");
}

#[tokio::test]
async fn edit_can_replace_every_occurrence() {
    let (_repo, _parent, workspace) = fixture().await;
    let context = AgentToolContext {
        workspace: &workspace,
        sandbox: None,
        plugins: no_plugins(),
        exec_timeout_ms: 120_000,
        tool_result_chars: 10_000,
        mode: None,
    };

    run(
        &context,
        "write_file",
        json!({ "path": "dup.txt", "content": "aa\naa\n" }),
    )
    .await
    .expect("write");

    let outcome = run(
        &context,
        "edit_file",
        json!({
            "path": "dup.txt",
            "old_string": "aa",
            "new_string": "bb",
            "replace_all": true
        }),
    )
    .await
    .expect("edit");
    assert!(
        matches!(outcome, AgentToolOutcome::Result(text) if text.contains("applied edit (2 occurrences at lines 1, 2"))
    );
    assert_eq!(
        fs::read_to_string(workspace.root.join("dup.txt")).expect("file"),
        "bb\nbb\n"
    );

    workspace.discard().await.expect("discard");
}

#[tokio::test]
async fn edit_can_apply_multiple_replacements_atomically() {
    let (_repo, _parent, workspace) = fixture().await;
    let context = AgentToolContext {
        workspace: &workspace,
        sandbox: None,
        plugins: no_plugins(),
        exec_timeout_ms: 120_000,
        tool_result_chars: 10_000,
        mode: None,
    };

    run(
        &context,
        "write_file",
        json!({ "path": "multi.txt", "content": "alpha\nbeta\nbeta\n" }),
    )
    .await
    .expect("write");

    let outcome = run(
        &context,
        "edit_file",
        json!({
            "path": "multi.txt",
            "edits": [
                { "old_string": "alpha", "new_string": "ALPHA" },
                { "old_string": "beta", "new_string": "BETA", "replace_all": true }
            ]
        }),
    )
    .await
    .expect("batch edit");
    assert!(
        matches!(&outcome, AgentToolOutcome::Result(text) if text.contains("applied 2 edits")),
        "{outcome:?}"
    );
    assert_eq!(
        fs::read_to_string(workspace.root.join("multi.txt")).expect("file"),
        "ALPHA\nBETA\nBETA\n"
    );

    let outcome = run(
        &context,
        "edit_file",
        json!({
            "path": "multi.txt",
            "edits": [
                { "old_string": "ALPHA", "new_string": "first" },
                { "old_string": "missing", "new_string": "second" }
            ]
        }),
    )
    .await
    .expect("failed batch edit");
    assert!(
        matches!(&outcome, AgentToolOutcome::Result(text) if text.contains("no changes written")),
        "{outcome:?}"
    );
    assert_eq!(
        fs::read_to_string(workspace.root.join("multi.txt")).expect("file"),
        "ALPHA\nBETA\nBETA\n"
    );

    workspace.discard().await.expect("discard");
}

#[tokio::test]
async fn todo_ask_and_finish_are_control_outcomes() {
    let (_repo, _parent, workspace) = fixture().await;
    let context = AgentToolContext {
        workspace: &workspace,
        sandbox: None,
        plugins: no_plugins(),
        exec_timeout_ms: 120_000,
        tool_result_chars: 10_000,
        mode: None,
    };

    let outcome = run(
        &context,
        "todo_write",
        json!({ "items": [
                { "text": "a", "status": "pending" },
                { "text": "b", "status": "in_progress" },
                { "text": "c", "status": "done" }
            ] }),
    )
    .await
    .expect("todo");
    assert!(matches!(outcome, AgentToolOutcome::UpdateTodos(items) if items.len() == 3));

    // With the plugin off, ask_user falls through to the unknown-tool result.
    let outcome = run(
        &context,
        "ask_user",
        json!({ "question": "pick", "options": [{ "label": "a" }, { "label": "b" }] }),
    )
    .await
    .expect("ask");
    assert!(
        matches!(&outcome, AgentToolOutcome::Result(text) if text.contains("unknown tool: ask_user")),
        "{outcome:?}"
    );

    let ask_plugins = ask_user_plugins();
    let ask_context = AgentToolContext {
        plugins: &ask_plugins,
        ..context
    };
    let outcome = run(
        &ask_context,
        "ask_user",
        json!({ "question": "pick", "options": [{ "label": "a" }, { "label": "b" }] }),
    )
    .await
    .expect("ask");
    assert!(matches!(outcome, AgentToolOutcome::AskUser(request) if request.options.len() == 2));

    let error = run(
        &ask_context,
        "ask_user",
        json!({ "question": "pick", "options": [{ "label": "a" }] }),
    )
    .await
    .expect_err("one option");
    assert!(error.to_string().contains("2..=5"));

    let outcome = run(&context, "finish", json!({ "summary": "done" }))
        .await
        .expect("finish");
    assert!(matches!(outcome, AgentToolOutcome::Finish { summary } if summary == "done"));

    workspace.discard().await.expect("discard");
}

fn ask_user_plugins() -> FunctionPlugins {
    let mut settings = crate::config::Settings::default();
    settings.function_plugins.ask_user.enabled = true;
    let dir = std::env::temp_dir().join("centola-coder-ask-user-tool-tests");
    FunctionPlugins::resolve_lenient(&settings, false, &dir)
}

#[tokio::test]
async fn scratch_commit_commits_and_bash_degrades_without_sandbox() {
    let (_repo, _parent, workspace) = fixture().await;
    let context = AgentToolContext {
        workspace: &workspace,
        sandbox: None,
        plugins: no_plugins(),
        exec_timeout_ms: 120_000,
        tool_result_chars: 10_000,
        mode: None,
    };

    run(
        &context,
        "write_file",
        json!({ "path": "file.txt", "content": "changed\n" }),
    )
    .await
    .expect("write");
    let outcome = run(&context, "scratch_commit", json!({ "message": "change" }))
        .await
        .expect("commit");
    assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.starts_with("committed ")));
    assert_eq!(workspace.commits().await.expect("commits").len(), 1);

    let outcome = run(&context, "bash", json!({ "command": "echo hi" }))
        .await
        .expect("bash");
    assert!(matches!(outcome, AgentToolOutcome::Result(text) if text.contains("unavailable")));

    workspace.discard().await.expect("discard");
}

#[tokio::test]
async fn read_file_numbers_lines_and_returns_a_continuation_hint() {
    let (_repo, _parent, workspace) = fixture().await;
    let context = AgentToolContext {
        workspace: &workspace,
        sandbox: None,
        plugins: no_plugins(),
        exec_timeout_ms: 120_000,
        tool_result_chars: 90,
        mode: None,
    };
    run(
        &context,
        "write_file",
        json!({ "path": "lines.txt", "content": "one\ntwo\nthree\nfour\nfive\n" }),
    )
    .await
    .expect("write");

    let outcome = run(&context, "read_file", json!({ "path": "lines.txt" }))
        .await
        .expect("read");
    let AgentToolOutcome::Result(text) = outcome else {
        panic!("expected read result");
    };
    assert!(text.starts_with("1: one"), "{text}");
    assert!(text.chars().count() <= 90, "{text}");
    let next = text
        .rsplit("startLine=")
        .next()
        .and_then(|tail| tail.split_whitespace().next())
        .and_then(|value| value.parse::<usize>().ok())
        .expect("continuation startLine");

    let outcome = run(
        &context,
        "read_file",
        json!({ "path": "lines.txt", "startLine": next }),
    )
    .await
    .expect("read next page");
    let AgentToolOutcome::Result(text) = outcome else {
        panic!("expected read result");
    };
    assert!(text.starts_with(&format!("{next}: ")), "{text}");

    workspace.discard().await.expect("discard");
}

#[tokio::test]
async fn plan_mode_refuses_build_commands_before_the_sandbox() {
    let (_repo, _parent, workspace) = fixture().await;
    let context = AgentToolContext {
        workspace: &workspace,
        sandbox: None,
        plugins: no_plugins(),
        exec_timeout_ms: 120_000,
        tool_result_chars: 10_000,
        mode: Some(git_centola_types::AgentTaskMode::Plan),
    };

    let outcome = run(
        &context,
        "bash",
        json!({ "command": "timeout 180 cargo test --offline" }),
    )
    .await
    .expect("bash refusal");
    let AgentToolOutcome::Result(text) = outcome else {
        panic!("expected refusal result");
    };
    assert!(text.contains("inspection-only"), "{text}");
    assert!(!text.contains("unavailable in this run"), "{text}");

    workspace.discard().await.expect("discard");
}

#[tokio::test]
async fn ask_mode_refuses_build_commands_before_the_sandbox() {
    let (_repo, _parent, workspace) = fixture().await;
    let context = AgentToolContext {
        workspace: &workspace,
        sandbox: None,
        plugins: no_plugins(),
        exec_timeout_ms: 120_000,
        tool_result_chars: 10_000,
        mode: Some(git_centola_types::AgentTaskMode::Ask),
    };

    let outcome = run(
        &context,
        "bash",
        json!({ "command": "timeout 180 cargo test --offline" }),
    )
    .await
    .expect("bash refusal");
    let AgentToolOutcome::Result(text) = outcome else {
        panic!("expected refusal result");
    };
    assert!(text.contains("ask mode is inspection-only"), "{text}");
    assert!(text.contains("call finish with the answer"), "{text}");
    assert!(!text.contains("unavailable in this run"), "{text}");

    workspace.discard().await.expect("discard");
}

use super::branches::push_rejected;
use super::history::truncate_patch;
use super::*;

#[test]
fn parses_log_records() {
    let commits = parse_log(
        "abc\x1fabc\x1fAda\x1fada@example.com\x1f2026-01-01T00:00:00+00:00\x1fparent\x1fHEAD -> main, tag: v1\x1fFirst\x1e\
             def\x1fdef\x1fBen\x1fben@example.com\x1f2026-01-02T00:00:00+00:00\x1f\x1f\x1fSecond\n",
    );

    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].short_id, "abc");
    assert_eq!(commits[0].parents, vec!["parent"]);
    assert_eq!(commits[0].refs, vec!["HEAD -> main", "tag: v1"]);
    assert_eq!(commits[1].summary, "Second");
}

#[test]
fn parses_status_and_branch_counters() {
    let status =
        parse_status("## main...origin/main [ahead 2, behind 1]\0 M src/main.rs\0?? notes.txt\0");

    assert_eq!(status.branch.as_deref(), Some("main"));
    assert_eq!(status.upstream.as_deref(), Some("origin/main"));
    assert_eq!(status.ahead, 2);
    assert_eq!(status.behind, 1);
    assert!(!status.clean);
    assert_eq!(status.files.len(), 2);
    assert_eq!(status.files[0].path, "src/main.rs");
    assert_eq!(status.files[1].status.index, '?');
}

#[test]
fn parses_renames_without_phantom_entries() {
    let status = parse_status("## main\0R  RENAMED.md\0README.md\0A  weird\nname.txt\0");

    assert_eq!(status.files.len(), 2);
    assert_eq!(status.files[0].path, "RENAMED.md");
    assert_eq!(status.files[0].old_path.as_deref(), Some("README.md"));
    assert_eq!(status.files[1].path, "weird\nname.txt");
    assert_eq!(status.files[1].old_path, None);
}

#[tokio::test]
async fn rejects_option_like_push_and_pull_arguments() {
    let directory = tempfile::tempdir().expect("tempdir");
    let cancel = CancellationToken::new();
    let push_error = push(
        directory.path(),
        "--upload-pack=evil",
        "main",
        false,
        false,
        &cancel,
    )
    .await
    .expect_err("push must reject option-like remote");
    assert!(matches!(push_error, BackendError::InvalidInput(_)));
    let pull_error = pull(directory.path(), "origin", "--upload-pack=evil", &cancel)
        .await
        .expect_err("pull must reject option-like branch");
    assert!(matches!(pull_error, BackendError::InvalidInput(_)));
}

#[test]
fn classifies_non_fast_forward_push_rejections() {
    assert!(push_rejected(
        " ! [rejected]        main -> main (non-fast-forward)"
    ));
    assert!(push_rejected(
        " ! [rejected]        main -> main (fetch first)"
    ));
    assert!(push_rejected(
        " ! [rejected]        main -> main (stale info)"
    ));
    assert!(push_rejected(
        "error: failed to push some refs\nhint: Updates were rejected because the remote contains work"
    ));
    assert!(!push_rejected(
        " ! [remote rejected] main -> main (pre-receive hook declined)"
    ));
    assert!(!push_rejected("remote: Permission to repo denied"));
}

#[cfg(unix)]
#[test]
fn resolve_repo_path_rejects_symlinked_parent() {
    let root = tempfile::tempdir().expect("root");
    let outside = tempfile::tempdir().expect("outside");
    std::os::unix::fs::symlink(outside.path(), root.path().join("link")).expect("symlink");
    let error = resolve_repo_path(root.path(), "link/evil.txt", false)
        .expect_err("symlinked parent must be rejected");
    assert!(error.to_string().contains("outside"), "{error}");
}

#[test]
fn truncates_patches_on_char_boundaries() {
    let patch = "あ".repeat(20);
    let truncated = truncate_patch(&patch, 24);
    assert!(truncated.ends_with("… [truncated]"));
    assert!(truncated.starts_with('あ'));
    assert!(!truncated.contains('\u{fffd}'));
    assert!(truncated.len() <= 24);

    let tiny = truncate_patch(&patch, 4);
    assert_eq!(tiny, "あ");
}

#[tokio::test]
async fn selected_worktree_diffs_use_compact_hunks() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(root)
            .env("GIT_AUTHOR_NAME", "Centola Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
            .env("GIT_COMMITTER_NAME", "Centola Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    git(&["init", "--initial-branch=main"]);
    let original = (1..=100)
        .map(|line| format!("line {line}\n"))
        .collect::<String>();
    fs::write(root.join("file.txt"), &original).expect("write");
    git(&["add", "file.txt"]);
    git(&["commit", "-m", "base"]);
    let changed = original.replace("line 50\n", "line fifty\n");
    fs::write(root.join("file.txt"), changed).expect("write");

    let diff = selected_worktree_diffs(
        root,
        &["file.txt".to_owned()],
        12_000,
        &CancellationToken::new(),
    )
    .await
    .expect("diff");
    assert!(diff.contains("-line 50"), "{diff}");
    assert!(diff.contains("+line fifty"), "{diff}");
    assert!(diff.contains(" line 47"), "{diff}");
    assert!(diff.contains(" line 53"), "{diff}");
    assert!(!diff.contains(" line 1\n"), "{diff}");
}

#[test]
fn parses_unborn_and_detached_branches() {
    let unborn = parse_status("## No commits yet on main\0");
    assert_eq!(unborn.branch.as_deref(), Some("main"));

    let detached = parse_status("## HEAD (no branch)\0");
    assert!(detached.detached);
    assert!(detached.branch.is_none());
}

#[test]
fn parses_numstat_entries() {
    let files = parse_numstat("3\t1\tsrc/main.rs\0-\t-\timage.png\0");
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].path, "src/main.rs");
    assert_eq!(files[0].additions, 3);
    assert_eq!(files[0].deletions, 1);
    assert!(files[1].binary);

    let renamed =
        parse_numstat("0\t0\t\0old/src/日本.rs\0new/src/日本.rs\x001\t2\tnew/src/日本.rs\0");
    assert_eq!(renamed.len(), 2);
    assert_eq!(renamed[0].path, "new/src/日本.rs");
    assert_eq!(renamed[1].path, "new/src/日本.rs");
}

#[test]
fn parses_refs_and_stashes() {
    let refs = parse_refs(
        "refs/heads/main\tabc\tmain\t*\nrefs/remotes/origin/main\tabc\torigin/main\t\nrefs/tags/v1\tdef\tv1\t\n",
    );
    assert_eq!(refs.len(), 3);
    assert_eq!(refs[0].kind, RefKind::Branch);
    assert_eq!(refs[1].kind, RefKind::RemoteBranch);
    assert_eq!(refs[2].kind, RefKind::Tag);

    let stashes = parse_stashes("stash@{0}\tabc\tbase\tWIP on main\n");
    assert_eq!(stashes.len(), 1);
    assert_eq!(stashes[0].selector, "stash@{0}");
    assert_eq!(stashes[0].base, "base");
    assert_eq!(stashes[0].message, "WIP on main");
}

#[test]
fn parses_remotes_with_fetch_and_push_urls() {
    let remotes = parse_remotes(
        "origin\thttps://example.com/repo.git (fetch)\n\
             origin\thttps://example.com/repo.git (push)\n\
             upstream\thttps://example.com/upstream.git (fetch)\n",
    );
    assert_eq!(remotes.len(), 2);
    assert_eq!(remotes[0].name, "origin");
    assert_eq!(remotes[0].fetch_url, "https://example.com/repo.git");
    assert_eq!(remotes[0].push_url, "https://example.com/repo.git");
    assert_eq!(remotes[1].push_url, "https://example.com/upstream.git");
}

#[test]
fn parses_submodule_status_markers() {
    let submodules = parse_submodules(
        " abc123 vendor/lib (v1.0.0)\n\
             +def456 vendor/modified\n\
             -789abc vendor/missing\n\
             U012def vendor/conflict (heads/main)\n",
    );
    assert_eq!(submodules.len(), 4);
    assert_eq!(submodules[0].path, "vendor/lib");
    assert_eq!(submodules[0].state, SubmoduleState::Current);
    assert_eq!(submodules[0].describe.as_deref(), Some("v1.0.0"));
    assert_eq!(submodules[1].state, SubmoduleState::Modified);
    assert_eq!(submodules[2].state, SubmoduleState::Uninitialized);
    assert_eq!(submodules[3].state, SubmoduleState::Conflict);
}

#[test]
fn parses_worktree_porcelain() {
    let worktrees = parse_worktrees(
        "worktree /repo\n\
             HEAD abc123\n\
             branch refs/heads/main\n\
             \n\
             worktree /repo-feature\n\
             HEAD def456\n\
             detached\n\
             locked in use\n",
    );
    assert_eq!(worktrees.len(), 2);
    assert_eq!(worktrees[0].path, PathBuf::from("/repo"));
    assert_eq!(worktrees[0].branch.as_deref(), Some("main"));
    assert_eq!(worktrees[0].head.as_deref(), Some("abc123"));
    assert!(worktrees[1].detached);
    assert_eq!(worktrees[1].locked.as_deref(), Some("in use"));
}

#[test]
fn detects_unmerged_status_pairs() {
    for pair in [('U', 'U'), ('A', 'A'), ('D', 'D'), ('A', 'U'), ('U', 'D')] {
        assert!(
            StatusEntry {
                index: pair.0,
                worktree: pair.1,
            }
            .is_unmerged()
        );
    }
    assert!(
        !StatusEntry {
            index: ' ',
            worktree: 'M',
        }
        .is_unmerged()
    );
}

#[tokio::test]
async fn adds_paths_to_gitignore_once() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    let cancel = CancellationToken::new();

    let added = add_to_gitignore(root, &["notes.txt".to_owned()], &cancel)
        .await
        .expect("add");
    assert_eq!(added, vec!["/notes.txt".to_owned()]);
    assert_eq!(
        fs::read_to_string(root.join(".gitignore")).expect("read"),
        "/notes.txt\n"
    );

    let again = add_to_gitignore(root, &["notes.txt".to_owned()], &cancel)
        .await
        .expect("add again");
    assert!(again.is_empty());
    assert_eq!(
        fs::read_to_string(root.join(".gitignore")).expect("read"),
        "/notes.txt\n"
    );
}

#[tokio::test]
async fn appends_to_existing_gitignore_without_trailing_newline() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    fs::write(root.join(".gitignore"), "target").expect("write");

    let added = add_to_gitignore(
        root,
        &["build/".to_owned(), "weird[1]*.log".to_owned()],
        &CancellationToken::new(),
    )
    .await
    .expect("add");

    assert_eq!(
        added,
        vec!["/build/".to_owned(), "/weird\\[1\\]\\*.log".to_owned()]
    );
    assert_eq!(
        fs::read_to_string(root.join(".gitignore")).expect("read"),
        "target\n/build/\n/weird\\[1\\]\\*.log\n"
    );
}

#[tokio::test]
async fn rejects_gitignore_paths_outside_the_repository() {
    let directory = tempfile::tempdir().expect("tempdir");
    let error = add_to_gitignore(
        directory.path(),
        &["../escape.txt".to_owned()],
        &CancellationToken::new(),
    )
    .await
    .expect_err("must reject parent dir");
    assert!(matches!(error, BackendError::InvalidInput(_)));
    assert!(!directory.path().join(".gitignore").exists());
}

#[test]
fn builds_anchored_gitignore_patterns() {
    assert_eq!(
        gitignore::gitignore_pattern("dir/file.txt"),
        "/dir/file.txt"
    );
    assert_eq!(gitignore::gitignore_pattern("dist/"), "/dist/");
    assert_eq!(gitignore::gitignore_pattern("./a b.txt"), "/a b.txt");
    assert_eq!(
        gitignore::gitignore_pattern("a?b*c[d].txt"),
        "/a\\?b\\*c\\[d\\].txt"
    );
    assert_eq!(gitignore::gitignore_pattern("trailing "), "/trailing\\ ");
    assert_eq!(gitignore::gitignore_pattern("bad\nname"), "");
}

fn worktree_root() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("tempdir");
    fs::create_dir(directory.path().join(".git")).expect(".git marker");
    fs::create_dir_all(directory.path().join("src")).expect("src dir");
    fs::write(directory.path().join("src/main.rs"), "fn main() {}\n").expect("source file");
    fs::write(directory.path().join("README.md"), "hello\n").expect("readme");
    directory
}

#[test]
fn lists_directories_before_files_and_skips_git() {
    let root = worktree_root();
    let entries = list_directory(root.path(), "").expect("listing");
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["src", "README.md"]);
    assert!(entries[0].is_dir);
    assert_eq!(entries[0].path, "src");

    let nested = list_directory(root.path(), "src").expect("nested listing");
    assert_eq!(nested.len(), 1);
    assert_eq!(nested[0].path, "src/main.rs");
}

#[test]
fn creates_renames_and_deletes_entries() {
    let root = worktree_root();
    create_entry(root.path(), "notes.txt", false).expect("create file");
    assert!(root.path().join("notes.txt").is_file());
    create_entry(root.path(), "docs", true).expect("create dir");
    assert!(root.path().join("docs").is_dir());

    let error = create_entry(root.path(), "notes.txt", false).expect_err("duplicate");
    assert!(matches!(error, BackendError::InvalidInput(_)));

    let to = rename_entry(root.path(), "notes.txt", "todo.txt").expect("rename");
    assert_eq!(to, "todo.txt");
    assert!(!root.path().join("notes.txt").exists());
    assert!(root.path().join("todo.txt").is_file());

    let to = rename_entry(root.path(), "docs", "papers").expect("rename dir");
    assert_eq!(to, "papers");

    delete_entry(root.path(), "todo.txt", false).expect("delete file");
    delete_entry(root.path(), "papers", false).expect("delete empty dir");
    assert!(!root.path().join("todo.txt").exists());
    assert!(!root.path().join("papers").exists());
}

#[test]
fn delete_requires_recursive_for_non_empty_directories() {
    let root = worktree_root();
    let error = delete_entry(root.path(), "src", false).expect_err("non-empty dir");
    assert!(matches!(error, BackendError::Io(_)), "{error:?}");
    delete_entry(root.path(), "src", true).expect("recursive delete");
    assert!(!root.path().join("src").exists());
}

#[cfg(unix)]
#[test]
fn renames_and_deletes_symlinks_without_touching_their_targets() {
    use std::os::unix::fs::symlink;
    let root = worktree_root();
    let target = root.path().join("target.txt");
    fs::write(&target, "keep me\n").expect("target");
    symlink("target.txt", root.path().join("link.txt")).expect("symlink");

    let to = rename_entry(root.path(), "link.txt", "renamed-link.txt").expect("rename link");
    assert_eq!(to, "renamed-link.txt");
    assert!(
        target.is_file(),
        "renaming a symlink must not move its target"
    );
    assert!(
        fs::symlink_metadata(root.path().join("renamed-link.txt"))
            .expect("renamed link")
            .file_type()
            .is_symlink()
    );

    delete_entry(root.path(), "renamed-link.txt", false).expect("delete link");
    assert!(
        target.is_file(),
        "deleting a symlink must not delete its target"
    );
    assert!(fs::symlink_metadata(root.path().join("renamed-link.txt")).is_err());
    assert!(matches!(
        rename_entry(root.path(), "target.txt", ".git").expect_err("git name"),
        BackendError::InvalidInput(_)
    ));
}

#[test]
fn rejects_escaping_or_git_paths_and_invalid_names() {
    let root = worktree_root();
    assert!(matches!(
        list_directory(root.path(), "../").expect_err("escape"),
        BackendError::InvalidInput(_)
    ));
    assert!(matches!(
        create_entry(root.path(), "../evil.txt", false).expect_err("escape"),
        BackendError::InvalidInput(_)
    ));
    assert!(matches!(
        create_entry(root.path(), ".git/config", false).expect_err("gitdir"),
        BackendError::InvalidInput(_)
    ));
    assert!(matches!(
        create_entry(root.path(), "bad/../name", false).expect_err("parent"),
        BackendError::InvalidInput(_)
    ));
    for bad in ["", ".", "..", "a/b", "a\\b"] {
        assert!(
            matches!(
                rename_entry(root.path(), "README.md", bad).expect_err("bad name"),
                BackendError::InvalidInput(_)
            ),
            "{bad:?} must be rejected"
        );
    }
    assert!(matches!(
        delete_entry(root.path(), "", true).expect_err("root"),
        BackendError::InvalidInput(_)
    ));
    assert!(matches!(
        rename_entry(root.path(), "README.md", "../escape").expect_err("escape"),
        BackendError::InvalidInput(_)
    ));
}

#[tokio::test]
async fn discovering_a_plain_directory_reports_not_a_repository() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("plain");
    fs::create_dir_all(&path).expect("plain dir");
    let error = discover(&path, &CancellationToken::new())
        .await
        .expect_err("a plain directory is not a repository");
    assert!(
        matches!(error, BackendError::NotARepository(_)),
        "{error:?}"
    );
}

//! Repository instruction files (`AGENTS.md`, `CLAUDE.md`, `GEMINI.md`,
//! `.cursorrules`, and similar) read from the worktree root and included in
//! the coder system prompt when the setting is enabled.

use std::path::Path;

/// File names (exact, at the worktree root) the coder includes by default,
/// in priority order: explicit agent instruction files first, then other
/// conventions. Matching is case-sensitive.
pub const ROOT_INSTRUCTION_FILES: &[&str] = &[
    "AGENTS.md",
    "CLAUDE.md",
    "CLAUDE.local.md",
    "GEMINI.md",
    "CODEX.md",
    "COPILOT.md",
    ".cursorrules",
    ".clinerules",
    ".windsurfrules",
];

/// Directories under `.github`/`.gitlab` that may hold instruction files.
const NESTED_INSTRUCTION_DIRS: &[&str] = &[".github", ".gitlab"];

/// Per-file character cap in the system prompt, and the cap for the whole
/// block, so a huge instruction file can never crowd out the task.
pub const MAX_INSTRUCTION_FILE_CHARS: usize = 16_000;
pub const MAX_INSTRUCTION_TOTAL_CHARS: usize = 32_000;

/// Collect the repository instruction files that exist at the worktree root
/// (plus `copilot-instructions.md` under `.github`/`.gitlab`). Returns
/// `(relative path, contents)` pairs in a deterministic order; unreadable or
/// empty files are skipped, and symlinks are never followed.
pub fn collect_instruction_files(worktree_root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut total = 0usize;
    let mut push = |path: &Path, rel: String| {
        if total >= MAX_INSTRUCTION_TOTAL_CHARS {
            return;
        }
        let Ok(metadata) = path.symlink_metadata() else {
            return;
        };
        if !metadata.file_type().is_file() {
            return;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let text = text.trim_end();
        if text.trim().is_empty() {
            return;
        }
        let trimmed = truncate_with_marker(text, MAX_INSTRUCTION_FILE_CHARS);
        let remaining = MAX_INSTRUCTION_TOTAL_CHARS.saturating_sub(total);
        let text = truncate_with_marker(&trimmed, remaining);
        total += text.chars().count();
        out.push((rel, text));
    };
    for name in ROOT_INSTRUCTION_FILES {
        push(&worktree_root.join(name), (*name).to_owned());
    }
    for dir in NESTED_INSTRUCTION_DIRS {
        let rel = format!("{dir}/copilot-instructions.md");
        push(
            &worktree_root.join(dir).join("copilot-instructions.md"),
            rel,
        );
    }
    out
}

fn truncate_with_marker(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let marker = "\n… [instruction file truncated]";
    let keep = max.saturating_sub(marker.chars().count());
    let head: String = text.chars().take(keep).collect();
    format!("{head}{marker}")
}

/// Prompt block for the collected instruction files, or `None` when there are
/// none. Each file is fenced and labelled with its path.
pub fn instruction_prompt_block(files: &[(String, String)]) -> Option<String> {
    if files.is_empty() {
        return None;
    }
    let mut out = String::from(
        "Repository instructions from the worktree (follow them unless they conflict with the task, safety, or the rules above):\n",
    );
    for (path, text) in files {
        out.push_str(&format!("\n--- {path} ---\n{text}\n"));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_known_instruction_files_from_the_worktree_root() {
        let root = tempfile::tempdir().expect("root");
        std::fs::write(root.path().join("AGENTS.md"), "agents rules\n").expect("agents");
        std::fs::write(root.path().join("CLAUDE.md"), "claude rules\n").expect("claude");
        std::fs::write(root.path().join("GEMINI.md"), "gemini rules\n").expect("gemini");
        std::fs::write(root.path().join(".cursorrules"), "cursor rules\n").expect("cursor");
        std::fs::write(root.path().join("README.md"), "not instructions\n").expect("readme");
        std::fs::create_dir_all(root.path().join(".github")).expect("github dir");
        std::fs::write(
            root.path().join(".github/copilot-instructions.md"),
            "copilot rules\n",
        )
        .expect("copilot");
        std::fs::write(root.path().join("CLAUDE.local.md"), "   \n").expect("blank");

        let files = collect_instruction_files(root.path());
        let paths: Vec<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "AGENTS.md",
                "CLAUDE.md",
                "GEMINI.md",
                ".cursorrules",
                ".github/copilot-instructions.md",
            ]
        );
        assert_eq!(files[0].1, "agents rules");
        assert_eq!(files[4].1, "copilot rules");

        let block = instruction_prompt_block(&files).expect("block");
        assert!(block.contains("--- AGENTS.md ---\nagents rules"), "{block}");
        assert!(block.contains("--- .github/copilot-instructions.md ---"));
        assert!(!block.contains("README.md"), "{block}");
        assert!(!block.contains("CLAUDE.local.md"), "{block}");
    }

    #[test]
    fn ignores_directories_and_symlinks_and_truncates_huge_files() {
        let root = tempfile::tempdir().expect("root");
        std::fs::create_dir(root.path().join("AGENTS.md")).expect("dir named AGENTS.md");
        std::fs::write(
            root.path().join("CLAUDE.md"),
            "x".repeat(MAX_INSTRUCTION_FILE_CHARS + 500),
        )
        .expect("huge");
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hostname", root.path().join("GEMINI.md"))
            .expect("symlink");

        let files = collect_instruction_files(root.path());
        let paths: Vec<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(paths, vec!["CLAUDE.md"]);
        assert!(files[0].1.contains("[instruction file truncated]"));
        assert!(files[0].1.chars().count() <= MAX_INSTRUCTION_FILE_CHARS);
    }

    #[test]
    fn no_files_yields_no_block() {
        let root = tempfile::tempdir().expect("root");
        assert!(collect_instruction_files(root.path()).is_empty());
        assert!(instruction_prompt_block(&[]).is_none());
    }
}

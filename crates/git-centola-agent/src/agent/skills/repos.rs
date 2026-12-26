//! Downloading sets of skills from well-known repositories.
//!
//! A repository is cloned shallowly into a temporary directory with the
//! existing `git` execution helper (so credentials, proxies, and cancellation
//! reuse the normal code paths) and every `SKILL.md` found is installed into
//! the local skill store.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::{MAX_SKILL_BYTES, Skill};
use crate::error::BackendError;
use crate::exec::{GitOutput, run_git};

/// Maximum number of `SKILL.md` documents installed from a single repository.
pub const MAX_REPO_SKILLS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRepository {
    pub id: String,
    pub name: String,
    pub url: String,
    pub branch: String,
    pub description: String,
}

/// Known repositories that publish agent skills.
pub fn known_repositories() -> Vec<SkillRepository> {
    vec![
        SkillRepository {
            id: "anthropic-skills".to_owned(),
            name: "Anthropic Skills".to_owned(),
            url: "https://github.com/anthropics/skills".to_owned(),
            branch: "main".to_owned(),
            description: "Official collection of document, design, and data skills.".to_owned(),
        },
        SkillRepository {
            id: "superpowers".to_owned(),
            name: "Superpowers".to_owned(),
            url: "https://github.com/obra/superpowers".to_owned(),
            branch: "main".to_owned(),
            description: "Workflow skills for planning, debugging, and review.".to_owned(),
        },
        SkillRepository {
            id: "awesome-claude-skills".to_owned(),
            name: "Awesome Claude Skills".to_owned(),
            url: "https://github.com/travisvn/awesome-claude-skills".to_owned(),
            branch: "main".to_owned(),
            description: "Community curated list of skills and example bundles.".to_owned(),
        },
    ]
}

/// Resolve a user-supplied repository reference against the known list.
/// Accepts an id, a full URL, or a `https://github.com/<owner>/<repo>` URL.
pub fn resolve_repository(reference: &str) -> SkillRepository {
    let reference = reference.trim();
    if let Some(known) = known_repositories().into_iter().find(|repo| {
        repo.id.eq_ignore_ascii_case(reference) || repo.url.eq_ignore_ascii_case(reference)
    }) {
        return known;
    }
    let mut url = reference.to_owned();
    let mut branch = "main".to_owned();
    if let Some((base, requested)) = reference.rsplit_once('@')
        && !base.is_empty()
        && !requested.is_empty()
    {
        url = base.to_owned();
        branch = requested.to_owned();
    }
    if !url.contains("://") {
        url = format!("https://github.com/{}", url.trim_end_matches('/'));
    }
    let url = url
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .to_owned();
    let id = url
        .rsplit('/')
        .next()
        .map(super::slugify)
        .unwrap_or_else(|| "skills".to_owned());
    let name = url
        .rsplit('/')
        .next()
        .map(|name| name.to_owned())
        .unwrap_or_else(|| id.clone());
    SkillRepository {
        id,
        name,
        url,
        branch,
        description: String::new(),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallReport {
    pub installed: Vec<String>,
    pub skipped: Vec<String>,
}

struct CloneGuard(PathBuf);

impl Drop for CloneGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Clone `repository` shallowly and install every `SKILL.md` it contains.
pub async fn install_repository(
    root: &Path,
    repository: &SkillRepository,
    cancel: &CancellationToken,
) -> Result<InstallReport, BackendError> {
    let checkout = tempfile::tempdir()?;
    let destination = checkout.path().join("repo");
    let _guard = CloneGuard(checkout.path().to_path_buf());

    let args = vec![
        "clone".to_owned(),
        "--depth".to_owned(),
        "1".to_owned(),
        "--branch".to_owned(),
        repository.branch.clone(),
        "--".to_owned(),
        repository.url.clone(),
        destination.display().to_string(),
    ];
    let output = run_git(".", &args, cancel).await?;
    if !output.status.success() {
        // Retry the default branch when the configured branch does not exist.
        if !repository.branch.is_empty() {
            let _ = fs::remove_dir_all(&destination);
            let retry = vec![
                "clone".to_owned(),
                "--depth".to_owned(),
                "1".to_owned(),
                "--".to_owned(),
                repository.url.clone(),
                destination.display().to_string(),
            ];
            let retry_output = run_git(".", &retry, cancel).await?;
            ensure_clone_success(retry_output)?;
        } else {
            ensure_clone_success(output)?;
        }
    }

    let source = format!("{}@{}", repository.url, repository.branch);
    let documents = collect_skill_documents(&destination);
    let total = documents.len();
    let mut report = InstallReport::default();
    for document in documents.into_iter().take(MAX_REPO_SKILLS) {
        let relative = document
            .parent
            .strip_prefix(&destination)
            .unwrap_or(Path::new(""))
            .display()
            .to_string();
        match install_one(root, &relative, &document.path, &source) {
            Ok(skill) => report.installed.push(skill.id),
            Err(reason) => report.skipped.push(format!("{relative}: {reason}")),
        }
    }
    if total > MAX_REPO_SKILLS {
        report.skipped.push(format!(
            "only the first {MAX_REPO_SKILLS} skills were installed"
        ));
    }
    Ok(report)
}

fn ensure_clone_success(output: GitOutput) -> Result<(), BackendError> {
    output.ensure_success().map(|_| ())
}

struct SkillDocument {
    parent: PathBuf,
    path: PathBuf,
}

fn collect_skill_documents(root: &Path) -> Vec<SkillDocument> {
    let mut documents = Vec::new();
    collect_recursive(root, root, 0, &mut documents);
    documents.sort_by(|a, b| a.path.cmp(&b.path));
    documents
}

fn collect_recursive(base: &Path, directory: &Path, depth: usize, out: &mut Vec<SkillDocument>) {
    if depth > 6 || out.len() >= MAX_REPO_SKILLS * 4 {
        return;
    }
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        // Never follow symlinks or descend into git metadata.
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if entry.file_name() == ".git" || entry.file_name() == "node_modules" {
                continue;
            }
            collect_recursive(base, &path, depth + 1, out);
        } else if path.file_name().and_then(|name| name.to_str()) == Some("SKILL.md") {
            let parent = path.parent().unwrap_or(base).to_path_buf();
            out.push(SkillDocument { parent, path });
        }
    }
}

fn install_one(root: &Path, relative: &str, path: &Path, source: &str) -> Result<Skill, String> {
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("not a regular file".to_owned());
    }
    if metadata.len() as usize > MAX_SKILL_BYTES {
        return Err(format!(
            "file is too large ({} KiB > {} KiB)",
            metadata.len().div_ceil(1024),
            MAX_SKILL_BYTES / 1024
        ));
    }
    let raw = fs::read_to_string(path).map_err(|error| error.to_string())?;
    super::install_document(root, relative, &raw, source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_repositories_are_listed() {
        let repos = known_repositories();
        assert!(!repos.is_empty());
        assert!(repos.iter().all(|repo| repo.url.starts_with("https://")));
        assert!(repos.iter().all(|repo| !repo.branch.is_empty()));
    }

    #[test]
    fn resolves_known_id_and_url() {
        let known = &known_repositories()[0];
        assert_eq!(resolve_repository(&known.id).url, known.url);
        assert_eq!(resolve_repository(&known.url).url, known.url);
    }

    #[test]
    fn resolves_owner_repo_and_branch() {
        let repo = resolve_repository("acme/skills");
        assert_eq!(repo.url, "https://github.com/acme/skills");
        assert_eq!(repo.branch, "main");
        assert_eq!(repo.id, "skills");

        let repo = resolve_repository("https://github.com/acme/skills@dev");
        assert_eq!(repo.url, "https://github.com/acme/skills");
        assert_eq!(repo.branch, "dev");
    }

    #[test]
    fn collect_skill_documents_skips_git_and_symlinks() {
        let dir = tempfile::tempdir().expect("tempdir");
        let base = dir.path();
        fs::create_dir_all(base.join(".git")).expect("mkdir");
        fs::write(base.join(".git").join("SKILL.md"), "ignored").expect("write");
        fs::create_dir_all(base.join("nested/skill-a")).expect("mkdir");
        fs::write(
            base.join("nested/skill-a/SKILL.md"),
            "---\nname: A\n---\nbody",
        )
        .expect("write");
        fs::write(base.join("SKILL.md"), "---\nname: Root\n---\nbody").expect("write");

        let documents = collect_skill_documents(base);
        let names: Vec<String> = documents
            .iter()
            .map(|document| {
                document
                    .path
                    .strip_prefix(base)
                    .unwrap()
                    .display()
                    .to_string()
            })
            .collect();
        assert_eq!(names, vec!["SKILL.md", "nested/skill-a/SKILL.md"]);
    }
    fn git(cwd: &Path, args: &[&str]) {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(cwd)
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
    }

    #[tokio::test]
    async fn installs_nested_skills_and_skips_oversized_documents() {
        let repo = tempfile::tempdir().expect("repo");
        let root = repo.path();
        git(root, &["init", "--initial-branch=main"]);
        git(root, &["config", "user.name", "Centola Fixture"]);
        git(root, &["config", "user.email", "fixture@example.com"]);
        fs::create_dir_all(root.join("skills/chart-helper")).expect("mkdir");
        fs::write(
            root.join("skills/chart-helper/SKILL.md"),
            "---\nname: Chart helper\ndescription: Draw charts\n---\nUse matplotlib.",
        )
        .expect("write skill");
        let long_description = "long description ".repeat(60);
        fs::create_dir_all(root.join("skills/docx-style")).expect("mkdir");
        fs::write(
            root.join("skills/docx-style/SKILL.md"),
            format!(
                "---\nname: docx\ndescription: |-\n  {long_description}\n  Second line with \"quotes\".\n---\nBody"
            ),
        )
        .expect("write long description skill");
        fs::create_dir_all(root.join("skills/large-body")).expect("mkdir");
        fs::write(
            root.join("skills/large-body/SKILL.md"),
            format!(
                "---\nname: Large body\ndescription: Big skill\n---\n{}",
                "x".repeat(100 * 1024)
            ),
        )
        .expect("write large skill");
        fs::write(root.join("README.md"), "not a skill").expect("write readme");
        fs::create_dir_all(root.join("skills/huge")).expect("mkdir");
        fs::write(
            root.join("skills/huge/SKILL.md"),
            "x".repeat(MAX_SKILL_BYTES + 1),
        )
        .expect("write huge");
        git(root, &["add", "."]);
        git(root, &["commit", "-m", "skills"]);

        let store = tempfile::tempdir().expect("store");
        let repository = SkillRepository {
            id: "fixture".to_owned(),
            name: "Fixture".to_owned(),
            url: root.display().to_string(),
            branch: "main".to_owned(),
            description: String::new(),
        };
        let cancel = CancellationToken::new();
        let report = install_repository(store.path(), &repository, &cancel)
            .await
            .expect("install");
        assert_eq!(
            report.installed,
            vec![
                "chart-helper".to_owned(),
                "docx-style".to_owned(),
                "large-body".to_owned(),
            ]
        );
        assert!(
            report
                .skipped
                .iter()
                .any(|reason| reason.contains("too large")),
            "{:?}",
            report.skipped
        );
        assert!(
            report.skipped.iter().any(|reason| reason.contains("KiB")),
            "{:?}",
            report.skipped
        );
        let installed = super::super::get(store.path(), "chart-helper").expect("stored");
        assert_eq!(installed.name, "Chart helper");
        assert_eq!(installed.source, format!("{}@main", root.display()));
        let long = super::super::get(store.path(), "docx-style").expect("long stored");
        assert!(long.description.contains("Second line with \"quotes\"."));
        assert!(!long.description.contains("|-"));
        let large = super::super::get(store.path(), "large-body").expect("large stored");
        assert_eq!(large.body.len(), 100 * 1024);
        assert!(!store.path().join("readme").exists());
    }
}

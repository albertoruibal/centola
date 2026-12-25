//! Skills are reusable instruction packs stored on disk as
//! `<root>/<id>/SKILL.md` with a small YAML-like front matter block.
//!
//! Skills are never inlined into prompts: when the `skills` function plugin is
//! enabled the LLM searches and retrieves them through tool calls.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub mod repos;

/// Largest `SKILL.md` accepted, in bytes.
pub const MAX_SKILL_BYTES: usize = 64 * 1024;
/// Largest description accepted, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 400;
/// Most skills kept in the store.
pub const MAX_SKILLS: usize = 200;

const FRONT_MATTER: &str = "---";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub body: String,
    pub enabled: bool,
    pub source: String,
}

impl Skill {
    /// Build a draft skill from a name, deriving a filesystem-safe id.
    pub fn draft(
        name: impl Into<String>,
        description: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        let name = name.into();
        Self {
            id: slugify(&name),
            name,
            description: description.into(),
            body: body.into(),
            enabled: true,
            source: "local".to_owned(),
        }
    }

    fn matches(&self, query: &str) -> bool {
        if query.trim().is_empty() {
            return true;
        }
        let haystack = format!("{} {} {}", self.id, self.name, self.description).to_lowercase();
        query
            .split_whitespace()
            .all(|term| haystack.contains(&term.to_lowercase()))
    }

    /// Render the skill as a `SKILL.md` document.
    pub fn render(&self) -> String {
        let enabled = if self.enabled { "true" } else { "false" };
        format!(
            "{FRONT_MATTER}\nname: {}\ndescription: {}\nenabled: {enabled}\nsource: {}\n{FRONT_MATTER}\n{}",
            one_line(&self.name),
            one_line(&self.description),
            one_line(&self.source),
            self.body.trim_start_matches('\n')
        )
    }

    /// Parse a `SKILL.md` document. Missing front matter is treated as the body.
    pub fn parse(id: &str, raw: &str) -> Self {
        let mut name = id.to_owned();
        let mut description = String::new();
        let mut enabled = true;
        let mut source = "local".to_owned();
        let body = match split_front_matter(raw) {
            Some((front, body)) => {
                for line in front.lines() {
                    let Some((key, value)) = line.split_once(':') else {
                        continue;
                    };
                    let value = value.trim().trim_matches('"').to_owned();
                    match key.trim() {
                        "name" if !value.is_empty() => name = value,
                        "description" => description = value,
                        "enabled" => enabled = !matches!(value.as_str(), "false" | "no" | "0"),
                        "source" if !value.is_empty() => source = value,
                        _ => {}
                    }
                }
                body
            }
            None => raw,
        };
        Self {
            id: id.to_owned(),
            name,
            description,
            body: body.trim_start_matches('\n').to_owned(),
            enabled,
            source,
        }
    }
}

/// A skill store rooted at one directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillStore {
    root: PathBuf,
}

impl SkillStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn list(&self) -> Vec<Skill> {
        list(&self.root)
    }

    pub fn list_enabled(&self) -> Vec<Skill> {
        list_enabled(&self.root)
    }

    pub fn get(&self, id: &str) -> Option<Skill> {
        get(&self.root, id)
    }

    pub fn search(&self, query: &str) -> Vec<Skill> {
        search(&self.root, query)
    }

    pub fn save(&self, skill: &Skill) -> Result<Skill, String> {
        save(&self.root, skill)
    }

    pub fn remove(&self, id: &str) -> bool {
        remove(&self.root, id)
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Option<Skill> {
        set_enabled(&self.root, id, enabled)
    }
}

fn one_line(value: &str) -> String {
    value.replace(['\r', '\n'], " ").trim().to_owned()
}

fn split_front_matter(raw: &str) -> Option<(&str, &str)> {
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let rest = raw.strip_prefix(FRONT_MATTER)?;
    let rest = rest
        .strip_prefix('\n')
        .or_else(|| rest.strip_prefix("\r\n"))?;
    let mut offset = 0usize;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == FRONT_MATTER {
            return Some((&rest[..offset], &rest[offset + line.len()..]));
        }
        offset += line.len();
    }
    None
}

/// Normalize free text into a skill id (`a-z0-9-`).
pub fn slugify(value: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "skill".to_owned()
    } else {
        slug
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_')
}

/// Directory holding every skill.
pub fn dir(root: &Path) -> PathBuf {
    root.to_path_buf()
}

fn skill_dir(root: &Path, id: &str) -> PathBuf {
    dir(root).join(id)
}

fn skill_file(root: &Path, id: &str) -> PathBuf {
    skill_dir(root, id).join("SKILL.md")
}

fn read_dir_entries(root: &Path) -> io::Result<Vec<String>> {
    let directory = dir(root);
    if !directory.exists() {
        return Ok(Vec::new());
    }
    let mut ids = Vec::new();
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if valid_id(&id) {
            ids.push(id);
        }
    }
    ids.sort();
    Ok(ids)
}

/// Every stored skill, ordered by name. Disabled and enabled skills are both
/// returned; callers filter with [`Skill::enabled`].
pub fn list(root: &Path) -> Vec<Skill> {
    let Ok(ids) = read_dir_entries(root) else {
        return Vec::new();
    };
    let mut skills: Vec<Skill> = ids.iter().filter_map(|id| get(root, id)).collect();
    skills.sort_by_key(|skill| skill.name.to_lowercase());
    skills
}

/// Enabled skills only: the set the LLM may search and retrieve.
pub fn list_enabled(root: &Path) -> Vec<Skill> {
    list(root)
        .into_iter()
        .filter(|skill| skill.enabled)
        .collect()
}

pub fn get(root: &Path, id: &str) -> Option<Skill> {
    let path = safe_skill_file(root, id)?;
    let raw = fs::read_to_string(path).ok()?;
    Some(Skill::parse(id, &raw))
}

fn safe_skill_file(root: &Path, id: &str) -> Option<PathBuf> {
    if !valid_id(id) {
        return None;
    }
    let directory = skill_dir(root, id);
    let dir_meta = fs::symlink_metadata(&directory).ok()?;
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return None;
    }
    let path = skill_file(root, id);
    let meta = fs::symlink_metadata(&path).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return None;
    }
    Some(path)
}

/// Search enabled skills by id, name, and description. Every whitespace
/// separated term must match.
pub fn search(root: &Path, query: &str) -> Vec<Skill> {
    list_enabled(root)
        .into_iter()
        .filter(|skill| skill.matches(query))
        .collect()
}

/// Validate a skill before writing it.
pub fn validate(skill: &Skill) -> Result<(), String> {
    if !valid_id(&skill.id) {
        return Err(
            "Skill id must use lowercase letters, digits, dashes, or underscores.".to_owned(),
        );
    }
    if skill.name.trim().is_empty() {
        return Err("Skill name cannot be empty.".to_owned());
    }
    if skill.description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(format!(
            "Skill description is longer than {MAX_DESCRIPTION_CHARS} characters."
        ));
    }
    if skill.body.len() > MAX_SKILL_BYTES {
        return Err(format!(
            "Skill body is larger than {} KiB.",
            MAX_SKILL_BYTES / 1024
        ));
    }
    Ok(())
}

/// Create or overwrite a skill.
pub fn save(root: &Path, skill: &Skill) -> Result<Skill, String> {
    let mut skill = skill.clone();
    if skill.id.trim().is_empty() {
        skill.id = slugify(&skill.name);
    }
    skill.id = slugify(&skill.id);
    skill.name = one_line(&skill.name);
    skill.description = one_line(&skill.description);
    if skill.source.trim().is_empty() {
        skill.source = "local".to_owned();
    }
    validate(&skill)?;
    let existing = get(root, &skill.id);
    if existing.is_none() && list(root).len() >= MAX_SKILLS {
        return Err(format!("Cannot store more than {MAX_SKILLS} skills."));
    }
    fs::create_dir_all(root).map_err(|error| format!("Could not create skills folder: {error}"))?;
    let root_canon = root
        .canonicalize()
        .map_err(|error| format!("Could not resolve skills folder: {error}"))?;
    let directory = skill_dir(root, &skill.id);
    if let Ok(meta) = fs::symlink_metadata(&directory)
        && (meta.file_type().is_symlink() || !meta.file_type().is_dir())
    {
        return Err("Refusing to write a skill through a symlink or file.".to_owned());
    }
    fs::create_dir_all(&directory)
        .map_err(|error| format!("Could not create skill folder: {error}"))?;
    let directory_canon = directory
        .canonicalize()
        .map_err(|error| format!("Could not resolve skill folder: {error}"))?;
    if !directory_canon.starts_with(&root_canon) {
        return Err("Refusing to write a skill outside the skills folder.".to_owned());
    }
    let path = directory.join("SKILL.md");
    if let Ok(meta) = fs::symlink_metadata(&path)
        && (meta.file_type().is_symlink() || !meta.file_type().is_file())
    {
        return Err("Refusing to overwrite a symlink or non-file skill document.".to_owned());
    }
    let temp = directory.join(format!(
        "SKILL.md.tmp.{}.{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0)
    ));
    let rendered = skill.render();
    {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|error| format!("Could not write skill: {error}"))?;
        crate::paths::restrict_permissions(&temp, 0o600).map_err(|error| {
            let _ = fs::remove_file(&temp);
            format!("Could not secure skill file: {error}")
        })?;
        file.write_all(rendered.as_bytes()).map_err(|error| {
            let _ = fs::remove_file(&temp);
            format!("Could not write skill: {error}")
        })?;
    }
    fs::rename(&temp, &path).map_err(|error| {
        let _ = fs::remove_file(&temp);
        format!("Could not save skill: {error}")
    })?;
    Ok(skill)
}

pub fn remove(root: &Path, id: &str) -> bool {
    if !valid_id(id) {
        return false;
    }
    let directory = skill_dir(root, id);
    let Ok(meta) = fs::symlink_metadata(&directory) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return false;
    }
    fs::remove_dir_all(&directory).is_ok()
}

pub fn set_enabled(root: &Path, id: &str, enabled: bool) -> Option<Skill> {
    let mut skill = get(root, id)?;
    if skill.enabled == enabled {
        return Some(skill);
    }
    skill.enabled = enabled;
    save(root, &skill).ok()
}

/// Write a `SKILL.md` discovered inside a repository checkout.
pub fn install_document(
    root: &Path,
    relative_dir: &str,
    raw: &str,
    source: &str,
) -> Result<Skill, String> {
    let fallback = Path::new(relative_dir)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("skill");
    let mut skill = Skill::parse(&slugify(fallback), raw);
    if skill.id.is_empty() {
        skill.id = slugify(fallback);
    }
    skill.source = source.to_owned();
    save(root, &skill)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    #[test]
    fn save_get_list_round_trip() {
        let dir = root();
        let saved = save(
            dir.path(),
            &Skill::draft(
                "Release Checklist",
                "Steps before tagging",
                "1. Test\n2. Tag",
            ),
        )
        .expect("save");
        assert_eq!(saved.id, "release-checklist");
        assert_eq!(saved.source, "local");
        assert!(saved.enabled);

        let loaded = get(dir.path(), "release-checklist").expect("get");
        assert_eq!(loaded.name, "Release Checklist");
        assert_eq!(loaded.description, "Steps before tagging");
        assert_eq!(loaded.body, "1. Test\n2. Tag");

        let listed = list(dir.path());
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "release-checklist");
    }

    #[test]
    fn front_matter_is_stable_across_resaves() {
        let dir = root();
        let mut skill = Skill::draft("Alpha", "First skill", "Body text");
        skill.source = "https://example.com/skills@main".to_owned();
        skill.enabled = false;
        save(dir.path(), &skill).expect("save");
        let raw = fs::read_to_string(dir.path().join("alpha").join("SKILL.md")).expect("read");
        let parsed = Skill::parse("alpha", &raw);
        assert_eq!(parsed.name, "Alpha");
        assert_eq!(parsed.description, "First skill");
        assert_eq!(parsed.source, "https://example.com/skills@main");
        assert!(!parsed.enabled);
        assert_eq!(parsed.body, "Body text");
        assert_eq!(parsed.render(), raw);
    }

    #[test]
    fn documents_without_front_matter_keep_their_body() {
        let parsed = Skill::parse("plain", "# Plain\n\nDo the thing.\n");
        assert_eq!(parsed.id, "plain");
        assert_eq!(parsed.name, "plain");
        assert!(parsed.body.starts_with("# Plain"));
        assert!(parsed.enabled);
    }

    #[test]
    fn remove_and_toggle() {
        let dir = root();
        save(dir.path(), &Skill::draft("One", "", "body")).expect("save");
        assert!(
            !set_enabled(dir.path(), "one", false)
                .expect("toggle")
                .enabled
        );
        assert!(list_enabled(dir.path()).is_empty());
        assert_eq!(search(dir.path(), "").len(), 0);
        assert!(
            set_enabled(dir.path(), "one", true)
                .expect("toggle")
                .enabled
        );
        assert_eq!(search(dir.path(), "one").len(), 1);
        assert!(remove(dir.path(), "one"));
        assert!(list(dir.path()).is_empty());
        assert!(!remove(dir.path(), "one"));
    }

    #[test]
    fn search_requires_every_term() {
        let dir = root();
        save(
            dir.path(),
            &Skill::draft("Rust reviewer", "Audit Rust diffs", "body"),
        )
        .expect("save");
        save(
            dir.path(),
            &Skill::draft("Python packaging", "Build wheels", "body"),
        )
        .expect("save");
        assert_eq!(search(dir.path(), "rust").len(), 1);
        assert_eq!(search(dir.path(), "rust audit").len(), 1);
        assert_eq!(search(dir.path(), "rust wheels").len(), 0);
        assert_eq!(search(dir.path(), "").len(), 2);
    }

    #[test]
    fn rejects_unsafe_ids_and_oversized_bodies() {
        let dir = root();
        let mut skill = Skill::draft("x", "", "body");
        skill.id = "../escape".to_owned();
        // The id is normalized, never trusted as a path.
        let saved = save(dir.path(), &skill).expect("save");
        assert_eq!(saved.id, "escape");
        assert!(dir.path().join("escape").is_dir());

        assert!(get(dir.path(), "../escape").is_none());
        assert!(!remove(dir.path(), "../escape"));

        let too_big = Skill::draft("Big", "", "x".repeat(MAX_SKILL_BYTES + 1));
        assert!(save(dir.path(), &too_big).is_err());
    }

    #[test]
    fn install_document_uses_the_folder_name_as_id() {
        let dir = root();
        let raw = "---\nname: Chart helper\ndescription: Draw charts\n---\nUse matplotlib.";
        let installed = install_document(
            dir.path(),
            "skills/chart-helper",
            raw,
            "https://example.com@main",
        )
        .expect("install");
        assert_eq!(installed.id, "chart-helper");
        assert_eq!(installed.name, "Chart helper");
        assert_eq!(installed.source, "https://example.com@main");
        assert_eq!(installed.body, "Use matplotlib.");
    }
    #[test]
    fn skill_store_wraps_the_directory_api() {
        let dir = root();
        let store = SkillStore::new(dir.path());
        assert_eq!(store.root(), dir.path());
        store
            .save(&Skill::draft("Store round trip", "Uses the store", "Body"))
            .expect("save");
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.get("store-round-trip").expect("get").body, "Body");
        assert_eq!(store.search("store").len(), 1);
        assert!(store.remove("store-round-trip"));
        assert!(store.list().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_skill_directories_and_documents() {
        use std::os::unix::fs::symlink;
        let dir = root();
        let outside = root();
        fs::write(outside.path().join("SKILL.md"), "outside").expect("write");
        symlink(outside.path(), dir.path().join("linked-dir")).expect("symlink dir");
        assert!(get(dir.path(), "linked-dir").is_none());
        assert!(!remove(dir.path(), "linked-dir"));
        assert!(outside.path().join("SKILL.md").exists());

        fs::create_dir_all(dir.path().join("linked-file")).expect("mkdir");
        symlink(
            outside.path().join("SKILL.md"),
            dir.path().join("linked-file").join("SKILL.md"),
        )
        .expect("symlink file");
        assert!(get(dir.path(), "linked-file").is_none());
        let mut skill = Skill::draft("Linked file", "", "body");
        skill.id = "linked-file".to_owned();
        assert!(save(dir.path(), &skill).is_err());
        assert_eq!(
            fs::read_to_string(outside.path().join("SKILL.md")).expect("outside"),
            "outside"
        );
    }
}

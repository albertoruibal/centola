use super::*;

/// Append the given repo-relative paths to the repository's root `.gitignore`.
///
/// Returns the patterns that were actually added; paths already covered by an
/// identical pattern in the file are skipped, so repeated calls are idempotent.
pub async fn add_to_gitignore(
    path: impl AsRef<Path>,
    paths: &[String],
    cancel: &CancellationToken,
) -> Result<Vec<String>, BackendError> {
    validate_relative_paths(paths)?;
    if paths.is_empty() {
        return Ok(Vec::new());
    }

    let path = path.as_ref();
    let gitignore_path = path.join(".gitignore");
    let existing = match fs::read_to_string(&gitignore_path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.into()),
    };

    let mut seen: HashSet<String> = existing
        .lines()
        .map(|line| line.trim().to_owned())
        .collect();
    let mut added = Vec::new();
    for file in paths {
        let pattern = gitignore_pattern(file);
        if pattern.is_empty() || !seen.insert(pattern.clone()) {
            continue;
        }
        added.push(pattern);
    }
    if added.is_empty() {
        return Ok(added);
    }
    if cancel.is_cancelled() {
        return Err(BackendError::Cancelled);
    }

    let mut contents = existing;
    if !contents.is_empty() && !contents.ends_with('\n') {
        contents.push('\n');
    }
    for pattern in &added {
        contents.push_str(pattern);
        contents.push('\n');
    }
    fs::write(&gitignore_path, contents)?;
    Ok(added)
}

/// Build an anchored `.gitignore` pattern for a repo-relative path, escaping
/// glob metacharacters so literal file names match only themselves.
pub(super) fn gitignore_pattern(file: &str) -> String {
    let normalized = file.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./").trim_end_matches('/');
    if trimmed.is_empty() || trimmed.contains(['\n', '\r']) {
        return String::new();
    }
    let is_dir = normalized.ends_with('/');
    let chars: Vec<char> = trimmed.chars().collect();
    let trailing_spaces = chars.iter().rev().take_while(|ch| **ch == ' ').count();
    let mut pattern = String::with_capacity(trimmed.len() + 2);
    pattern.push('/');
    for (index, ch) in chars.iter().copied().enumerate() {
        let trailing_space = ch == ' ' && index >= chars.len() - trailing_spaces;
        if trailing_space || matches!(ch, '*' | '?' | '[' | ']' | '\\') {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    if is_dir {
        pattern.push('/');
    }
    pattern
}

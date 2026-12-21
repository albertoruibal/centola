use super::*;

pub fn parse_log(output: &str) -> Vec<Commit> {
    output
        .split('\x1e')
        .filter_map(|record| {
            let record = record.trim_matches(['\n', '\r']);
            if record.is_empty() {
                return None;
            }
            let fields: Vec<&str> = record.split('\x1f').collect();
            if fields.len() < 8 {
                return None;
            }
            let parents = fields[5]
                .split_whitespace()
                .map(ToOwned::to_owned)
                .collect();
            let refs = fields[6]
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(ToOwned::to_owned)
                .collect();
            Some(Commit {
                id: fields[0].to_owned(),
                short_id: fields[1].to_owned(),
                author_name: fields[2].to_owned(),
                author_email: fields[3].to_owned(),
                authored_at: fields[4].to_owned(),
                parents,
                refs,
                summary: fields[7].to_owned(),
            })
        })
        .collect()
}

pub(super) fn validate_relative_path(file_path: &str) -> Result<(), BackendError> {
    let relative = Path::new(file_path);
    if file_path.is_empty()
        || relative.is_absolute()
        || relative.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(BackendError::InvalidInput(format!(
            "{file_path} is outside the repository"
        )));
    }
    Ok(())
}

pub(super) fn validate_relative_paths(paths: &[String]) -> Result<(), BackendError> {
    for path in paths {
        validate_relative_path(path)?;
    }
    Ok(())
}

pub(crate) fn validate_ref_name(name: &str) -> Result<(), BackendError> {
    let invalid = name.is_empty()
        || name.starts_with('-')
        || name.starts_with('+')
        || name.starts_with('/')
        || name.ends_with('/')
        || name.ends_with('.')
        || name.contains("..")
        || name.contains("//")
        || name
            .chars()
            .any(|ch| ch.is_whitespace() || matches!(ch, '~' | '^' | ':' | '?' | '*' | '[' | '\\'));
    if invalid {
        Err(BackendError::InvalidInput(format!(
            "{name} is not a valid branch or tag name"
        )))
    } else {
        Ok(())
    }
}

pub(super) fn validate_revision(revision: &str) -> Result<(), BackendError> {
    if revision.is_empty() || revision.starts_with('-') || revision.contains('\0') {
        Err(BackendError::InvalidInput(format!(
            "{revision} is not a valid revision"
        )))
    } else {
        Ok(())
    }
}

pub(super) fn validate_stash_selector(selector: &str) -> Result<(), BackendError> {
    let Some(index) = selector
        .strip_prefix("stash@{")
        .and_then(|rest| rest.strip_suffix('}'))
    else {
        return Err(BackendError::InvalidInput(format!(
            "{selector} is not a valid stash selector"
        )));
    };
    if index.is_empty() || !index.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(BackendError::InvalidInput(format!(
            "{selector} is not a valid stash selector"
        )));
    }
    Ok(())
}

pub(super) fn validate_commit_id(id: &str) -> Result<(), BackendError> {
    if (4..=64).contains(&id.len()) && id.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(BackendError::InvalidInput(format!(
            "{id} is not a valid commit id"
        )))
    }
}

pub fn parse_hunk_header(line: &str) -> Option<(u32, u32)> {
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(' ')?;
    let rest = rest.strip_prefix('+')?;
    let (new, _) = rest.split_once(' ')?;
    let old = old.split(',').next()?.parse().ok()?;
    let new = new.split(',').next()?.parse().ok()?;
    Some((old, new))
}

pub fn parse_numstat(output: &str) -> Vec<ChangedFile> {
    let mut files = Vec::new();
    let mut tokens = output.split('\0').filter(|token| !token.is_empty());
    while let Some(token) = tokens.next() {
        let mut fields = token.splitn(3, '\t');
        let Some(additions) = fields.next() else {
            continue;
        };
        let Some(deletions) = fields.next() else {
            continue;
        };
        let mut path = fields.next().unwrap_or_default();
        if path.is_empty() {
            // `-z` renames are `add\tdel\t\0old\0new\0`; show the new path.
            let _old_path = tokens.next();
            path = tokens.next().unwrap_or_default();
        }
        if path.is_empty() {
            continue;
        }
        files.push(ChangedFile {
            path: path.to_owned(),
            additions: additions.parse().unwrap_or(0),
            deletions: deletions.parse().unwrap_or(0),
            binary: additions == "-" || deletions == "-",
        });
    }
    files
}

pub fn parse_status(output: &str) -> RepoStatus {
    let mut status = RepoStatus {
        clean: true,
        ..RepoStatus::default()
    };

    let mut fields = output.split('\0').filter(|field| !field.is_empty());
    while let Some(field) = fields.next() {
        if let Some(header) = field.strip_prefix("## ") {
            parse_branch_header(header, &mut status);
            continue;
        }
        if field.len() < 3 {
            continue;
        }

        let mut chars = field.chars();
        let index = chars.next().unwrap_or(' ');
        let worktree = chars.next().unwrap_or(' ');
        let path: String = chars.skip(1).collect();
        let old_path = if matches!(index, 'R' | 'C') || matches!(worktree, 'R' | 'C') {
            fields.next().map(str::to_owned)
        } else {
            None
        };
        status.files.push(StatusFile {
            path,
            old_path,
            status: StatusEntry { index, worktree },
            additions: 0,
            deletions: 0,
            binary: false,
        });
    }

    status.clean = status.files.is_empty();
    status
}

pub(super) fn parse_branch_header(header: &str, status: &mut RepoStatus) {
    let head = header.split(" [").next().unwrap_or(header);

    if head == "HEAD (no branch)" {
        status.detached = true;
    } else if let Some(branch) = head.strip_prefix("No commits yet on ") {
        status.branch = Some(branch.to_owned());
    } else if let Some((local, upstream)) = head.split_once("...") {
        status.branch = Some(local.to_owned());
        if upstream != "gone" && !upstream.is_empty() && !header.contains("[gone]") {
            status.upstream = Some(upstream.to_owned());
        }
    } else if !head.is_empty() {
        status.branch = Some(head.to_owned());
    }

    if let Some(start) = header.find('[')
        && let Some(end) = header[start..].find(']')
    {
        let counters = &header[start + 1..start + end];
        for counter in counters.split(',') {
            let counter = counter.trim();
            if let Some(value) = counter.strip_prefix("ahead ") {
                status.ahead = value.parse().unwrap_or(0);
            } else if let Some(value) = counter.strip_prefix("behind ") {
                status.behind = value.parse().unwrap_or(0);
            }
        }
    }
}

pub fn parse_refs(output: &str) -> Vec<RefInfo> {
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.splitn(4, '\t').collect();
            if fields.len() < 3 {
                return None;
            }
            let full_name = fields[0];
            let kind = if full_name.starts_with("refs/heads/") {
                RefKind::Branch
            } else if full_name.starts_with("refs/remotes/") {
                RefKind::RemoteBranch
            } else if full_name.starts_with("refs/tags/") {
                RefKind::Tag
            } else if full_name == "HEAD" {
                RefKind::Head
            } else {
                RefKind::Other
            };
            Some(RefInfo {
                full_name: full_name.to_owned(),
                name: fields[2].to_owned(),
                target: fields[1].to_owned(),
                kind,
            })
        })
        .collect()
}

pub fn parse_stashes(output: &str) -> Vec<StashEntry> {
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.splitn(4, '\t').collect();
            if fields.len() < 3 {
                return None;
            }
            let (parents, message) = match fields.get(3) {
                Some(message) => (fields[2], *message),
                None => ("", fields[2]),
            };
            Some(StashEntry {
                selector: fields[0].to_owned(),
                id: fields[1].to_owned(),
                base: parents
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                message: message.to_owned(),
            })
        })
        .collect()
}

pub fn parse_remotes(output: &str) -> Vec<RemoteInfo> {
    let mut remotes: Vec<RemoteInfo> = Vec::new();
    for line in output.lines() {
        let Some((name, rest)) = line.split_once('\t') else {
            continue;
        };
        let rest = rest.trim_end();
        let (url, direction) = if let Some(url) = rest.strip_suffix(" (fetch)") {
            (url, "(fetch)")
        } else if let Some(url) = rest.strip_suffix(" (push)") {
            (url, "(push)")
        } else {
            continue;
        };
        let remote = if let Some(remote) = remotes.iter_mut().find(|remote| remote.name == name) {
            remote
        } else {
            remotes.push(RemoteInfo {
                name: name.to_owned(),
                fetch_url: String::new(),
                push_url: String::new(),
            });
            remotes.last_mut().expect("just pushed")
        };
        match direction {
            "(fetch)" if remote.fetch_url.is_empty() => remote.fetch_url = url.to_owned(),
            "(push)" if remote.push_url.is_empty() => remote.push_url = url.to_owned(),
            _ => {}
        }
    }
    for remote in &mut remotes {
        if remote.push_url.is_empty() {
            remote.push_url = remote.fetch_url.clone();
        }
    }
    remotes
}

pub fn parse_submodules(output: &str) -> Vec<SubmoduleInfo> {
    output
        .lines()
        .filter_map(|line| {
            if line.trim().is_empty() {
                return None;
            }
            let (marker, rest) = line.split_at(1);
            let rest = rest.trim_start();
            let (id, remainder) = rest.split_once(' ').unwrap_or((rest, ""));
            let (path, describe) = match remainder.rfind(" (") {
                Some(index) => (
                    &remainder[..index],
                    Some(remainder[index + 2..].trim_end_matches(')').to_owned()),
                ),
                None => (remainder, None),
            };
            let state = match marker {
                " " => SubmoduleState::Current,
                "+" => SubmoduleState::Modified,
                "-" => SubmoduleState::Uninitialized,
                "U" => SubmoduleState::Conflict,
                _ => SubmoduleState::Unknown,
            };
            Some(SubmoduleInfo {
                path: path.to_owned(),
                id: id.to_owned(),
                state,
                describe,
            })
        })
        .collect()
}

pub fn parse_worktrees(output: &str) -> Vec<WorktreeInfo> {
    let mut worktrees = Vec::new();
    let mut current: Option<WorktreeInfo> = None;

    for line in output.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if let Some(worktree) = current.take() {
                worktrees.push(worktree);
            }
            continue;
        }

        let Some((key, value)) = line.split_once(' ') else {
            if let Some(worktree) = current.as_mut() {
                match line {
                    "bare" => worktree.bare = true,
                    "detached" => worktree.detached = true,
                    "locked" => worktree.locked = Some(String::new()),
                    "prunable" => worktree.prunable = Some(String::new()),
                    _ => {}
                }
            }
            continue;
        };

        match key {
            "worktree" => {
                current = Some(WorktreeInfo {
                    path: PathBuf::from(value),
                    ..WorktreeInfo::default()
                });
            }
            "HEAD" => {
                if let Some(worktree) = current.as_mut() {
                    worktree.head = Some(value.to_owned());
                }
            }
            "branch" => {
                if let Some(worktree) = current.as_mut() {
                    worktree.branch = Some(
                        value
                            .strip_prefix("refs/heads/")
                            .unwrap_or(value)
                            .to_owned(),
                    );
                }
            }
            "locked" => {
                if let Some(worktree) = current.as_mut() {
                    worktree.locked = Some(value.to_owned());
                }
            }
            "prunable" => {
                if let Some(worktree) = current.as_mut() {
                    worktree.prunable = Some(value.to_owned());
                }
            }
            _ => {}
        }
    }

    worktrees
}

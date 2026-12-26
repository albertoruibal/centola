use git_centola_types::{ForgeKind, ForgePreference};

/// The host of an HTTPS, SSH, or scp-like remote URL, lowercased.
pub fn host_of(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }

    if !url.contains("://")
        && let Some((_, rest)) = url.split_once('@')
    {
        let host = if rest.starts_with('[') {
            rest.find(']').map(|index| &rest[..=index])?
        } else {
            rest.split_once(':').map(|(host, _)| host)?
        };
        if !host.contains('/') {
            return Some(host.to_ascii_lowercase());
        }
    }

    let lower = url.to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &url["https://".len()..]
    } else if lower.starts_with("http://") {
        &url["http://".len()..]
    } else if lower.starts_with("ssh://") {
        &url["ssh://".len()..]
    } else if lower.starts_with("git://") {
        &url["git://".len()..]
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if host_port.starts_with('[') {
        host_port
            .find(']')
            .map(|index| &host_port[..=index])
            .unwrap_or(host_port)
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}
/// Infer the forge from an origin URL: known hosts or the configured base URLs.
pub fn detect_forge_from_remote(
    url: &str,
    github_base_url: &str,
    gitlab_base_url: &str,
) -> Option<ForgeKind> {
    let host = host_of(url)?;
    if host == "github.com" {
        return Some(ForgeKind::GitHub);
    }
    if host == "gitlab.com" {
        return Some(ForgeKind::GitLab);
    }
    if host_of(github_base_url).as_deref() == Some(host.as_str()) {
        return Some(ForgeKind::GitHub);
    }
    if host_of(gitlab_base_url).as_deref() == Some(host.as_str()) {
        return Some(ForgeKind::GitLab);
    }
    None
}

/// Resolve the forge for a repository: preference, then origin, then tokens, then GitLab.
pub fn resolve_forge(
    preference: ForgePreference,
    origin_url: Option<&str>,
    github_base_url: &str,
    gitlab_base_url: &str,
    has_github_token: bool,
    has_gitlab_token: bool,
) -> ForgeKind {
    match preference {
        ForgePreference::GitHub => return ForgeKind::GitHub,
        ForgePreference::GitLab => return ForgeKind::GitLab,
        ForgePreference::Auto => {}
    }

    if let Some(origin) = origin_url
        && let Some(kind) = detect_forge_from_remote(origin, github_base_url, gitlab_base_url)
    {
        return kind;
    }

    match (has_github_token, has_gitlab_token) {
        (true, false) => ForgeKind::GitHub,
        (false, true) => ForgeKind::GitLab,
        _ => ForgeKind::GitLab,
    }
}

/// Turn a git remote URL into an `owner/name` (or `group/project`) path.
pub fn project_from_remote(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }

    // URL forms must be parsed before scp-like syntax: `ssh://git@host:2222/g/p.git`
    // also contains an `@` and a `:`, which the scp branch would misread as a
    // project path of `2222/g/p`.
    if let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("ssh://"))
    {
        let authority_end = rest.find('/').unwrap_or(rest.len());
        let rest = if let Some(at) = rest[..authority_end].rfind('@') {
            &rest[at + 1..]
        } else {
            rest
        };
        let path = rest.split_once('/').map(|(_, path)| path)?;
        let path = path.trim_start_matches('/');
        let path = path.split(['?', '#']).next().unwrap_or(path);
        return Some(path.trim_end_matches(".git").to_owned());
    }

    if let Some((_, rest)) = url.split_once('@')
        && let Some((_, path)) = rest.split_once(':')
        && !path.starts_with('/')
    {
        return Some(path.trim_end_matches(".git").to_owned());
    }

    None
}

/// Hidden ref used to store a fetched request head, under the Centola namespace.
pub fn hidden_head_ref(kind: ForgeKind, iid: u64) -> String {
    match kind {
        ForgeKind::GitHub => format!("refs/centola/pr/{iid}"),
        ForgeKind::GitLab => format!("refs/centola/mr/{iid}"),
    }
}

/// The remote ref a request head is fetched from.
pub fn request_head_ref(kind: ForgeKind, iid: u64) -> String {
    match kind {
        ForgeKind::GitHub => format!("refs/pull/{iid}/head"),
        ForgeKind::GitLab => format!("refs/merge-requests/{iid}/head"),
    }
}

pub fn forge_label(kind: ForgeKind) -> (&'static str, &'static str) {
    match kind {
        ForgeKind::GitLab => ("merge request", "MR"),
        ForgeKind::GitHub => ("pull request", "PR"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_remote_hosts() {
        assert_eq!(
            host_of("git@github.com:owner/repo.git").as_deref(),
            Some("github.com")
        );
        assert_eq!(
            host_of("https://gitlab.com/group/project.git").as_deref(),
            Some("gitlab.com")
        );
        assert_eq!(
            host_of("ssh://git@git.example.com:2222/group/project.git").as_deref(),
            Some("git.example.com")
        );
        assert_eq!(
            host_of("https://user@GitHub.com/owner/repo").as_deref(),
            Some("github.com")
        );
        assert_eq!(host_of("not a url"), None);
        assert_eq!(host_of(""), None);
    }

    #[test]
    fn detects_known_and_configured_hosts() {
        assert_eq!(
            detect_forge_from_remote("git@github.com:o/r.git", "", ""),
            Some(ForgeKind::GitHub)
        );
        assert_eq!(
            detect_forge_from_remote("https://gitlab.com/o/r", "", ""),
            Some(ForgeKind::GitLab)
        );
        assert_eq!(
            detect_forge_from_remote(
                "https://git.example.com/o/r",
                "https://github.com",
                "https://git.example.com",
            ),
            Some(ForgeKind::GitLab)
        );
        assert_eq!(
            detect_forge_from_remote("https://unknown.example/o/r", "", ""),
            None
        );
    }

    #[test]
    fn extracts_project_paths() {
        assert_eq!(
            project_from_remote("git@github.com:owner/repo.git").as_deref(),
            Some("owner/repo")
        );
        assert_eq!(
            project_from_remote("https://gitlab.com/group/sub/project.git").as_deref(),
            Some("group/sub/project")
        );
        assert_eq!(
            project_from_remote("ssh://git@host.example/group/project").as_deref(),
            Some("group/project")
        );
        assert_eq!(
            project_from_remote("ssh://git@host.example:2222/group/project.git").as_deref(),
            Some("group/project")
        );
        assert_eq!(
            project_from_remote("https://gitlab.com:8443/group/project.git").as_deref(),
            Some("group/project")
        );
        assert_eq!(project_from_remote(""), None);
    }

    #[test]
    fn builds_namespaced_request_refs() {
        assert_eq!(hidden_head_ref(ForgeKind::GitLab, 7), "refs/centola/mr/7");
        assert_eq!(hidden_head_ref(ForgeKind::GitHub, 7), "refs/centola/pr/7");
        assert_eq!(
            request_head_ref(ForgeKind::GitLab, 7),
            "refs/merge-requests/7/head"
        );
        assert_eq!(request_head_ref(ForgeKind::GitHub, 7), "refs/pull/7/head");
    }

    #[test]
    fn resolves_preference_then_origin_then_tokens() {
        assert_eq!(
            resolve_forge(
                ForgePreference::GitHub,
                Some("git@gitlab.com:o/r.git"),
                "",
                "",
                false,
                true,
            ),
            ForgeKind::GitHub
        );
        assert_eq!(
            resolve_forge(
                ForgePreference::Auto,
                Some("git@github.com:o/r.git"),
                "",
                "",
                false,
                false,
            ),
            ForgeKind::GitHub
        );
        assert_eq!(
            resolve_forge(
                ForgePreference::Auto,
                Some("https://unknown.example/o/r"),
                "",
                "",
                true,
                false,
            ),
            ForgeKind::GitHub
        );
        assert_eq!(
            resolve_forge(ForgePreference::Auto, None, "", "", false, true),
            ForgeKind::GitLab
        );
        assert_eq!(
            resolve_forge(ForgePreference::Auto, None, "", "", false, false),
            ForgeKind::GitLab
        );
    }
}

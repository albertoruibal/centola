use std::borrow::Cow;

use git_centola_types::{Commit, ReviewRequest};

pub fn commit_matches(commit: &Commit, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let haystacks = [
        commit.id.as_str(),
        commit.short_id.as_str(),
        commit.summary.as_str(),
        commit.author_name.as_str(),
        commit.author_email.as_str(),
    ];
    if haystacks
        .iter()
        .any(|value| value.to_lowercase().contains(&query))
    {
        return true;
    }
    commit
        .refs
        .iter()
        .any(|value| value.to_lowercase().contains(&query))
}

pub fn branch_matches(name: &str, query: &str) -> bool {
    name_matches(name, query)
}

pub fn tag_matches(name: &str, query: &str) -> bool {
    name_matches(name, query)
}

fn name_matches(name: &str, query: &str) -> bool {
    let query = query.trim();
    query.is_empty() || name.to_lowercase().contains(&query.to_lowercase())
}

pub fn merge_request_matches(request: &ReviewRequest, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let iid = request.iid.to_string();
    [
        iid.as_str(),
        request.title.as_str(),
        request.author.as_str(),
        request.source_branch.as_str(),
        request.target_branch.as_str(),
        request.state.as_str(),
    ]
    .iter()
    .any(|value| value.to_lowercase().contains(&query))
}

pub fn filter_commits<'a>(commits: &'a [Commit], query: &str) -> Cow<'a, [Commit]> {
    if query.trim().is_empty() {
        return Cow::Borrowed(commits);
    }
    Cow::Owned(
        commits
            .iter()
            .filter(|commit| commit_matches(commit, query))
            .cloned()
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit() -> Commit {
        Commit {
            id: "0123456789abcdef".to_owned(),
            short_id: "0123456".to_owned(),
            summary: "Fix the review agent".to_owned(),
            author_name: "Ada Lovelace".to_owned(),
            author_email: "ada@example.com".to_owned(),
            authored_at: "2026-01-01T00:00:00+00:00".to_owned(),
            parents: Vec::new(),
            refs: vec!["main".to_owned(), "v1.0.0".to_owned()],
        }
    }

    #[test]
    fn matches_hash_summary_author_and_refs_case_insensitively() {
        let commit = commit();
        assert!(commit_matches(&commit, "0123"));
        assert!(commit_matches(&commit, "REVIEW"));
        assert!(commit_matches(&commit, "lovelace"));
        assert!(commit_matches(&commit, "V1.0.0"));
    }

    #[test]
    fn empty_query_keeps_everything() {
        let commits = vec![commit(), commit()];
        assert_eq!(filter_commits(&commits, "  ").len(), 2);
    }

    #[test]
    fn filters_out_non_matches() {
        let commits = vec![commit(), commit()];
        assert_eq!(filter_commits(&commits, "agent").len(), 2);
        assert!(filter_commits(&commits, "nothing").is_empty());
    }

    #[test]
    fn branch_search_matches_names_case_insensitively() {
        assert!(branch_matches("feature/login", "LOGIN"));
        assert!(branch_matches("main", "  ma  "));
    }

    #[test]
    fn empty_branch_search_keeps_everything() {
        assert!(branch_matches("main", ""));
        assert!(branch_matches("main", "   "));
    }

    #[test]
    fn branch_search_rejects_non_matches() {
        assert!(!branch_matches("feature/login", "hotfix"));
    }

    #[test]
    fn tag_search_matches_names_case_insensitively() {
        assert!(tag_matches("v1.0.0", "V1.0"));
        assert!(tag_matches("release-2026", "  release  "));
    }

    #[test]
    fn empty_tag_search_keeps_everything() {
        assert!(tag_matches("v1.0.0", ""));
        assert!(tag_matches("v1.0.0", "   "));
    }

    #[test]
    fn tag_search_rejects_non_matches() {
        assert!(!tag_matches("v1.0.0", "v2"));
    }

    fn merge_request() -> ReviewRequest {
        ReviewRequest {
            iid: 42,
            title: "Add the review agent".to_owned(),
            author: "Ada Lovelace".to_owned(),
            source_branch: "feature/review".to_owned(),
            target_branch: "main".to_owned(),
            state: "opened".to_owned(),
            web_url: String::new(),
            updated_at: String::new(),
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        }
    }

    #[test]
    fn merge_request_search_matches_fields_case_insensitively() {
        let request = merge_request();
        assert!(merge_request_matches(&request, "REVIEW"));
        assert!(merge_request_matches(&request, "lovelace"));
        assert!(merge_request_matches(&request, "42"));
        assert!(merge_request_matches(&request, "opened"));
    }

    #[test]
    fn empty_merge_request_search_keeps_everything() {
        assert!(merge_request_matches(&merge_request(), ""));
        assert!(merge_request_matches(&merge_request(), "   "));
    }

    #[test]
    fn merge_request_search_rejects_non_matches() {
        assert!(!merge_request_matches(&merge_request(), "hotfix"));
    }
}

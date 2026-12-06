use std::collections::HashMap;
use std::path::PathBuf;

use git_centola_types::{RepoId, RepoInfo};

use crate::error::BackendError;
use crate::repo::DiscoveredRepo;

#[derive(Debug, Default)]
pub struct RepositoryRegistry {
    next_id: u64,
    by_id: HashMap<RepoId, RepoInfo>,
    by_path: HashMap<PathBuf, RepoId>,
}

impl RepositoryRegistry {
    pub fn register(&mut self, discovered: DiscoveredRepo) -> RepoInfo {
        if let Some(id) = self.by_path.get(&discovered.root)
            && let Some(repo) = self.by_id.get(id)
        {
            return repo.clone();
        }

        self.next_id += 1;
        let info = RepoInfo {
            id: RepoId(self.next_id),
            path: discovered.root.clone(),
            git_dir: discovered.git_dir,
            name: discovered.name,
        };
        self.by_path.insert(info.path.clone(), info.id);
        self.by_id.insert(info.id, info.clone());
        info
    }

    pub fn forget(&mut self, id: RepoId) -> Option<RepoInfo> {
        let info = self.by_id.remove(&id)?;
        self.by_path.remove(&info.path);
        Some(info)
    }

    pub fn get(&self, id: RepoId) -> Result<&RepoInfo, BackendError> {
        self.by_id.get(&id).ok_or(BackendError::UnknownRepo(id))
    }

    pub fn list(&self) -> Vec<RepoInfo> {
        let mut repos: Vec<RepoInfo> = self.by_id.values().cloned().collect();
        repos.sort_by_key(|repo| repo.id);
        repos
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn discovered(path: &str, name: &str) -> DiscoveredRepo {
        DiscoveredRepo {
            root: PathBuf::from(path),
            git_dir: PathBuf::from(path).join(".git"),
            name: name.to_owned(),
        }
    }

    #[test]
    fn reuses_ids_for_the_same_path() {
        let mut registry = RepositoryRegistry::default();
        let first = registry.register(discovered("/tmp/a", "a"));
        let second = registry.register(discovered("/tmp/a", "a"));

        assert_eq!(first.id, second.id);
        assert_eq!(registry.list().len(), 1);
    }

    #[test]
    fn forgets_closed_repositories() {
        let mut registry = RepositoryRegistry::default();
        let first = registry.register(discovered("/tmp/a", "a"));
        let second = registry.register(discovered("/tmp/b", "b"));

        assert_eq!(
            registry.forget(first.id).map(|repo| repo.name),
            Some("a".to_owned())
        );
        assert!(registry.get(first.id).is_err());
        assert_eq!(registry.list().len(), 1);
        let reopened = registry.register(discovered("/tmp/a", "a"));
        assert_ne!(reopened.id, first.id);
        assert_eq!(registry.get(second.id).expect("b").name, "b");
    }

    #[test]
    fn assigns_distinct_ids() {
        let mut registry = RepositoryRegistry::default();
        let first = registry.register(discovered("/tmp/a", "a"));
        let second = registry.register(discovered("/tmp/b", "b"));

        assert_ne!(first.id, second.id);
        assert_eq!(registry.list().len(), 2);
        assert_eq!(registry.get(first.id).expect("repo").name, "a");
    }
}

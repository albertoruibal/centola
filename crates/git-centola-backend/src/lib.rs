pub mod activity;
pub mod agent_docker;
pub mod agent_jobs;
pub mod agent_tools;
pub mod agent_workspace;
pub mod ai;
pub mod config;
pub mod conflict_fix;
pub mod dispatcher;
pub mod engine;
pub mod error;
pub mod exec;
pub mod forge;
pub mod forge_client;
mod http;
pub(crate) mod model_log;
pub mod paths;
pub mod registry;
pub mod repo;
pub mod review_comments;
pub mod review_jobs;
pub mod review_target;
pub mod review_tools;
pub mod sessions;
pub mod watch;

pub use activity::{ActivityGuard, ActivityTracker};
pub use config::{
    AiSettings, ConfigError, GitHubSettings, GitLabSettings, Settings, StoredProvider, UiSettings,
};
pub use dispatcher::{Backend, run_dispatcher};
pub use error::BackendError;
pub use exec::{GitOutput, run_git, run_git_checked, run_program};
pub use git_centola_types::Theme;
pub use paths::{AppPaths, PathError};
pub use registry::RepositoryRegistry;
pub use repo::DiscoveredRepo;
pub use watch::RepoWatcher;

pub mod activity;
pub mod agent;
pub mod ai;
pub mod config;
pub mod conflict_fix;
pub mod dispatcher;
pub mod engine;
pub mod error;
mod event_channel;
pub mod exec;
pub mod forge;
pub mod forge_client;
mod http;
mod lock;
pub mod paths;
pub mod registry;
pub mod repo;
pub mod watch;

pub use activity::{ActivityGuard, ActivityTracker};
pub use config::{
    AiSettings, ConfigError, GitHubSettings, GitLabSettings, Settings, StoredProvider, UiSettings,
};
pub use dispatcher::{Backend, run_dispatcher};
pub use error::BackendError;
pub use event_channel::{EventChannel, EventSendError};
pub use exec::{GitOutput, run_git, run_git_checked, run_program};
pub use git_centola_types::Theme;
pub(crate) use lock::LockExt;
pub use paths::{AppPaths, PathError};
pub use registry::RepositoryRegistry;
pub use repo::DiscoveredRepo;
pub use watch::RepoWatcher;

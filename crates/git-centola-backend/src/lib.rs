pub mod activity;
pub mod dispatcher;
pub mod event_channel;
pub mod registry;
pub mod watch;

pub use git_centola_agent::agent;
pub use git_centola_ai::ai;
pub use git_centola_core::{
    AppPaths, BackendError, LockExt, PathError, config, error, exec, http, lock, paths, protocol,
};
pub use git_centola_forge::{forge, forge_client};
pub use git_centola_git::repo;

pub use activity::{ActivityGuard, ActivityTracker};
pub use config::{
    AiSettings, ConfigError, GitHubSettings, GitLabSettings, Settings, StoredProvider, UiSettings,
};
pub use dispatcher::{Backend, run_dispatcher};
pub use event_channel::{EventChannel, EventSendError};
pub use exec::{GitOutput, run_git, run_git_checked, run_program};
pub use git_centola_types::Theme;
pub use registry::RepositoryRegistry;
pub use repo::DiscoveredRepo;
pub use watch::RepoWatcher;

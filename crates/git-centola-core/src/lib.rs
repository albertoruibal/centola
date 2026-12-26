pub mod config;
pub mod error;
pub mod exec;
pub mod http;
pub mod lock;
pub mod paths;
pub mod protocol;

pub use config::{
    AiSettings, ConfigError, GitHubSettings, GitLabSettings, Settings, StoredProvider, UiSettings,
};
pub use error::BackendError;
pub use exec::{GitOutput, run_git, run_git_checked, run_program};
pub use lock::LockExt;
pub use paths::{AppPaths, PathError};

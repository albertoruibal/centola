mod app;
pub mod coding_agent;
mod dates;
pub mod dialogs;
pub mod host;
pub mod icons;
pub mod review;
pub mod search;
mod state;
pub mod theme;
pub mod toasts;
pub mod widgets;
pub mod workspace;

pub use app::{CentolaApp, run};
pub use state::AppState;

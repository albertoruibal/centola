use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunJobState {
    Running,
    Paused,
    Done,
    Error,
    Cancelled,
}

pub mod auditor;
pub mod coder;
pub mod reviewer;

pub use auditor::*;
pub use coder::*;
pub use reviewer::*;

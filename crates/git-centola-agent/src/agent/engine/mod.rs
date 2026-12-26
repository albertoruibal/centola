//! Shared execution primitives used by the Reviewer, Coder, and Auditor
//! harnesses. Harness-specific prompts, state machines, and reporting tools
//! stay in their own modules.

pub mod batch;
pub mod budget;
pub mod completion;
pub mod control;
pub mod guards;
pub mod registry;
pub mod run;
pub mod sandbox;

pub use control::RunControl;
pub use sandbox::RunSandboxConfig;

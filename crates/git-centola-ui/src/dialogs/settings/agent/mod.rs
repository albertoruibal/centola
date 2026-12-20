mod auditor;
mod coder;
mod reviewer;

/// Visible rows of the agent instruction editors, so the Reviewer and Auditor
/// text boxes line up at the same height and only their labels differ.
pub(in crate::dialogs::settings) const INSTRUCTION_ROWS: usize = 10;

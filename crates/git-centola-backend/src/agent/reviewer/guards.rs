#[allow(unused_imports)]
pub use crate::agent::engine::budget::*;
#[allow(unused_imports)]
pub use crate::agent::engine::guards::*;

/// Sent when the loop guard fires: the round contributed nothing the model
/// has not already seen, so re-searching is pointless.
pub(super) const WRAPUP_NUDGE: &str = "The review is looping: the last rounds repeated tool calls that already ran. Wrap up now: if you found anything not yet reported, call add_comment for it; otherwise call finish_batch to end the batch.";
/// Sent on every round after the batch limits hit: the model must report or
/// finish — read/search calls are refused by the engine, so prose answers can
/// no longer carry findings nowhere. Wording validated live: with
/// tool_choice "required" the model emits add_comment immediately.
pub(super) const ROUND_LIMIT_NUDGE: &str = "The batch reached its round limit. Do not run more read_file, search_code, or list_files calls — they are refused now. Call add_comment now for each finding you have not reported yet (file, line, description), then call finish_batch to end the batch.";

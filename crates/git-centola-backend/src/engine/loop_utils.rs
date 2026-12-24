//! Shared loop plumbing for agent jobs. Review-specific nudge/guard copy stays
//! in `agent/reviewer/`; this module only holds the mechanics both loops share.

use std::collections::{HashSet, VecDeque};

use serde_json::{Value, json};

use crate::agent::tools::{ChatMessage, ToolCall, messages_tokens, summarize_result};

/// How many times a tool-call round may repeat before it is treated as a loop.
pub(crate) const MAX_REPEAT_ROUNDS: usize = 3;
/// Longest repeating cycle of tool-call rounds treated as a loop. Models often
/// alternate between two (or a few) identical rounds instead of repeating one,
/// so checking only consecutive rounds misses those loops.
pub(crate) const MAX_REPEAT_PERIOD: usize = 3;
/// How many times a single round signature may appear anywhere inside the
/// recent-signatures window before it is treated as a loop. This catches
/// wandering cycles (A B C D A B E A B F…) whose period exceeds
/// `MAX_REPEAT_PERIOD` and would otherwise never match `repeats_cycle`.
pub(crate) const MAX_SIGNATURE_OCCURRENCES: usize = 3;
const REPEAT_OVERLAP: f64 = 0.6;
const REPEAT_WINDOW_CHARS: usize = 4000;

pub(crate) fn shingles(text: &str) -> HashSet<String> {
    let sliced = if text.chars().count() > REPEAT_WINDOW_CHARS {
        text.chars()
            .skip(text.chars().count() - REPEAT_WINDOW_CHARS)
            .collect::<String>()
    } else {
        text.to_owned()
    };
    let normalized: String = sliced
        .to_ascii_lowercase()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { ' ' })
        .collect();
    let words: Vec<&str> = normalized.split_whitespace().collect();
    let mut grams = HashSet::new();
    for window in words.windows(3) {
        grams.insert(window.join(" "));
    }
    grams
}

pub(crate) fn looks_repeated(current: &str, previous: &str) -> bool {
    let a = shingles(current);
    let b = shingles(previous);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let hits = a.iter().filter(|gram| b.contains(*gram)).count();
    (hits as f64) / (a.len().min(b.len()) as f64) > REPEAT_OVERLAP
}

pub(crate) fn call_key(call: &ToolCall) -> String {
    format!(
        "{}\u{0}{}",
        call.name,
        serde_json::to_string(&call.args).unwrap_or_default()
    )
}

pub(crate) fn round_signature(calls: &[ToolCall]) -> String {
    let mut parts: Vec<String> = calls.iter().map(call_key).collect();
    parts.sort();
    parts.join("\u{1}")
}

/// True when the tail of the recent round `signatures` is a block of length
/// `1..=MAX_REPEAT_PERIOD` repeated enough times to be a loop. A model that
/// alternates between two identical rounds (ABAB…) never repeats the same
/// signature consecutively, so the period must be checked, not just the
/// immediately previous round.
pub(crate) fn repeats_cycle(signatures: &VecDeque<String>) -> bool {
    for period in 1..=MAX_REPEAT_PERIOD {
        let span = period * (MAX_REPEAT_ROUNDS + 1);
        if signatures.len() < span {
            continue;
        }
        let tail: Vec<&String> = signatures.iter().skip(signatures.len() - span).collect();
        if tail
            .iter()
            .skip(period)
            .enumerate()
            .all(|(index, signature)| *signature == tail[index])
        {
            return true;
        }
    }
    false
}

/// Second net for wandering loops: the same signature appearing too often
/// anywhere inside a window that outgrows every period `repeats_cycle` can
/// see.
pub(crate) fn signature_occurrences(signatures: &VecDeque<String>) -> usize {
    let last = signatures.back();
    last.map_or(0, |signature| {
        signatures
            .iter()
            .filter(|round| *round == signature)
            .count()
    })
}

/// Sliding window of round signatures used to pause repeated or cycling
/// tool-call loops.
#[derive(Default)]
pub(crate) struct LoopDetector {
    recent: VecDeque<String>,
}

impl LoopDetector {
    pub(crate) fn clear(&mut self) {
        self.recent.clear();
    }

    /// Record one tool-call round and report whether the model is looping.
    pub(crate) fn record(&mut self, calls: &[ToolCall]) -> bool {
        self.recent.push_back(round_signature(calls));
        while self.recent.len() > MAX_REPEAT_PERIOD * (MAX_REPEAT_ROUNDS + 1) {
            self.recent.pop_front();
        }
        repeats_cycle(&self.recent)
            || signature_occurrences(&self.recent) > MAX_SIGNATURE_OCCURRENCES
    }
}

pub(crate) fn to_wire(message: &ChatMessage) -> Value {
    if message.role == "tool" {
        return json!({
            "role": "tool",
            "content": message.content,
            "tool_call_id": message.tool_call_id.clone().unwrap_or_default(),
        });
    }
    if message.role == "assistant" && !message.tool_calls.is_empty() {
        return json!({
            "role": "assistant",
            "content": message.content,
            "tool_calls": message.tool_calls.iter().map(|call| json!({
                "id": call.id,
                "type": "function",
                "function": {
                    "name": call.name,
                    "arguments": serde_json::to_string(&call.args).unwrap_or_default(),
                }
            })).collect::<Vec<_>>(),
        });
    }
    json!({ "role": message.role, "content": message.content })
}

pub(crate) fn messages_from_prompt(text: &str) -> Option<Vec<ChatMessage>> {
    let parsed: Value = serde_json::from_str(text).ok()?;
    let messages = parsed["messages"].as_array()?;
    let mut out = Vec::with_capacity(messages.len());
    for raw in messages {
        let role = raw["role"].as_str()?;
        if !matches!(role, "system" | "user" | "assistant" | "tool") {
            return None;
        }
        let mut message = ChatMessage {
            role: role.to_owned(),
            content: raw["content"].as_str().unwrap_or_default().to_owned(),
            tool_call_id: raw["tool_call_id"].as_str().map(ToOwned::to_owned),
            tool_calls: Vec::new(),
        };
        if role == "assistant"
            && let Some(calls) = raw["tool_calls"].as_array()
        {
            message.tool_calls = calls
                .iter()
                .map(|call| ToolCall {
                    id: call["id"].as_str().unwrap_or_default().to_owned(),
                    name: call["function"]["name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    args: serde_json::from_str(
                        call["function"]["arguments"].as_str().unwrap_or("{}"),
                    )
                    .ok()
                    .filter(Value::is_object)
                    .unwrap_or_else(|| json!({})),
                })
                .collect();
        }
        out.push(message);
    }
    Some(out)
}

/// Start condensing older history before the prompt fills the model window.
/// Compaction only touches messages outside the recent tail, so the stable
/// prefix stays cacheable until the conversation actually crosses the trigger.
///
/// Bigger windows delay condensing: erased tool results are what force models
/// to re-read files (2026-12-23 coder audit: 362/371 prompts held condensed
/// markers and one file was re-read 46 times), and a large window can hold
/// almost the whole conversation while staying cacheable. The `prune_messages`
/// ladder only runs when the budget is truly exhausted, so the higher trigger
/// never overflows the context.
const COMPACT_TRIGGER_FRACTION: f64 = 0.5;
const COMPACT_TRIGGER_FRACTION_EXTENDED: f64 = 0.9;
/// Windows at or above this size use the extended compaction trigger: they
/// hold tool content long enough that the model rarely needs to re-read.
pub(crate) const COMPACT_EXTENDED_WINDOW: usize = 32 * 1024;
const COMPACT_RECENT_MESSAGES: usize = 8;
const COMPACT_MIN_CHARS: usize = 200;

pub(crate) fn compact_trigger_for(budget: usize, window: usize) -> usize {
    let fraction = if window >= COMPACT_EXTENDED_WINDOW {
        COMPACT_TRIGGER_FRACTION_EXTENDED
    } else {
        COMPACT_TRIGGER_FRACTION
    };
    ((budget as f64) * fraction).floor() as usize
}

pub(crate) fn compact_messages(messages: &mut [ChatMessage], budget: usize, window: usize) {
    if budget == 0 || messages.len() <= COMPACT_RECENT_MESSAGES + 1 {
        return;
    }
    let trigger = compact_trigger_for(budget, window);
    if messages_tokens(messages) <= trigger {
        return;
    }
    let cutoff = messages.len().saturating_sub(COMPACT_RECENT_MESSAGES);
    for message in messages.iter_mut().skip(1).take(cutoff.saturating_sub(1)) {
        if message.role == "tool" && message.content.chars().count() > COMPACT_MIN_CHARS {
            message.content = format!(
                "(earlier observation, condensed) {}",
                summarize_result(&message.content)
            );
        }
    }
    if messages_tokens(messages) <= trigger {
        return;
    }
    for message in messages.iter_mut().skip(1).take(cutoff.saturating_sub(1)) {
        if message.role == "assistant" && message.content.chars().count() > COMPACT_MIN_CHARS {
            message.content = format!(
                "(earlier assistant message, condensed) {}",
                summarize_result(&message.content)
            );
        }
    }
}

/// Tool results with at least this many characters carry file state the model
/// reasons from; a summary in place of such a read is what drives re-read
/// churn, so the overflow ladder pins them at full fidelity.
const PINNED_RESULT_CHARS: usize = 2048;
/// Newest tool results always kept at full fidelity by the overflow ladder.
const PINNED_RECENT_RESULTS: usize = 8;

/// Index of the oldest tool result inside the newest [`PINNED_RECENT_RESULTS`]
/// tool results, or 0 when there are fewer tool results than that.
fn pin_boundary(messages: &[ChatMessage]) -> usize {
    let mut seen = 0usize;
    for (index, message) in messages.iter().enumerate().rev() {
        if message.role == "tool" {
            seen += 1;
            if seen == PINNED_RECENT_RESULTS {
                return index;
            }
        }
    }
    0
}

fn condense(message: &mut ChatMessage) {
    message.content = format!(
        "(earlier observation, condensed) {}",
        summarize_result(&message.content)
    );
}

/// Fit the history under `budget`; false only when even the fully-erased
/// ladder cannot fit, which fails the run.
///
/// Content survives as long as possible: short results condense first, long
/// file-content results ([`PINNED_RESULT_CHARS`]+) stay verbatim, and the
/// newest [`PINNED_RECENT_RESULTS`] tool results always survive every stage
/// (they may be condensed oldest-first only when nothing cheaper remains).
/// Erasure lands oldest-first so what the model keeps is what it inspected
/// most recently.
pub(crate) fn prune_messages(messages: &mut [ChatMessage], budget: usize, window: usize) -> bool {
    compact_messages(messages, budget, window);
    if messages_tokens(messages) <= budget {
        return true;
    }
    let boundary = pin_boundary(messages);
    let short_tools: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(index, message)| {
            message.role == "tool"
                && (boundary == 0 || *index < boundary)
                && message.content.chars().count() > 200
                && message.content.chars().count() < PINNED_RESULT_CHARS
        })
        .map(|(index, _)| index)
        .collect();
    let long_unpinned: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(index, message)| {
            message.role == "tool"
                && (boundary == 0 || *index < boundary)
                && message.content.chars().count() >= PINNED_RESULT_CHARS
        })
        .map(|(index, _)| index)
        .collect();
    let long_pinned: Vec<usize> = match boundary {
        0 => Vec::new(),
        _ => messages
            .iter()
            .enumerate()
            .filter(|(index, message)| {
                message.role == "tool"
                    && *index >= boundary
                    && message.content.chars().count() >= PINNED_RESULT_CHARS
            })
            .map(|(index, _)| index)
            .collect(),
    };
    let assistants: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| message.role == "assistant" && message.content.chars().count() > 200)
        .map(|(index, _)| index)
        .collect();

    // Stage 1 — condense unpinned results (short first) and long assistant
    // text to one-line summaries. Nothing is lost outright yet.
    for index in short_tools.iter().copied() {
        condense(&mut messages[index]);
    }
    if messages_tokens(messages) <= budget {
        return true;
    }
    for index in assistants.iter().copied() {
        messages[index].content = format!(
            "(earlier assistant message, condensed) {}",
            summarize_result(&messages[index].content)
        );
    }
    if messages_tokens(messages) <= budget {
        return true;
    }
    // Stage 2 — condense unpinned long results oldest-first, one by one; stop
    // as soon as the budget is met so the newest reads survive verbatim.
    for index in long_unpinned.iter().copied() {
        condense(&mut messages[index]);
        if messages_tokens(messages) <= budget {
            return true;
        }
    }
    // Stage 3 — erase unpinned short results oldest-first.
    for index in short_tools.iter().copied() {
        messages[index].content = "(tool result omitted to fit the model context)".to_owned();
        if messages_tokens(messages) <= budget {
            return true;
        }
    }
    // Stage 4 — erase condensed long results oldest-first.
    for index in long_unpinned.iter().copied() {
        messages[index].content = "(tool result omitted to fit the model context)".to_owned();
        if messages_tokens(messages) <= budget {
            return true;
        }
    }
    // Stage 5 — erase short assistant text, then blank assistant turns
    // outside the pinned window.
    for index in assistants.iter().copied() {
        messages[index].content = "(assistant message omitted to fit the model context)".to_owned();
    }
    if messages_tokens(messages) <= budget {
        return true;
    }
    // Stage 6 — the budget still does not fit even with everything older
    // erased: give up verbatim form inside the pinned window too, oldest
    // first, stopping as soon as it fits. A summary still tells the model
    // what a read contained, so this costs one re-read at most.
    for index in long_pinned.iter().copied() {
        condense(&mut messages[index]);
        if messages_tokens(messages) <= budget {
            return true;
        }
    }
    if long_pinned.len() == boundary.saturating_sub(1) {
        // Every pinned long is condensed; erasing the rest is the last call.
        if messages_tokens(messages) > budget {
            return false;
        }
    }
    if messages_tokens(messages) <= budget {
        return true;
    }
    // Blanking short entries that remain inside the pinned window.
    for index in short_tools.iter().copied() {
        if index >= boundary {
            continue;
        }
        messages[index].content = "(tool result omitted to fit the model context)".to_owned();
        if messages_tokens(messages) <= budget {
            return true;
        }
    }
    // Last resort: summarize anything oversized left anywhere.
    for message in messages.iter_mut().skip(1) {
        if message.content.chars().count() > 120 {
            message.content = summarize_result(&message.content);
        }
    }
    messages_tokens(messages) <= budget
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(role: &str, content: &str) -> ChatMessage {
        ChatMessage {
            role: role.to_owned(),
            content: content.to_owned(),
            tool_call_id: (role == "tool").then(|| "call".to_owned()),
            tool_calls: Vec::new(),
        }
    }

    #[test]
    fn compacts_old_tool_results_before_the_budget_is_full() {
        let old = "x".repeat(1000);
        let mut messages = vec![message("system", "rules"), message("user", "task")];
        for _ in 0..10 {
            messages.push(message("tool", &old));
        }
        let budget = 4000;
        let before = messages_tokens(&messages);
        assert!(before > compact_trigger_for(budget, 8192));
        assert!(before < budget);

        compact_messages(&mut messages, budget, 8192);

        assert!(messages[2].content.contains("condensed"));
        assert!(messages[3].content.contains("condensed"));
        assert_eq!(messages[11].content, old, "recent results stay intact");
        assert!(messages_tokens(&messages) < before);
    }

    #[test]
    fn leaves_short_histories_and_recent_messages_alone() {
        let mut messages = vec![message("system", "rules"), message("user", "task")];
        messages.push(message("tool", &"x".repeat(1000)));
        let before = messages_tokens(&messages);
        compact_messages(&mut messages, 1000, 8192);
        assert_eq!(messages_tokens(&messages), before);
        assert!(!messages[2].content.contains("condensed"));
    }

    #[test]
    fn compaction_preserves_the_cacheable_prefix_and_recent_tail() {
        let system = message("system", "rules");
        let user = message("user", "task");
        let mut messages = vec![system.clone(), user.clone()];
        for index in 0..12 {
            messages.push(message("tool", &format!("{index}-{}", "x".repeat(1000))));
        }
        let recent_tail: Vec<ChatMessage> = messages[messages.len() - 8..].to_vec();
        let before = messages_tokens(&messages);
        compact_messages(&mut messages, 4000, 8192);
        assert!(messages_tokens(&messages) < before);
        assert_eq!(messages[0], system);
        assert_eq!(messages[1], user);
        assert!(
            messages[2]
                .content
                .contains("(earlier observation, condensed)")
        );
        assert_eq!(&messages[messages.len() - 8..], recent_tail.as_slice());
    }
    #[test]
    fn compacts_long_poll_histories_before_half_budget() {
        let mut messages = vec![message("system", "rules"), message("user", "task")];
        for index in 0..20 {
            messages.push(message(
                "tool",
                &format!("bash output {index}: {}", "log line\n".repeat(60)),
            ));
            messages.push(message(
                "assistant",
                &"checking compile progress ".repeat(25),
            ));
        }
        let budget = 12_000;
        let before = messages_tokens(&messages);
        assert!(before > compact_trigger_for(budget, 8192));
        assert!(before < budget);

        compact_messages(&mut messages, budget, 8192);

        assert!(messages[2].content.contains("condensed"));
        assert!(!messages.last().expect("last").content.contains("condensed"));
        assert!(messages_tokens(&messages) < before);
    }

    #[test]
    fn large_windows_start_condensing_late() {
        let fill = "x".repeat(1000);
        let mut messages = vec![message("system", "rules"), message("user", "task")];
        for _ in 0..10 {
            messages.push(message("tool", &fill));
        }
        // Compact at half-trait for a small window, then at the extended
        // trigger for a 64k window: the same history must stay intact.
        let budget = 4000;
        assert!(messages_tokens(&messages) > compact_trigger_for(budget, 8192));
        compact_messages(&mut messages, budget, 8192);
        assert!(messages[2].content.contains("condensed"));

        let mut keep = vec![message("system", "rules"), message("user", "task")];
        for _ in 0..10 {
            keep.push(message("tool", &fill));
        }
        let extended = compact_trigger_for(budget, 65_536);
        assert_eq!(extended, ((budget as f64) * 0.9) as usize);
        assert!(messages_tokens(&keep) < extended);
        compact_messages(&mut keep, budget, 65_536);
        assert_eq!(keep[2].content, fill, "large windows hold old content");
    }

    #[test]
    fn fit_budget_keeps_long_results_and_the_recent_pin_below_budget() {
        let long = "y".repeat(8000);
        let short = "z".repeat(600);
        let mut messages = vec![message("system", "rules"), message("user", "task")];
        for _ in 0..3 {
            messages.push(message("tool", &short)); // short: condensed in stage 1
            messages.push(message("assistant", &"reasoning ".repeat(80)));
        }
        // 10 older long file reads: condensed oldest-first in stage 2.
        for _ in 0..10 {
            messages.push(message("tool", &long));
        }
        // Newest pinned window: 8 more long reads that must survive.
        for _ in 0..8 {
            messages.push(message("tool", &long));
        }
        let budget = 12_000;
        assert!(prune_messages(&mut messages, budget, 40_960));
        assert!(messages_tokens(&messages) <= budget);
        // Stage 2 stops at the budget: the last long reads must survive
        // verbatim while the older ones condensed.
        assert!(
            messages
                .last()
                .expect("last")
                .content
                .starts_with(&"y".repeat(100))
        );
        // The first old long read is condensed, not erased.
        assert!(
            messages[8]
                .content
                .contains("(earlier observation, condensed)")
        );
        // Stage 6 stopped at the budget: the newest long reads survive
        // verbatim while older ones and the first pinned reads condensed.
        assert!(
            messages
                .last()
                .expect("last")
                .content
                .starts_with(&"y".repeat(100))
        );
        // The first old long read is condensed, not erased.
        assert!(
            messages[8]
                .content
                .contains("(earlier observation, condensed)")
        );
        // The ladder may condense into the pinned window oldest-first when
        // nothing cheaper remains, but never blanks it while something
        // cheaper exists: at least one pinned read stays verbatim.
        let verbatim_pinned = messages[pin_boundary(&messages)..]
            .iter()
            .filter(|message| message.role == "tool" && message.content == long)
            .count();
        assert!(verbatim_pinned >= 1, "a pinned read must stay verbatim");
    }

    #[test]
    fn fit_budget_refuses_only_when_even_erasing_everything_cannot_fit() {
        let fill = "x".repeat(1000);
        let mut messages = vec![message("system", "rules"), message("user", "task")];
        for _ in 0..30 {
            messages.push(message("tool", &fill));
        }
        assert!(messages_tokens(&messages) <= 24_000);
        let budget = 10_000;
        assert!(prune_messages(&mut messages, budget, 8192));
        assert!(messages_tokens(&messages) <= budget);
        let _ = &fill;
    }

    #[test]
    fn overflow_ladder_never_blanks_the_pinned_recent_window() {
        let fill = "w".repeat(1200); // short result: condensed then erased
        let mut messages = vec![message("system", "rules"), message("user", "task")];
        for index in 0..40 {
            messages.push(message("assistant", &"step ".repeat(50)));
            messages.push(message("tool", &format!("{index}: {fill}")));
        }
        let budget = 8_000;
        assert!(prune_messages(&mut messages, budget, 8192));
        assert!(messages_tokens(&messages) <= budget);
        let boundary = pin_boundary(&messages);
        // The newest 8 tool results must still carry their own text.
        for message in &messages[boundary..] {
            if message.role == "tool" {
                assert!(
                    message.content.contains(": www"),
                    "pinned result was erased: {}",
                    message.content
                );
            }
        }
        // Older ones are allowed to be erased.
        assert!(
            messages[5].content.contains("omitted") || messages[5].content.contains("condensed")
        );
    }
}

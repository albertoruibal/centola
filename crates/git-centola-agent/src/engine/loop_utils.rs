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
    if message.role == "user" && !message.images.is_empty() {
        let mut parts = Vec::new();
        if !message.content.is_empty() {
            parts.push(json!({ "type": "text", "text": message.content }));
        }
        for image in &message.images {
            parts.push(json!({
                "type": "image_url",
                "image_url": { "url": image.data_uri() },
            }));
        }
        return json!({ "role": "user", "content": parts });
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
            images: Vec::new(),
        };
        if let Some(parts) = raw["content"].as_array() {
            let mut text = String::new();
            for part in parts {
                if let Some(chunk) = part["text"].as_str() {
                    text.push_str(chunk);
                } else if part["type"].as_str() == Some("image_url")
                    && let Some(url) = part["image_url"]["url"].as_str()
                    && let Some(image) = crate::agent::tools::ChatImage::from_data_uri(url)
                {
                    message.images.push(image);
                }
            }
            message.content = text;
        }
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
const CONDENSED_TOOL_PREFIX: &str = "(earlier observation, condensed) ";
const CONDENSED_ASSISTANT_PREFIX: &str = "(earlier assistant message, condensed) ";
const OMITTED_TOOL_CONTENT: &str = "(tool result omitted to fit the model context)";
const OMITTED_ASSISTANT_CONTENT: &str = "(assistant message omitted to fit the model context)";
/// Longest string argument kept verbatim when condensing an old tool call.
const MAX_TOOL_ARG_CHARS: usize = 120;
/// If condensing the individual argument values still leaves a tool call larger
/// than this, collapse the whole argument object to a one-line summary.
const MAX_TOOL_ARGS_CHARS: usize = 512;

fn condense_tool_content(message: &mut ChatMessage) {
    if message.role == "tool"
        && message.content.chars().count() > COMPACT_MIN_CHARS
        && !message.content.starts_with(CONDENSED_TOOL_PREFIX)
    {
        message.content = format!(
            "{CONDENSED_TOOL_PREFIX}{}",
            summarize_result(&message.content)
        );
    }
}

fn condense_assistant_content(message: &mut ChatMessage) {
    if message.role == "assistant"
        && message.content.chars().count() > COMPACT_MIN_CHARS
        && !message.content.starts_with(CONDENSED_ASSISTANT_PREFIX)
    {
        message.content = format!(
            "{CONDENSED_ASSISTANT_PREFIX}{}",
            summarize_result(&message.content)
        );
    }
}

fn condense_arg_value(value: &mut Value) {
    match value {
        Value::String(text) => {
            if text.chars().count() > MAX_TOOL_ARG_CHARS {
                *text = summarize_result(text);
            }
        }
        Value::Array(items) => {
            for item in items {
                condense_arg_value(item);
            }
        }
        Value::Object(map) => {
            for value in map.values_mut() {
                condense_arg_value(value);
            }
        }
        _ => {}
    }
}

fn condense_tool_args(call: &mut ToolCall) {
    if call.args.to_string().chars().count() <= MAX_TOOL_ARG_CHARS {
        return;
    }
    condense_arg_value(&mut call.args);
    if call.args.to_string().chars().count() > MAX_TOOL_ARGS_CHARS {
        let summary = summarize_result(&call.args.to_string());
        call.args = json!({ "summary": summary });
    }
}

fn condense_tool_calls(message: &mut ChatMessage) {
    for call in &mut message.tool_calls {
        condense_tool_args(call);
    }
}

fn erase_tool_calls(message: &mut ChatMessage) {
    for call in &mut message.tool_calls {
        call.args = json!({});
    }
}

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
        condense_tool_content(message);
    }
    if messages_tokens(messages) <= trigger {
        return;
    }
    for message in messages.iter_mut().skip(1).take(cutoff.saturating_sub(1)) {
        if message.role == "assistant" {
            condense_assistant_content(message);
            condense_tool_calls(message);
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
        "{CONDENSED_TOOL_PREFIX}{}",
        summarize_result(&message.content)
    );
}

/// Fit the history under `budget`; false only when even the fully-erased
/// ladder cannot fit, which fails the run.
///
/// Content survives as long as possible: short results, assistant text, and
/// oversized tool-call arguments condense first, long file-content results
/// ([`PINNED_RESULT_CHARS`]+) stay verbatim, and the newest
/// [`PINNED_RECENT_RESULTS`] tool results are only condensed or blanked
/// oldest-first once nothing cheaper remains. Erasure lands oldest-first so
/// what the model keeps is what it inspected most recently.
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
                && message.content != OMITTED_TOOL_CONTENT
                && message.content.chars().count() > COMPACT_MIN_CHARS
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
                && message.content != OMITTED_TOOL_CONTENT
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
                    && message.content != OMITTED_TOOL_CONTENT
                    && message.content.chars().count() >= PINNED_RESULT_CHARS
            })
            .map(|(index, _)| index)
            .collect(),
    };
    let assistants: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| {
            message.role == "assistant"
                && message.content.chars().count() > COMPACT_MIN_CHARS
                && message.content != OMITTED_ASSISTANT_CONTENT
        })
        .map(|(index, _)| index)
        .collect();
    let tool_call_cutoff = if boundary == 0 {
        messages.len().saturating_sub(COMPACT_RECENT_MESSAGES)
    } else {
        boundary
    };
    let tool_call_messages: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(index, message)| {
            *index > 0
                && *index < tool_call_cutoff
                && message.role == "assistant"
                && !message.tool_calls.is_empty()
        })
        .map(|(index, _)| index)
        .collect();

    // Stage 1 — condense unpinned results (short first), long assistant
    // text, and oversized tool-call arguments to one-line summaries. Nothing
    // is lost outright yet.
    for index in short_tools.iter().copied() {
        condense_tool_content(&mut messages[index]);
    }
    if messages_tokens(messages) <= budget {
        return true;
    }
    for index in assistants.iter().copied() {
        condense_assistant_content(&mut messages[index]);
    }
    for index in tool_call_messages.iter().copied() {
        condense_tool_calls(&mut messages[index]);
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
        messages[index].content = OMITTED_TOOL_CONTENT.to_owned();
        if messages_tokens(messages) <= budget {
            return true;
        }
    }
    // Stage 4 — erase condensed long results oldest-first.
    for index in long_unpinned.iter().copied() {
        messages[index].content = OMITTED_TOOL_CONTENT.to_owned();
        if messages_tokens(messages) <= budget {
            return true;
        }
    }
    // Stage 5 — erase old tool-call arguments oldest-first, then blank
    // assistant text.
    for index in tool_call_messages.iter().copied() {
        erase_tool_calls(&mut messages[index]);
        if messages_tokens(messages) <= budget {
            return true;
        }
    }
    for index in assistants.iter().copied() {
        messages[index].content = OMITTED_ASSISTANT_CONTENT.to_owned();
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
    if messages_tokens(messages) <= budget {
        return true;
    }
    // Stage 7 — blank every remaining tool result and shrink every remaining
    // tool call/oversized content; the pinned window is a preference, not a
    // reason to fail the run.
    for index in 1..messages.len() {
        if messages[index].role == "tool" && messages[index].content != OMITTED_TOOL_CONTENT {
            messages[index].content = OMITTED_TOOL_CONTENT.to_owned();
            if messages_tokens(messages) <= budget {
                return true;
            }
        }
    }
    for index in 1..messages.len() {
        erase_tool_calls(&mut messages[index]);
        if messages[index].content.chars().count() > 120 {
            let summary = summarize_result(&messages[index].content);
            messages[index].content = summary;
        }
        if messages_tokens(messages) <= budget {
            return true;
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
            images: Vec::new(),
        }
    }

    #[test]
    fn user_messages_with_images_go_to_wire_as_content_parts() {
        let message =
            ChatMessage::user("what is this?").with_images(vec![crate::agent::tools::ChatImage {
                media_type: "image/png".to_owned(),
                data: "Zm9v".to_owned(),
            }]);
        assert_eq!(
            to_wire(&message),
            json!({
                "role": "user",
                "content": [
                    { "type": "text", "text": "what is this?" },
                    { "type": "image_url", "image_url": { "url": "data:image/png;base64,Zm9v" } }
                ]
            })
        );
        assert_eq!(
            to_wire(&ChatMessage::user("plain")),
            json!({ "role": "user", "content": "plain" })
        );
    }

    #[test]
    fn messages_from_prompt_recovers_attached_images() {
        let request = json!({
            "messages": [{
                "role": "user",
                "content": [
                    { "type": "text", "text": "look" },
                    { "type": "image_url", "image_url": { "url": "data:image/jpeg;base64,AAAA" } }
                ]
            }]
        });
        let messages = messages_from_prompt(&request.to_string()).expect("parse");
        assert_eq!(messages[0].content, "look");
        assert_eq!(messages[0].images.len(), 1);
        assert_eq!(messages[0].images[0].media_type, "image/jpeg");
        assert_eq!(messages[0].images[0].data, "AAAA");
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
    fn condenses_and_erases_tool_call_arguments_to_fit_budget() {
        let budget = 64 * 1024;
        let mut messages = vec![message("system", "rules"), message("user", "task")];
        let payload = "let x = 1;\n".repeat(120);
        let args = json!({
            "path": "crates/example/src/lib.rs",
            "old_string": payload,
            "new_string": payload,
        });
        for index in 0..120 {
            messages.push(ChatMessage {
                role: "assistant".to_owned(),
                content: String::new(),
                tool_call_id: None,
                tool_calls: vec![ToolCall {
                    id: format!("call_{index}"),
                    name: "edit_file".to_owned(),
                    args: args.clone(),
                }],
                images: Vec::new(),
            });
            messages.push(message(
                "tool",
                &format!("(earlier observation, condensed) applied edit {index}"),
            ));
            let len = messages.len();
            messages[len - 1].tool_call_id = Some(format!("call_{index}"));
        }
        let original_args_len = args.to_string().chars().count();
        assert!(messages_tokens(&messages) > budget);

        assert!(prune_messages(&mut messages, budget, 1_048_576));
        assert!(messages_tokens(&messages) <= budget);

        for index in (2..messages.len()).step_by(2) {
            let call = &messages[index].tool_calls[0];
            let expected = (index - 2) / 2;
            assert_eq!(call.id, format!("call_{expected}"));
            assert_eq!(call.name, "edit_file");
            assert_eq!(
                messages[index + 1].tool_call_id.as_deref(),
                Some(format!("call_{expected}").as_str())
            );
        }
        let oldest = &messages[2].tool_calls[0].args;
        assert!(
            oldest.to_string().chars().count() < original_args_len / 2,
            "old tool-call arguments must shrink"
        );
        let newest = &messages[messages.len() - 2].tool_calls[0].args;
        assert_eq!(newest, &args, "recent tool-call arguments stay verbatim");
    }

    #[test]
    fn erases_condensed_markers_when_still_over_budget() {
        let mut messages = vec![message("system", "rules"), message("user", "task")];
        for index in 0..40 {
            messages.push(message(
                "tool",
                &format!(
                    "(earlier observation, condensed) result {index} {}",
                    "x".repeat(70)
                ),
            ));
        }
        let before = messages_tokens(&messages);
        let budget = 1000;
        assert!(before > budget);
        assert!(messages[2].content.chars().count() < COMPACT_MIN_CHARS);

        assert!(prune_messages(&mut messages, budget, 64 * 1024));
        assert!(messages_tokens(&messages) <= budget);
        assert_eq!(messages[2].content, OMITTED_TOOL_CONTENT);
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

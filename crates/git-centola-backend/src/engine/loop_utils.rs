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

/// Per-loop wording for guards and nudges, so the agent can name its own
/// tools (`finish`/`write_file`) without forking the shared mechanics.
#[derive(Debug, Clone, Copy)]
pub struct LoopVocabulary {
    pub finish_tool: &'static str,
    pub read_tools: &'static [&'static str],
    pub write_tools: &'static [&'static str],
}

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

pub(crate) fn prune_messages(messages: &mut [ChatMessage], budget: usize) -> bool {
    if messages_tokens(messages) <= budget {
        return true;
    }
    for message in messages.iter_mut().skip(1) {
        if message.role == "tool" && message.content.chars().count() > 200 {
            message.content = format!(
                "(earlier observation, condensed) {}",
                summarize_result(&message.content)
            );
        }
    }
    if messages_tokens(messages) <= budget {
        return true;
    }
    for message in messages.iter_mut().skip(1) {
        if message.role == "assistant" && message.content.chars().count() > 200 {
            message.content = format!(
                "(earlier assistant message, condensed) {}",
                summarize_result(&message.content)
            );
        }
    }
    if messages_tokens(messages) <= budget {
        return true;
    }
    for message in messages.iter_mut().skip(1) {
        if message.role == "tool" && !message.content.is_empty() {
            message.content = "(tool result omitted to fit the model context)".to_owned();
        }
    }
    if messages_tokens(messages) <= budget {
        return true;
    }
    for message in messages.iter_mut().skip(1) {
        if message.role == "assistant" {
            if !message.content.is_empty() {
                message.content = "(assistant message omitted to fit the model context)".to_owned();
            }
            for call in &mut message.tool_calls {
                call.args = json!({});
            }
        }
    }
    if messages_tokens(messages) <= budget {
        return true;
    }
    for message in messages.iter_mut().skip(1) {
        if message.content.chars().count() > 120 {
            message.content = summarize_result(&message.content);
        }
    }
    messages_tokens(messages) <= budget
}

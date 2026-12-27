use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub args: Value,
}

/// An image attached to a chat message, carried as base64 data without the
/// `data:<media-type>;base64,` prefix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatImage {
    pub media_type: String,
    pub data: String,
}

impl ChatImage {
    pub fn data_uri(&self) -> String {
        format!("data:{};base64,{}", self.media_type, self.data)
    }

    pub fn from_data_uri(uri: &str) -> Option<Self> {
        let rest = uri.trim().strip_prefix("data:")?;
        let (meta, data) = rest.split_once(',')?;
        let media_type = meta.strip_suffix(";base64")?;
        if media_type.is_empty() || data.is_empty() {
            return None;
        }
        Some(Self {
            media_type: media_type.to_owned(),
            data: data.to_owned(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ChatImage>,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".to_owned(),
            content: content.into(),
            tool_call_id: None,
            tool_calls: Vec::new(),
            images: Vec::new(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_owned(),
            content: content.into(),
            tool_call_id: None,
            tool_calls: Vec::new(),
            images: Vec::new(),
        }
    }

    pub fn assistant(content: impl Into<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self {
            role: "assistant".to_owned(),
            content: content.into(),
            tool_call_id: None,
            tool_calls,
            images: Vec::new(),
        }
    }

    pub fn tool(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: "tool".to_owned(),
            content: content.into(),
            tool_call_id: Some(tool_call_id.into()),
            tool_calls: Vec::new(),
            images: Vec::new(),
        }
    }

    pub fn with_images(mut self, images: Vec<ChatImage>) -> Self {
        self.images = images;
        self
    }
}

/// Encode bytes as standard base64 with padding.
pub fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Decode standard base64, tolerating missing padding and whitespace.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut buffer = Vec::with_capacity(text.len() / 4 * 3);
    let mut accumulator: u32 = 0;
    let mut bits = 0u32;
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        accumulator = (accumulator << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            buffer.push((accumulator >> bits) as u8);
            accumulator &= (1 << bits) - 1;
        }
    }
    Some(buffer)
}

/// Upper bound on the observed real/estimated prompt-token ratio.
pub const MAX_TOKEN_DRIFT: f64 = 8.0;

/// Cut `text` to `max` characters, noting the truncation. `max == 0` is unlimited.
pub fn truncate(text: &str, max: usize) -> String {
    if max == 0 {
        return text.to_owned();
    }
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let head: String = text.chars().take(max).collect();
    format!("{head}\n… [truncated {} chars]", count - max)
}

/// Keep the first 60% and the last 40% of `text` (plus a marker) when it does
/// not fit in `max` characters. Unlike [`truncate`], this preserves the tail,
/// which is where build/test failures usually appear. `max == 0` is unlimited.
pub fn truncate_head_tail(text: &str, max: usize) -> String {
    if max == 0 {
        return text.to_owned();
    }
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let head_len = max * 6 / 10;
    let tail_len = max - head_len;
    let head: String = text.chars().take(head_len).collect();
    let tail: String = text.chars().skip(count - tail_len).collect();
    format!("{head}\n… [truncated {} chars] …\n{tail}", count - max)
}

/// Truncate `text` to `max_chars`, appending `suffix`. If even the suffix does
/// not fit, return the suffix prefix alone.
pub fn truncate_with_suffix(text: &str, max_chars: usize, suffix: &str) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let suffix_chars = suffix.chars().count();
    if max_chars <= suffix_chars {
        return suffix.chars().take(max_chars).collect();
    }
    let head: String = text.chars().take(max_chars - suffix_chars).collect();
    format!("{head}{suffix}")
}

/// Match a path against a shell-style glob supporting `*`, `**`, and `?`.
pub fn glob_matches(pattern: &str, path: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let path: Vec<char> = path.chars().collect();
    let mut memo = HashMap::new();
    glob_match(&pattern, &path, 0, 0, &mut memo)
}

fn glob_match(
    pattern: &[char],
    path: &[char],
    pattern_index: usize,
    path_index: usize,
    memo: &mut HashMap<(usize, usize), bool>,
) -> bool {
    if let Some(cached) = memo.get(&(pattern_index, path_index)) {
        return *cached;
    }
    let result = if pattern_index == pattern.len() {
        path_index == path.len()
    } else {
        match pattern[pattern_index] {
            '*' if pattern.get(pattern_index + 1) == Some(&'*') => {
                let after = pattern_index + 2;
                let zero_segments = if pattern.get(after) == Some(&'/') {
                    glob_match(pattern, path, after + 1, path_index, memo)
                } else {
                    glob_match(pattern, path, after, path_index, memo)
                };
                zero_segments
                    || (path_index < path.len()
                        && glob_match(pattern, path, pattern_index, path_index + 1, memo))
            }
            '*' => {
                glob_match(pattern, path, pattern_index + 1, path_index, memo)
                    || (path_index < path.len()
                        && path[path_index] != '/'
                        && glob_match(pattern, path, pattern_index, path_index + 1, memo))
            }
            '?' => {
                path_index < path.len()
                    && path[path_index] != '/'
                    && glob_match(pattern, path, pattern_index + 1, path_index + 1, memo)
            }
            literal => {
                path_index < path.len()
                    && path[path_index] == literal
                    && glob_match(pattern, path, pattern_index + 1, path_index + 1, memo)
            }
        }
    };
    memo.insert((pattern_index, path_index), result);
    result
}

pub fn matches_any_glob(path: &str, globs: &[String]) -> bool {
    globs.iter().any(|glob| glob_matches(glob, path))
}

pub fn estimate_tokens(text: &str) -> usize {
    (text.chars().count() as f64 / 3.5).ceil() as usize + 4
}

/// Token allowance for one attached image. Providers bill an image by its
/// dimensions, not by the base64 payload length, so the payload is never
/// counted as text.
pub const IMAGE_ESTIMATE_TOKENS: usize = 1600;

pub fn message_tokens(message: &ChatMessage) -> usize {
    let args = message
        .tool_calls
        .iter()
        .map(|call| call.args.to_string())
        .collect::<String>();
    estimate_tokens(&format!("{}{args}", message.content))
        + message.images.len() * IMAGE_ESTIMATE_TOKENS
}

pub fn messages_tokens(messages: &[ChatMessage]) -> usize {
    messages.iter().map(message_tokens).sum()
}

pub fn summarize_result(result: &str) -> String {
    let first = result
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    truncate(first, 120)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_and_decodes_whitespace() {
        for data in [
            &b""[..],
            &b"f"[..],
            &b"fo"[..],
            &b"foo"[..],
            &b"foobar"[..],
            &[0u8, 255, 1, 2, 3][..],
        ] {
            let encoded = base64_encode(data);
            assert_eq!(base64_decode(&encoded).expect("decode"), data);
        }
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_decode("Zm9v\nYmFy").expect("decode"), b"foobar");
        assert!(base64_decode("not base64!").is_none());
    }

    #[test]
    fn chat_image_round_trips_data_uri() {
        let image = ChatImage {
            media_type: "image/png".to_owned(),
            data: "Zm9v".to_owned(),
        };
        assert_eq!(image.data_uri(), "data:image/png;base64,Zm9v");
        assert_eq!(ChatImage::from_data_uri(&image.data_uri()), Some(image));
        assert_eq!(ChatImage::from_data_uri("https://example.com/a.png"), None);
        assert_eq!(ChatImage::from_data_uri("data:image/png,Zm9v"), None);
    }

    #[test]
    fn attached_images_are_billed_by_count_not_payload() {
        let text = ChatMessage::user("look");
        let with_image = text.clone().with_images(vec![ChatImage {
            media_type: "image/png".to_owned(),
            data: "A".repeat(100_000),
        }]);
        assert_eq!(
            message_tokens(&with_image),
            message_tokens(&text) + IMAGE_ESTIMATE_TOKENS
        );
    }
}

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::Instant;

use crate::error::BackendError;

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_HANDSHAKE_BYTES: usize = 16 * 1024;

/// A minimal synchronous-over-async DevTools protocol client: a hand-written
/// RFC 6455 WebSocket client on top of a pair of byte streams (the sandbox
/// relay's stdin/stdout). Only text frames, fragmentation, ping/pong, and
/// close are supported, which is all CDP uses.
pub(super) struct CdpSession<R, W> {
    reader: R,
    writer: W,
    next_id: u64,
    pub(super) events: Vec<Value>,
    buffer: Vec<u8>,
}

impl<R, W> CdpSession<R, W>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    /// Perform the WebSocket handshake for `path` on the DevTools endpoint.
    pub(super) async fn connect(
        mut reader: R,
        mut writer: W,
        host: &str,
        path: &str,
        deadline: Instant,
    ) -> Result<Self, BackendError> {
        let key = base64_encode(&random_bytes(16));
        let request = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {host}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        writer.write_all(request.as_bytes()).await?;
        writer.flush().await?;

        let mut buffer = Vec::new();
        let header_end = loop {
            if let Some(end) = find_bytes(&buffer, b"\r\n\r\n") {
                break end + 4;
            }
            if buffer.len() > MAX_HANDSHAKE_BYTES {
                return Err(BackendError::Upstream(
                    "Chromium sent an oversized DevTools handshake".to_owned(),
                ));
            }
            let mut chunk = [0u8; 1024];
            let read = tokio::time::timeout_at(deadline, reader.read(&mut chunk))
                .await
                .map_err(|_| {
                    BackendError::Upstream("browser_run exceeded its time budget".to_owned())
                })??;
            if read == 0 {
                return Err(BackendError::Upstream(
                    "Chromium closed the DevTools connection during the handshake".to_owned(),
                ));
            }
            buffer.extend_from_slice(&chunk[..read]);
        };
        let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
        let status_ok = head.starts_with("HTTP/1.1 101") || head.starts_with("HTTP/1.0 101");
        if !status_ok {
            let first = head.lines().next().unwrap_or("no response");
            return Err(BackendError::Upstream(format!(
                "Chromium rejected the DevTools handshake: {first}"
            )));
        }
        let expected = accept_for(&key);
        let accept_ok = head.lines().any(|line| {
            let Some((name, value)) = line.split_once(':') else {
                return false;
            };
            name.trim().eq_ignore_ascii_case("sec-websocket-accept") && value.trim() == expected
        });
        if !accept_ok {
            return Err(BackendError::Upstream(
                "Chromium returned an invalid DevTools handshake".to_owned(),
            ));
        }
        let leftover = buffer.split_off(header_end);
        Ok(Self {
            reader,
            writer,
            next_id: 1,
            events: Vec::new(),
            buffer: leftover,
        })
    }

    /// Send one CDP command and wait for its response, collecting any events
    /// that arrive in the meantime.
    pub(super) async fn send(
        &mut self,
        method: &str,
        mut params: Value,
        session_id: Option<&str>,
        deadline: Instant,
    ) -> Result<Value, BackendError> {
        let id = self.next_id;
        self.next_id += 1;
        if params.is_null() {
            params = json!({});
        }
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session_id) = session_id {
            message["sessionId"] = json!(session_id);
        }
        let text = serde_json::to_string(&message)?;
        self.write_frame(0x1, text.as_bytes()).await?;

        loop {
            let reply = self.read_message(deadline).await?;
            let value: Value = serde_json::from_str(&reply)?;
            if value.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(error) = value.get("error") {
                    return Err(BackendError::Upstream(format!(
                        "DevTools {method} failed: {}",
                        describe_error(error)
                    )));
                }
                return Ok(value.get("result").cloned().unwrap_or(Value::Null));
            }
            if value.get("method").is_some() {
                self.events.push(value);
            }
        }
    }

    /// Read events until the stream is idle for `idle`, the deadline passes, or
    /// the connection closes.
    pub(super) async fn pump(&mut self, idle: Duration, deadline: Instant) {
        let now = Instant::now();
        if deadline <= now {
            return;
        }
        let window = idle.min(deadline - now);
        loop {
            match tokio::time::timeout(window, self.read_message(deadline)).await {
                Ok(Ok(text)) => {
                    if let Ok(value) = serde_json::from_str::<Value>(&text)
                        && value.get("method").is_some()
                    {
                        self.events.push(value);
                    }
                }
                Ok(Err(_)) | Err(_) => return,
            }
        }
    }

    /// Read one complete text message, handling fragmentation, pings, and close.
    async fn read_message(&mut self, deadline: Instant) -> Result<String, BackendError> {
        let mut message = Vec::new();
        loop {
            let (opcode, fin, payload) = loop {
                if let Some(frame) = parse_frame(&mut self.buffer)? {
                    break frame;
                }
                let mut chunk = [0u8; 8192];
                let read = tokio::time::timeout_at(deadline, self.reader.read(&mut chunk))
                    .await
                    .map_err(|_| {
                        BackendError::Upstream("browser_run exceeded its time budget".to_owned())
                    })??;
                if read == 0 {
                    return Err(BackendError::Upstream(
                        "Chromium closed the DevTools connection".to_owned(),
                    ));
                }
                self.buffer.extend_from_slice(&chunk[..read]);
            };
            match opcode {
                0x8 => {
                    return Err(BackendError::Upstream(
                        "Chromium closed the DevTools connection".to_owned(),
                    ));
                }
                0x9 => {
                    self.write_frame(0xA, &payload).await?;
                }
                0xA => {}
                0x1 | 0x0 => {
                    if message.len() + payload.len() > MAX_MESSAGE_BYTES {
                        return Err(BackendError::Upstream(
                            "DevTools message exceeded the size limit".to_owned(),
                        ));
                    }
                    message.extend_from_slice(&payload);
                    if fin {
                        return Ok(String::from_utf8_lossy(&message).into_owned());
                    }
                }
                0x2 => {
                    return Err(BackendError::Upstream(
                        "DevTools sent an unsupported binary message".to_owned(),
                    ));
                }
                other => {
                    return Err(BackendError::Upstream(format!(
                        "DevTools sent an unsupported WebSocket opcode {other}"
                    )));
                }
            }
        }
    }

    async fn write_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<(), BackendError> {
        let mask = random_bytes(4);
        let frame = encode_frame(opcode, payload, [mask[0], mask[1], mask[2], mask[3]]);
        self.writer.write_all(&frame).await?;
        self.writer.flush().await?;
        Ok(())
    }
}

fn describe_error(error: &Value) -> String {
    if let Some(message) = error.get("message").and_then(Value::as_str) {
        return message.to_owned();
    }
    error.to_string()
}

/// Encode one masked client frame. `fin` is always set; continuation frames are
/// produced by the reader, not the writer.
fn encode_frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(0x80 | (opcode & 0x0F));
    let len = payload.len();
    if len < 126 {
        frame.push(0x80 | len as u8);
    } else if len <= u16::MAX as usize {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    frame.extend_from_slice(&mask);
    frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    frame
}

/// Remove one complete frame from `buffer`, returning `(opcode, fin, payload)`.
/// Server frames must be unmasked; masked frames are rejected.
fn parse_frame(buffer: &mut Vec<u8>) -> Result<Option<(u8, bool, Vec<u8>)>, BackendError> {
    if buffer.len() < 2 {
        return Ok(None);
    }
    let first = buffer[0];
    let second = buffer[1];
    let fin = first & 0x80 != 0;
    let opcode = first & 0x0F;
    let masked = second & 0x80 != 0;
    let short_len = (second & 0x7F) as usize;
    let header_len = match short_len {
        0..=125 => 2,
        126 => 4,
        127 => 10,
        _ => unreachable!(),
    };
    if buffer.len() < header_len {
        return Ok(None);
    }
    let len = match short_len {
        0..=125 => short_len,
        126 => u16::from_be_bytes([buffer[2], buffer[3]]) as usize,
        _ => {
            let mut bytes = [0u8; 8];
            bytes.copy_from_slice(&buffer[2..10]);
            u64::from_be_bytes(bytes) as usize
        }
    };
    if len > MAX_FRAME_BYTES {
        return Err(BackendError::Upstream(
            "DevTools frame exceeded the size limit".to_owned(),
        ));
    }
    if masked {
        return Err(BackendError::Upstream(
            "DevTools sent a masked server frame".to_owned(),
        ));
    }
    if buffer.len() < header_len + len {
        return Ok(None);
    }
    let payload = buffer[header_len..header_len + len].to_vec();
    buffer.drain(..header_len + len);
    Ok(Some((opcode, fin, payload)))
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

pub(super) fn accept_for(key: &str) -> String {
    let mut data = Vec::with_capacity(key.len() + WS_GUID.len());
    data.extend_from_slice(key.as_bytes());
    data.extend_from_slice(WS_GUID.as_bytes());
    base64_encode(&sha1(&data))
}

fn random_bytes(count: usize) -> Vec<u8> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let tick = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut digest = Sha256::new();
    digest.update(count_nanos.to_be_bytes());
    digest.update(std::process::id().to_be_bytes());
    digest.update(tick.to_be_bytes());
    let bytes = digest.finalize();
    bytes.iter().copied().take(count).collect()
}

pub(super) fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((triple >> 18) & 0x3F) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub(super) fn base64_decode(text: &str) -> Result<Vec<u8>, BackendError> {
    fn value_of(byte: u8) -> Option<u8> {
        match byte {
            b'A'..=b'Z' => Some(byte - b'A'),
            b'a'..=b'z' => Some(byte - b'a' + 26),
            b'0'..=b'9' => Some(byte - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = text
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if !bytes.len().is_multiple_of(4) {
        return Err(BackendError::Upstream(
            "invalid base64 data from Chromium".to_owned(),
        ));
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let mut values = [0u8; 4];
        let mut padding = 0usize;
        for (index, byte) in chunk.iter().enumerate() {
            if *byte == b'=' {
                padding += 1;
                values[index] = 0;
            } else {
                values[index] = value_of(*byte).ok_or_else(|| {
                    BackendError::Upstream("invalid base64 data from Chromium".to_owned())
                })?;
            }
        }
        let triple = ((values[0] as u32) << 18)
            | ((values[1] as u32) << 12)
            | ((values[2] as u32) << 6)
            | values[3] as u32;
        out.push((triple >> 16) as u8);
        if padding < 2 {
            out.push((triple >> 8) as u8);
        }
        if padding < 1 {
            out.push(triple as u8);
        }
    }
    Ok(out)
}

pub(super) fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64) * 8;
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());
    for block in message.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (index, word) in h.iter().enumerate() {
        out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncBufReadExt, BufReader};

    use super::*;

    #[test]
    fn base64_round_trips_and_matches_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        for data in [
            &b"hello world"[..],
            &[0u8, 255, 1, 2, 3][..],
            &vec![b'x'; 300][..],
        ] {
            let encoded = base64_encode(data);
            assert_eq!(base64_decode(&encoded).expect("decode"), data);
        }
        assert!(base64_decode("not base64!").is_err());
    }

    #[test]
    fn sha1_matches_rfc_vectors() {
        let hex = |bytes: [u8; 20]| {
            bytes
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        assert_eq!(hex(sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            hex(sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        let long = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(hex(sha1(long)), "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
    }

    #[test]
    fn frames_round_trip_including_length_boundaries() {
        for len in [0usize, 1, 125, 126, 65535, 65536] {
            let payload: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            let masked = encode_frame(0x1, &payload, [1, 2, 3, 4]);
            assert_eq!(masked[0], 0x81);
            assert_eq!(masked[1] & 0x80, 0x80, "client frames are masked");
            // Unmask the client frame into a server frame and parse it back.
            let header_len = match masked[1] & 0x7F {
                126 => 4,
                127 => 10,
                _ => 2,
            };
            let mask = [
                masked[header_len],
                masked[header_len + 1],
                masked[header_len + 2],
                masked[header_len + 3],
            ];
            let body: Vec<u8> = masked[header_len + 4..]
                .iter()
                .enumerate()
                .map(|(i, b)| b ^ mask[i % 4])
                .collect();
            assert_eq!(body, payload);
            let mut server_frame = unmasked_frame(0x1, &payload, true);
            let (opcode, fin, decoded) = parse_frame(&mut server_frame)
                .expect("parse")
                .expect("frame");
            assert_eq!(opcode, 0x1);
            assert!(fin);
            assert_eq!(decoded, payload);
            assert!(server_frame.is_empty());
        }
        let mut incomplete = unmasked_frame(0x1, b"hello", true);
        incomplete.truncate(5);
        assert!(parse_frame(&mut incomplete).expect("none").is_none());
    }

    #[test]
    fn rejects_masked_and_oversized_server_frames() {
        let mut masked = vec![0x81, 0x80 | 1, 0, 0, 0, 0, b'x'];
        assert!(parse_frame(&mut masked).is_err());
        let mut oversized = vec![0x81, 0x80 | 127];
        oversized.extend_from_slice(&((MAX_FRAME_BYTES as u64) + 1).to_be_bytes());
        assert!(parse_frame(&mut oversized).is_err());
    }

    #[test]
    fn accept_matches_the_rfc_example() {
        assert_eq!(
            accept_for("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    fn unmasked_frame(opcode: u8, payload: &[u8], fin: bool) -> Vec<u8> {
        let mut frame = vec![(if fin { 0x80 } else { 0 }) | opcode];
        let len = payload.len();
        if len < 126 {
            frame.push(len as u8);
        } else if len <= u16::MAX as usize {
            frame.push(126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        frame.extend_from_slice(payload);
        frame
    }

    /// A tiny scripted DevTools server: answers the WebSocket handshake, then
    /// writes the given frames. Records any client frames it receives.
    async fn fake_server(
        stream: tokio::io::DuplexStream,
        frames: Vec<Vec<u8>>,
        replies: Arc<Mutex<Vec<Vec<u8>>>>,
    ) {
        let (reader, mut writer) = tokio::io::split(stream);
        let mut reader = BufReader::new(reader);
        let mut head = String::new();
        loop {
            let mut line = String::new();
            let read = reader.read_line(&mut line).await.expect("read line");
            assert!(read > 0, "client closed during handshake");
            head.push_str(&line);
            if line == "\r\n" {
                break;
            }
        }
        let key = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.trim()
                    .eq_ignore_ascii_case("sec-websocket-key")
                    .then(|| value.trim().to_owned())
            })
            .expect("key");
        let response = format!(
            "HTTP/1.1 101 Switching Protocols\r\n             Upgrade: websocket\r\n             Connection: Upgrade\r\n             Sec-WebSocket-Accept: {}\r\n\r\n",
            accept_for(&key)
        );
        writer.write_all(response.as_bytes()).await.expect("write");
        for frame in frames {
            if writer.write_all(&frame).await.is_err() {
                return;
            }
        }
        let _ = writer.flush().await;
        // Read client frames (masked) and hand them back unmasked.
        loop {
            let mut header = [0u8; 2];
            if reader.read_exact(&mut header).await.is_err() {
                return;
            }
            let len = (header[1] & 0x7F) as usize;
            let len = match len {
                126 => {
                    let mut b = [0u8; 2];
                    reader.read_exact(&mut b).await.expect("len");
                    u16::from_be_bytes(b) as usize
                }
                127 => {
                    let mut b = [0u8; 8];
                    reader.read_exact(&mut b).await.expect("len");
                    u64::from_be_bytes(b) as usize
                }
                other => other,
            };
            let mut mask = [0u8; 4];
            reader.read_exact(&mut mask).await.expect("mask");
            let mut payload = vec![0u8; len];
            reader.read_exact(&mut payload).await.expect("payload");
            for (i, byte) in payload.iter_mut().enumerate() {
                *byte ^= mask[i % 4];
            }
            replies.lock().unwrap_or_else(|e| e.into_inner()).push(
                vec![header[0] & 0x0F, payload.len() as u8]
                    .into_iter()
                    .chain(payload)
                    .collect(),
            );
            if header[0] & 0x0F == 0x9 {
                let pong = unmasked_frame(0xA, b"", true);
                let _ = writer.write_all(&pong).await;
            }
            if header[0] & 0x0F == 0x8 {
                return;
            }
        }
    }

    #[tokio::test]
    async fn send_matches_responses_and_collects_events() {
        let event = json!({ "method": "Runtime.consoleAPICalled", "params": { "x": 1 } });
        let response = json!({ "id": 1, "result": { "targetId": "t1" } });
        let ping = unmasked_frame(0x9, b"hi", true);
        let frames = vec![
            unmasked_frame(0x1, event.to_string().as_bytes(), true),
            ping,
            unmasked_frame(0x1, response.to_string().as_bytes(), true),
        ];
        let (client, server) = tokio::io::duplex(4096);
        let replies = Arc::new(Mutex::new(Vec::new()));
        let server_task = {
            let replies = Arc::clone(&replies);
            tokio::spawn(fake_server(server, frames, replies))
        };
        let (read_half, write_half) = tokio::io::split(client);
        let mut session = CdpSession::connect(
            BufReader::new(read_half),
            write_half,
            "127.0.0.1:9222",
            "/devtools/browser/test",
            Instant::now() + Duration::from_secs(5),
        )
        .await
        .expect("handshake");
        let result = session
            .send(
                "Target.createTarget",
                json!({ "url": "about:blank" }),
                None,
                Instant::now() + Duration::from_secs(5),
            )
            .await
            .expect("send");
        assert_eq!(result["targetId"], "t1");
        assert_eq!(session.events.len(), 1);
        assert_eq!(session.events[0]["method"], "Runtime.consoleAPICalled");
        // The client answered the ping with a masked pong (give the server
        // task a moment to read it off the socket).
        let mut pongs = 0usize;
        for _ in 0..100 {
            pongs = replies
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .filter(|frame| frame.first().copied() == Some(0xA))
                .count();
            if pongs == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(pongs, 1);
        server_task.abort();
    }

    #[tokio::test]
    async fn send_surfaces_protocol_errors_and_rejects_bad_handshakes() {
        let error = json!({ "id": 1, "error": { "code": -32000, "message": "No target" } });
        let (client, server) = tokio::io::duplex(4096);
        let replies = Arc::new(Mutex::new(Vec::new()));
        let frames = vec![unmasked_frame(0x1, error.to_string().as_bytes(), true)];
        let server_task = tokio::spawn(fake_server(server, frames, Arc::clone(&replies)));
        let (read_half, write_half) = tokio::io::split(client);
        let mut session = CdpSession::connect(
            BufReader::new(read_half),
            write_half,
            "127.0.0.1:9222",
            "/devtools/page/x",
            Instant::now() + Duration::from_secs(5),
        )
        .await
        .expect("handshake");
        let error = session
            .send(
                "Runtime.evaluate",
                json!({}),
                None,
                Instant::now() + Duration::from_secs(5),
            )
            .await
            .expect_err("protocol error");
        assert!(error.to_string().contains("No target"), "{error}");
        server_task.abort();

        // A non-101 response fails the handshake.
        let (client, mut server) = tokio::io::duplex(4096);
        let server_task = tokio::spawn(async move {
            let mut buf = [0u8; 512];
            let _ = server.read(&mut buf).await;
            let _ = server.write_all(b"HTTP/1.1 404 Not Found\r\n\r\n").await;
            future_io_hold(server).await;
        });
        let (read_half, write_half) = tokio::io::split(client);
        let error = CdpSession::connect(
            BufReader::new(read_half),
            write_half,
            "127.0.0.1:9222",
            "/devtools/page/x",
            Instant::now() + Duration::from_secs(5),
        )
        .await
        .err()
        .expect("handshake must fail");
        assert!(error.to_string().contains("404"), "{error}");
        server_task.abort();
    }

    #[tokio::test]
    async fn fragmented_messages_and_close_frames_are_handled() {
        let message = json!({ "id": 1, "result": { "ok": true } }).to_string();
        let (first, second) = message.split_at(7);
        let frames = vec![
            unmasked_frame(0x1, first.as_bytes(), false),
            unmasked_frame(0x0, second.as_bytes(), true),
        ];
        let (client, server) = tokio::io::duplex(4096);
        let replies = Arc::new(Mutex::new(Vec::new()));
        let server_task = tokio::spawn(fake_server(server, frames, Arc::clone(&replies)));
        let (read_half, write_half) = tokio::io::split(client);
        let mut session = CdpSession::connect(
            BufReader::new(read_half),
            write_half,
            "127.0.0.1:9222",
            "/devtools/page/x",
            Instant::now() + Duration::from_secs(5),
        )
        .await
        .expect("handshake");
        let result = session
            .send(
                "Page.enable",
                json!({}),
                None,
                Instant::now() + Duration::from_secs(5),
            )
            .await
            .expect("fragmented response");
        assert_eq!(result["ok"], true);
        server_task.abort();

        let (client, server) = tokio::io::duplex(4096);
        let replies = Arc::new(Mutex::new(Vec::new()));
        let frames = vec![unmasked_frame(0x8, &[], true)];
        let server_task = tokio::spawn(fake_server(server, frames, Arc::clone(&replies)));
        let (read_half, write_half) = tokio::io::split(client);
        let mut session = CdpSession::connect(
            BufReader::new(read_half),
            write_half,
            "127.0.0.1:9222",
            "/devtools/page/x",
            Instant::now() + Duration::from_secs(5),
        )
        .await
        .expect("handshake");
        let error = session
            .send(
                "Page.enable",
                json!({}),
                None,
                Instant::now() + Duration::from_secs(5),
            )
            .await
            .expect_err("closed");
        assert!(error.to_string().contains("closed"), "{error}");
        server_task.abort();
    }

    async fn future_io_hold(stream: tokio::io::DuplexStream) {
        let _stream = stream;
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

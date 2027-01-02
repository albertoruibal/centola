use std::collections::HashMap;
use std::io;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug)]
pub(crate) struct Request {
    pub method: String,
    pub path: String,
    pub query: Option<String>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
    keep_alive: bool,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    /// Whether the connection should stay open for the next request.
    pub fn wants_keep_alive(&self) -> bool {
        self.keep_alive
    }

    pub fn query_param(&self, name: &str) -> Option<String> {
        let query = self.query.as_deref()?;
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            if percent_decode(key) == name {
                return Some(percent_decode(value));
            }
        }
        None
    }

    pub fn cookie(&self, name: &str) -> Option<String> {
        let cookies = self.header("cookie")?;
        for cookie in cookies.split(';') {
            let Some((key, value)) = cookie.trim().split_once('=') else {
                continue;
            };
            if key.trim() == name {
                return Some(value.trim().to_owned());
            }
        }
        None
    }
}

#[derive(Debug)]
pub(crate) struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    pub set_cookie: Option<String>,
}

impl Response {
    pub fn html(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            content_type: "text/html; charset=utf-8",
            body: body.into().into_bytes(),
            set_cookie: None,
        }
    }

    pub fn css(body: &'static str) -> Self {
        Self::css_owned(body.to_owned())
    }

    pub fn css_owned(body: String) -> Self {
        Self {
            status: 200,
            content_type: "text/css; charset=utf-8",
            body: body.into_bytes(),
            set_cookie: None,
        }
    }

    pub fn js(body: &'static str) -> Self {
        Self {
            status: 200,
            content_type: "text/javascript; charset=utf-8",
            body: body.as_bytes().to_vec(),
            set_cookie: None,
        }
    }

    /// Web app manifest, so an installed instance launches in full screen on
    /// mobile phones.
    pub fn manifest(body: &'static str) -> Self {
        Self {
            status: 200,
            content_type: "application/manifest+json; charset=utf-8",
            body: body.as_bytes().to_vec(),
            set_cookie: None,
        }
    }

    pub fn svg(body: &'static str) -> Self {
        Self {
            status: 200,
            content_type: "image/svg+xml; charset=utf-8",
            body: body.as_bytes().to_vec(),
            set_cookie: None,
        }
    }

    pub fn json<T: serde::Serialize>(status: u16, value: &T) -> Self {
        let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
        Self {
            status,
            content_type: "application/json; charset=utf-8",
            body,
            set_cookie: None,
        }
    }

    pub fn error(status: u16, message: impl Into<String>) -> Self {
        #[derive(serde::Serialize)]
        struct ErrorBody {
            error: String,
        }
        Self::json(
            status,
            &ErrorBody {
                error: message.into(),
            },
        )
    }

    pub fn empty(status: u16) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8",
            body: Vec::new(),
            set_cookie: None,
        }
    }

    pub fn with_cookie(mut self, cookie: String) -> Self {
        self.set_cookie = Some(cookie);
        self
    }
}

#[derive(Debug)]
pub(crate) enum HttpError {
    BadRequest(&'static str),
    TooLarge,
    Io(io::Error),
}

impl From<io::Error> for HttpError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn find_header_end(bytes: &[u8]) -> Option<usize> {
    bytes.windows(4).position(|window| window == b"\r\n\r\n")
}

/// Read one HTTP request from `stream`. Bytes that follow this request are kept
/// in `pending` so a connection reused for the next request does not lose them.
pub(crate) async fn read_request<S>(
    stream: &mut S,
    pending: &mut Vec<u8>,
) -> Result<Option<Request>, HttpError>
where
    S: AsyncRead + Unpin,
{
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(position) = find_header_end(pending) {
            break position;
        }
        if pending.len() > MAX_HEADER_BYTES {
            return Err(HttpError::TooLarge);
        }
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            if pending.is_empty() {
                return Ok(None);
            }
            return Err(HttpError::BadRequest("incomplete request"));
        }
        pending.extend_from_slice(&chunk[..read]);
    };
    if header_end > MAX_HEADER_BYTES {
        return Err(HttpError::TooLarge);
    }

    let head = std::str::from_utf8(&pending[..header_end])
        .map_err(|_| HttpError::BadRequest("non-UTF-8 request headers"))?;
    let mut lines = head.split("\r\n");
    let request_line = lines
        .next()
        .ok_or(HttpError::BadRequest("missing request line"))?;
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or(HttpError::BadRequest("missing method"))?
        .to_owned();
    let target = parts
        .next()
        .ok_or(HttpError::BadRequest("missing target"))?;
    let version = parts
        .next()
        .ok_or(HttpError::BadRequest("missing HTTP version"))?;
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path.to_owned(), Some(query.to_owned())),
        None => (target.to_owned(), None),
    };
    if !path.starts_with('/') {
        return Err(HttpError::BadRequest("invalid request target"));
    }

    let mut headers = HashMap::new();
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return Err(HttpError::BadRequest("malformed header"));
        };
        headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
    }

    let content_length = match headers.get("content-length") {
        Some(value) => value
            .parse::<usize>()
            .map_err(|_| HttpError::BadRequest("invalid Content-Length"))?,
        None => 0,
    };
    if content_length > MAX_BODY_BYTES {
        return Err(HttpError::TooLarge);
    }

    // HTTP/1.1 keeps the connection open unless the client asks to close it;
    // HTTP/1.0 only keeps it open when it asks to.
    let connection = headers.get("connection").cloned().unwrap_or_default();
    let has_connection_token = |token: &str| {
        connection
            .split(',')
            .any(|part| part.trim().eq_ignore_ascii_case(token))
    };
    let keep_alive = if version.eq_ignore_ascii_case("HTTP/1.0") {
        has_connection_token("keep-alive")
    } else {
        !has_connection_token("close")
    };

    let body_start = header_end + 4;
    let buffered = (pending.len() - body_start).min(content_length);
    let mut body = pending[body_start..body_start + buffered].to_vec();
    pending.drain(..body_start + buffered);
    while body.len() < content_length {
        let remaining = (content_length - body.len()).min(chunk.len());
        let read = stream.read(&mut chunk[..remaining]).await?;
        if read == 0 {
            return Err(HttpError::BadRequest("incomplete request body"));
        }
        body.extend_from_slice(&chunk[..read]);
    }

    Ok(Some(Request {
        method,
        path,
        query,
        headers,
        body,
        keep_alive,
    }))
}

fn status_text(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

pub(crate) async fn write_response<S>(
    stream: &mut S,
    response: Response,
    keep_alive: bool,
) -> io::Result<()>
where
    S: AsyncWrite + Unpin,
{
    let connection = if keep_alive { "keep-alive" } else { "close" };
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' data:; base-uri 'none'; frame-ancestors 'none'\r\n",
        response.status,
        status_text(response.status),
        response.content_type,
        response.body.len(),
        connection
    );
    if let Some(cookie) = response.set_cookie {
        head.push_str("Set-Cookie: ");
        head.push_str(&cookie);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&response.body).await?;
    stream.flush().await
}

pub(crate) fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = hex_value(bytes[index + 1]);
            let low = hex_value(bytes[index + 2]);
            if let (Some(high), Some(low)) = (high, low) {
                output.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        output.push(if bytes[index] == b'+' {
            b' '
        } else {
            bytes[index]
        });
        index += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decoding_handles_escaped_values() {
        assert_eq!(percent_decode("agent-1%2F2"), "agent-1/2");
        assert_eq!(percent_decode("a+b"), "a b");
        assert_eq!(percent_decode("%zz"), "%zz");
    }

    #[tokio::test]
    async fn keep_alive_defaults_follow_the_http_version() {
        let cases = [
            ("GET / HTTP/1.1\r\nHost: localhost\r\n\r\n", true),
            (
                "GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                false,
            ),
            (
                "GET / HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive\r\n\r\n",
                true,
            ),
            ("GET / HTTP/1.0\r\nHost: localhost\r\n\r\n", false),
            (
                "GET / HTTP/1.0\r\nHost: localhost\r\nConnection: keep-alive\r\n\r\n",
                true,
            ),
        ];
        for (raw, expected) in cases {
            let mut pending = Vec::new();
            let mut stream = raw.as_bytes();
            let request = read_request(&mut stream, &mut pending)
                .await
                .expect("read")
                .expect("request");
            assert_eq!(request.wants_keep_alive(), expected, "{raw}");
        }
    }

    #[tokio::test]
    async fn a_following_request_on_the_same_connection_is_kept() {
        let mut pending = Vec::new();
        let mut stream = &b"GET /a HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\n\r\nhiGET /b HTTP/1.1\r\nHost: localhost\r\n\r\n"[..];
        let first = read_request(&mut stream, &mut pending)
            .await
            .expect("read")
            .expect("first request");
        assert_eq!(first.path, "/a");
        assert_eq!(first.body, b"hi");
        let second = read_request(&mut stream, &mut pending)
            .await
            .expect("read")
            .expect("second request");
        assert_eq!(second.path, "/b");
    }
}

use std::sync::OnceLock;
use std::time::Duration;

use crate::error::BackendError;

pub(crate) const USER_AGENT: &str = concat!("centola/", env!("CARGO_PKG_VERSION"));

const FORGE_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
#[cfg(not(test))]
const AI_REQUEST_TIMEOUT: Duration = Duration::from_secs(60 * 60);
#[cfg(test)]
const AI_REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

#[cfg(test)]
fn ai_request_timeout() -> Duration {
    std::env::var("CENTOLA_AI_REQUEST_TIMEOUT_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or(AI_REQUEST_TIMEOUT)
}

#[cfg(not(test))]
fn ai_request_timeout() -> Duration {
    AI_REQUEST_TIMEOUT
}

fn redirect_policy(follow_redirects: bool) -> reqwest::redirect::Policy {
    if follow_redirects {
        reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.error("too many redirects");
            }
            let origin = attempt.previous().first().unwrap_or_else(|| attempt.url());
            let same_origin = origin.scheme() == attempt.url().scheme()
                && origin.host_str() == attempt.url().host_str()
                && origin.port_or_known_default() == attempt.url().port_or_known_default();
            if same_origin {
                attempt.follow()
            } else {
                attempt.stop()
            }
        })
    } else {
        reqwest::redirect::Policy::none()
    }
}

fn build(timeout: Duration, follow_redirects: bool) -> Result<reqwest::Client, BackendError> {
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .redirect(redirect_policy(follow_redirects))
        .timeout(timeout)
        .build()?)
}

/// Streaming completions may legitimately run for longer than one request
/// timeout while still making progress. Bound connection setup and each read
/// instead of the total request duration; callers keep their own total
/// deadline for non-streaming requests and per-chunk idle deadline for streams.
fn build_ai_client(timeout: Duration) -> Result<reqwest::Client, BackendError> {
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .redirect(redirect_policy(true))
        .connect_timeout(timeout)
        .read_timeout(timeout)
        .build()?)
}

/// Shared forge client. Never follows redirects so credentialed headers such as
/// GitLab's `PRIVATE-TOKEN` cannot leak to another origin.
pub(crate) fn forge_client() -> Result<reqwest::Client, BackendError> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = build(FORGE_REQUEST_TIMEOUT, false)?;
    Ok(CLIENT.get_or_init(|| client).clone())
}

/// Shared AI client with a longer timeout for completions. Streaming bodies
/// are bounded by idle reads rather than a total request timeout.
pub(crate) fn ai_client() -> Result<reqwest::Client, BackendError> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = build_ai_client(ai_request_timeout())?;
    Ok(CLIENT.get_or_init(|| client).clone())
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    fn header_value(request: &str, name: &str) -> Option<String> {
        request.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name)
                .then(|| value.trim().to_owned())
        })
    }

    #[tokio::test]
    async fn forge_client_sends_a_user_agent() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buffer = vec![0u8; 4096];
            let read = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .await
                .ok();
            header_value(&request, "user-agent")
        });

        let response = forge_client()
            .expect("client")
            .get(format!("http://{address}/"))
            .send()
            .await
            .expect("request");
        assert_eq!(response.status().as_u16(), 200);
        let user_agent = server.await.expect("server").expect("user agent");
        assert!(!user_agent.is_empty());
        assert!(user_agent.starts_with("centola/"));
    }

    #[tokio::test]
    async fn forge_client_does_not_follow_redirects() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buffer = vec![0u8; 4096];
            let _ = socket.read(&mut buffer).await.unwrap_or(0);
            socket
                .write_all(
                    b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/steal\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .ok();
        });

        let response = forge_client()
            .expect("client")
            .get(format!("http://{address}/"))
            .header("PRIVATE-TOKEN", "secret")
            .send()
            .await
            .expect("request");
        assert_eq!(response.status().as_u16(), 302);
        server.await.expect("server");
    }
}

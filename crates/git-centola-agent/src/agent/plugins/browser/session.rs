use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::BufReader;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::agent::sandbox::ExecRelay;

use super::cdp::{CdpSession, base64_decode};
use super::chromium;
use crate::agent::sandbox::Sandbox;
use crate::error::BackendError;

const DEFAULT_BUDGET_MS: u64 = 15_000;
const MIN_BUDGET_MS: u64 = 1_000;
const MAX_BUDGET_MS: u64 = 120_000;
const MAX_KEYS: usize = 50;
const MAX_DOM_CHARS: usize = 100_000;
const MAX_SCREENSHOT_BYTES: usize = 8 * 1024 * 1024;
const LOAD_WAIT_MS: u64 = 15_000;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct BrowserArgs {
    pub url: String,
    pub wait_ms: Option<u64>,
    pub wait_selector: Option<String>,
    pub budget_ms: u64,
    pub screenshot: bool,
    pub keys: Vec<String>,
    pub eval: Option<String>,
}

impl BrowserArgs {
    pub(super) fn parse(args: &Value) -> Result<Self, BackendError> {
        let url = args
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .ok_or_else(|| BackendError::InvalidInput("missing url".to_owned()))?;
        let allowed = url == "about:blank"
            || url.split_once("://").is_some_and(|(scheme, rest)| {
                matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") && !rest.is_empty()
            });
        if !allowed {
            return Err(BackendError::InvalidInput(
                "url must be an http(s) URL or about:blank".to_owned(),
            ));
        }
        let mut wait_ms = None;
        let mut wait_selector = None;
        match args.get("waitFor") {
            None | Some(Value::Null) => {}
            Some(Value::String(selector)) => {
                let selector = selector.trim();
                if selector.is_empty() {
                    return Err(BackendError::InvalidInput(
                        "waitFor selector must not be empty".to_owned(),
                    ));
                }
                wait_selector = Some(selector.to_owned());
            }
            Some(value) => {
                let ms = value.as_u64().ok_or_else(|| {
                    BackendError::InvalidInput(
                        "waitFor must be a CSS selector or milliseconds".to_owned(),
                    )
                })?;
                wait_ms = Some(ms.min(MAX_BUDGET_MS));
            }
        }
        let budget_ms = match args.get("budgetMs") {
            None | Some(Value::Null) => DEFAULT_BUDGET_MS,
            Some(value) => value
                .as_u64()
                .ok_or_else(|| {
                    BackendError::InvalidInput("budgetMs must be a positive integer".to_owned())
                })?
                .clamp(MIN_BUDGET_MS, MAX_BUDGET_MS),
        };
        let screenshot = match args.get("screenshot") {
            None | Some(Value::Null) => false,
            Some(value) => value.as_bool().ok_or_else(|| {
                BackendError::InvalidInput("screenshot must be a boolean".to_owned())
            })?,
        };
        let mut keys = Vec::new();
        match args.get("keys") {
            None | Some(Value::Null) => {}
            Some(Value::Array(values)) => {
                if values.len() > MAX_KEYS {
                    return Err(BackendError::InvalidInput(format!(
                        "keys may contain at most {MAX_KEYS} entries"
                    )));
                }
                for value in values {
                    let key = value.as_str().map(str::trim).filter(|key| !key.is_empty());
                    let key = key.ok_or_else(|| {
                        BackendError::InvalidInput("keys must contain non-empty strings".to_owned())
                    })?;
                    keys.push(key.to_owned());
                }
            }
            Some(_) => {
                return Err(BackendError::InvalidInput(
                    "keys must be an array of strings".to_owned(),
                ));
            }
        }
        let eval = match args.get("eval") {
            None | Some(Value::Null) => None,
            Some(Value::String(expression)) => {
                let expression = expression.trim();
                (!expression.is_empty()).then(|| expression.to_owned())
            }
            Some(_) => {
                return Err(BackendError::InvalidInput(
                    "eval must be a JavaScript expression string".to_owned(),
                ));
            }
        };
        Ok(Self {
            url: url.to_owned(),
            wait_ms,
            wait_selector,
            budget_ms,
            screenshot,
            keys,
            eval,
        })
    }
}

pub(super) async fn run(
    sandbox: &Sandbox,
    args: &BrowserArgs,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let deadline = Instant::now() + Duration::from_millis(args.budget_ms);
    let port = chromium::ensure(sandbox, deadline, cancel).await?;
    let browser_path = browser_ws_path(sandbox, port, deadline, cancel).await?;
    run_session(sandbox, port, &browser_path, args, deadline, cancel).await
}

/// Resolve the browser-level DevTools WebSocket path from `/json/version`.
async fn browser_ws_path(
    sandbox: &Sandbox,
    port: u16,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let response = chromium::http_get(sandbox, port, "/json/version", deadline, cancel).await?;
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body)
        .unwrap_or("");
    let json: Value = serde_json::from_str(body).map_err(|_| {
        BackendError::Upstream("Chromium /json/version returned invalid JSON".to_owned())
    })?;
    let url = json
        .get("webSocketDebuggerUrl")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            BackendError::Upstream("Chromium did not expose a browser WebSocket URL".to_owned())
        })?;
    let path = url
        .split_once("://")
        .and_then(|(_, rest)| rest.find('/').map(|index| &rest[index..]))
        .ok_or_else(|| {
            BackendError::Upstream("Chromium returned an invalid browser WebSocket URL".to_owned())
        })?;
    Ok(path.to_owned())
}

async fn run_session(
    sandbox: &Sandbox,
    port: u16,
    browser_path: &str,
    args: &BrowserArgs,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let mut relay = sandbox.spawn_relay(port)?;
    let (read_half, write_half) = tokio::io::split(&mut relay);
    let mut session = CdpSession::connect(
        BufReader::new(read_half),
        write_half,
        "127.0.0.1",
        browser_path,
        deadline,
    )
    .await?;

    let target = session
        .send(
            "Target.createTarget",
            json!({ "url": "about:blank" }),
            None,
            deadline,
        )
        .await?;
    let target_id = target
        .get("targetId")
        .and_then(Value::as_str)
        .ok_or_else(|| BackendError::Upstream("Chromium returned no target id".to_owned()))?
        .to_owned();
    let result = session_flow(&mut session, &target_id, args, deadline, cancel).await;
    // Close only this call's tab so the session's browser window stays open.
    let _ = session
        .send(
            "Target.closeTarget",
            json!({ "targetId": target_id }),
            None,
            Instant::now() + Duration::from_secs(2),
        )
        .await;
    result
}

type BrowserSession<'a> = CdpSession<
    BufReader<tokio::io::ReadHalf<&'a mut ExecRelay>>,
    tokio::io::WriteHalf<&'a mut ExecRelay>,
>;

async fn session_flow(
    session: &mut BrowserSession<'_>,
    target_id: &str,
    args: &BrowserArgs,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let attached = session
        .send(
            "Target.attachToTarget",
            json!({ "targetId": target_id, "flatten": true }),
            None,
            deadline,
        )
        .await?;
    let session_id = attached
        .get("sessionId")
        .and_then(Value::as_str)
        .ok_or_else(|| BackendError::Upstream("Chromium returned no session id".to_owned()))?
        .to_owned();
    let sid = Some(session_id.as_str());
    for method in ["Page.enable", "Runtime.enable", "Network.enable"] {
        session.send(method, json!({}), sid, deadline).await?;
    }
    session
        .send("Page.navigate", json!({ "url": args.url }), sid, deadline)
        .await?;
    wait_for_load(session, &session_id, deadline, cancel).await?;

    if let Some(selector) = &args.wait_selector {
        wait_for_selector(session, selector, sid, deadline, cancel).await?;
    }
    if let Some(ms) = args.wait_ms {
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .clamp(1, u128::from(u64::MAX)) as u64;
        let sleep = ms.min(remaining.saturating_sub(100));
        if sleep > 0 {
            tokio::select! {
                () = cancel.cancelled() => return Err(BackendError::Cancelled),
                () = tokio::time::sleep(Duration::from_millis(sleep)) => {}
            }
        }
    }
    for key in &args.keys {
        send_key(session, key, sid, deadline).await?;
    }
    let eval_result = match &args.eval {
        Some(expression) => Some(evaluate(session, expression, sid, deadline).await?),
        None => None,
    };
    let screenshot_path = if args.screenshot {
        Some(capture_screenshot(session, sid, deadline).await?)
    } else {
        None
    };
    // Give late console/network events a brief chance to arrive.
    session.pump(Duration::from_millis(150), deadline).await;
    let dom_snapshot = evaluate(
        session,
        "document.documentElement ? document.documentElement.outerHTML : ''",
        sid,
        deadline,
    )
    .await?;
    let dom_snapshot = match dom_snapshot {
        Value::String(html) => truncate_dom(&html),
        other => other.to_string(),
    };
    let final_url = evaluate(session, "location.href", sid, deadline)
        .await
        .ok()
        .and_then(|value| value.as_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| args.url.clone());
    let collected = collect_events(&session.events, &session_id);

    let mut output = json!({
        "consoleErrors": collected.console_errors,
        "pageErrors": collected.page_errors,
        "failedRequests": collected.failed_requests,
        "finalUrl": final_url,
        "screenshotPath": screenshot_path,
        "domSnapshot": dom_snapshot,
    });
    if let Some(value) = eval_result {
        output["evalResult"] = value;
    }
    serde_json::to_string_pretty(&output).map_err(BackendError::from)
}

async fn wait_for_load(
    session: &mut BrowserSession<'_>,
    session_id: &str,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let load_deadline = deadline.min(Instant::now() + Duration::from_millis(LOAD_WAIT_MS));
    loop {
        if session.events.iter().any(|event| {
            event.get("method").and_then(Value::as_str) == Some("Page.loadEventFired")
                && event.get("sessionId").and_then(Value::as_str) == Some(session_id)
        }) {
            return Ok(());
        }
        if Instant::now() >= load_deadline {
            return Ok(());
        }
        if cancel.is_cancelled() {
            return Err(BackendError::Cancelled);
        }
        session
            .pump(Duration::from_millis(100), load_deadline)
            .await;
    }
}

async fn wait_for_selector(
    session: &mut BrowserSession<'_>,
    selector: &str,
    session_id: Option<&str>,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let expression = format!(
        "!!document.querySelector({})",
        serde_json::to_string(selector)?
    );
    loop {
        let value = evaluate(session, &expression, session_id, deadline).await?;
        if value.as_bool() == Some(true) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(BackendError::Upstream(format!(
                "waitFor selector {selector:?} did not appear before the budget ran out"
            )));
        }
        tokio::select! {
            () = cancel.cancelled() => return Err(BackendError::Cancelled),
            () = tokio::time::sleep(Duration::from_millis(100)) => {}
        }
    }
}

async fn evaluate(
    session: &mut BrowserSession<'_>,
    expression: &str,
    session_id: Option<&str>,
    deadline: Instant,
) -> Result<Value, BackendError> {
    let response = session
        .send(
            "Runtime.evaluate",
            json!({ "expression": expression, "awaitPromise": true, "returnByValue": true }),
            session_id,
            deadline,
        )
        .await?;
    if let Some(exception) = response.get("exceptionDetails") {
        let text = exception
            .get("exception")
            .and_then(|value| value.get("description"))
            .and_then(Value::as_str)
            .or_else(|| exception.get("text").and_then(Value::as_str))
            .unwrap_or("JavaScript evaluation failed");
        return Err(BackendError::Upstream(format!(
            "browser_run eval failed: {text}"
        )));
    }
    Ok(response
        .get("result")
        .and_then(|value| value.get("value"))
        .cloned()
        .unwrap_or(Value::Null))
}

const MODIFIER_ALT: u8 = 1;
const MODIFIER_CTRL: u8 = 2;
const MODIFIER_META: u8 = 4;
const MODIFIER_SHIFT: u8 = 8;

/// One key press: single characters are typed as text, named keys (and
/// modifier combos like `Control+A`) are dispatched as key events.
async fn send_key(
    session: &mut BrowserSession<'_>,
    key: &str,
    session_id: Option<&str>,
    deadline: Instant,
) -> Result<(), BackendError> {
    if key.chars().count() == 1 && !key.starts_with(['+']) {
        session
            .send(
                "Input.insertText",
                json!({ "text": key }),
                session_id,
                deadline,
            )
            .await?;
        return Ok(());
    }
    let (modifiers, base) = parse_key_combo(key)?;
    let (key, code, key_code, text) = key_definition(base)
        .ok_or_else(|| BackendError::InvalidInput(format!("unsupported key {key:?}")))?;
    for kind in ["rawKeyDown", "keyUp"] {
        let mut params = json!({
            "type": kind,
            "key": key,
            "code": code,
            "windowsVirtualKeyCode": key_code,
            "nativeVirtualKeyCode": key_code,
            "modifiers": modifiers,
        });
        if kind == "rawKeyDown"
            && let Some(text) = text
            && modifiers == 0
        {
            params["text"] = json!(text);
        }
        session
            .send("Input.dispatchKeyEvent", params, session_id, deadline)
            .await?;
    }
    Ok(())
}

fn parse_key_combo(key: &str) -> Result<(u8, &str), BackendError> {
    if key == "+" {
        return Ok((0, "+"));
    }
    let mut modifiers = 0u8;
    let mut base = key;
    while let Some((prefix, rest)) = base.split_once('+') {
        let modifier = match prefix.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => MODIFIER_CTRL,
            "shift" => MODIFIER_SHIFT,
            "alt" | "option" => MODIFIER_ALT,
            "meta" | "cmd" | "command" | "super" => MODIFIER_META,
            _ => break,
        };
        modifiers |= modifier;
        base = rest;
    }
    if base.is_empty() {
        return Err(BackendError::InvalidInput(format!(
            "invalid key combination {key:?}"
        )));
    }
    Ok((modifiers, base))
}

fn key_definition(key: &str) -> Option<(&'static str, &'static str, i32, Option<&'static str>)> {
    let upper = key.to_ascii_uppercase();
    let named = match upper.as_str() {
        "ENTER" => ("Enter", "Enter", 13, Some("\r")),
        "TAB" => ("Tab", "Tab", 9, None),
        "ESCAPE" | "ESC" => ("Escape", "Escape", 27, None),
        "BACKSPACE" => ("Backspace", "Backspace", 8, None),
        "DELETE" => ("Delete", "Delete", 46, None),
        "ARROWUP" | "UP" => ("ArrowUp", "ArrowUp", 38, None),
        "ARROWDOWN" | "DOWN" => ("ArrowDown", "ArrowDown", 40, None),
        "ARROWLEFT" | "LEFT" => ("ArrowLeft", "ArrowLeft", 37, None),
        "ARROWRIGHT" | "RIGHT" => ("ArrowRight", "ArrowRight", 39, None),
        "HOME" => ("Home", "Home", 36, None),
        "END" => ("End", "End", 35, None),
        "PAGEUP" => ("PageUp", "PageUp", 33, None),
        "PAGEDOWN" => ("PageDown", "PageDown", 34, None),
        "SPACE" => (" ", "Space", 32, Some(" ")),
        _ => return letter_definition(key),
    };
    Some(named)
}

fn letter_definition(key: &str) -> Option<(&'static str, &'static str, i32, Option<&'static str>)> {
    let mut chars = key.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let upper = ch.to_ascii_uppercase();
    if upper.is_ascii_uppercase() {
        let code: &'static str = match upper {
            'A' => "KeyA",
            'B' => "KeyB",
            'C' => "KeyC",
            'D' => "KeyD",
            'E' => "KeyE",
            'F' => "KeyF",
            'G' => "KeyG",
            'H' => "KeyH",
            'I' => "KeyI",
            'J' => "KeyJ",
            'K' => "KeyK",
            'L' => "KeyL",
            'M' => "KeyM",
            'N' => "KeyN",
            'O' => "KeyO",
            'P' => "KeyP",
            'Q' => "KeyQ",
            'R' => "KeyR",
            'S' => "KeyS",
            'T' => "KeyT",
            'U' => "KeyU",
            'V' => "KeyV",
            'W' => "KeyW",
            'X' => "KeyX",
            'Y' => "KeyY",
            'Z' => "KeyZ",
            _ => return None,
        };
        let key: &'static str = match upper {
            'A' => "a",
            'B' => "b",
            'C' => "c",
            'D' => "d",
            'E' => "e",
            'F' => "f",
            'G' => "g",
            'H' => "h",
            'I' => "i",
            'J' => "j",
            'K' => "k",
            'L' => "l",
            'M' => "m",
            'N' => "n",
            'O' => "o",
            'P' => "p",
            'Q' => "q",
            'R' => "r",
            'S' => "s",
            'T' => "t",
            'U' => "u",
            'V' => "v",
            'W' => "w",
            'X' => "x",
            'Y' => "y",
            'Z' => "z",
            _ => return None,
        };
        return Some((key, code, upper as i32, None));
    }
    if ch.is_ascii_digit() {
        let code: &'static str = match ch {
            '0' => "Digit0",
            '1' => "Digit1",
            '2' => "Digit2",
            '3' => "Digit3",
            '4' => "Digit4",
            '5' => "Digit5",
            '6' => "Digit6",
            '7' => "Digit7",
            '8' => "Digit8",
            _ => "Digit9",
        };
        let key: &'static str = match ch {
            '0' => "0",
            '1' => "1",
            '2' => "2",
            '3' => "3",
            '4' => "4",
            '5' => "5",
            '6' => "6",
            '7' => "7",
            '8' => "8",
            _ => "9",
        };
        return Some((key, code, ch as i32, None));
    }
    None
}

async fn capture_screenshot(
    session: &mut BrowserSession<'_>,
    session_id: Option<&str>,
    deadline: Instant,
) -> Result<String, BackendError> {
    let response = session
        .send(
            "Page.captureScreenshot",
            json!({ "format": "png" }),
            session_id,
            deadline,
        )
        .await?;
    let data = response
        .get("data")
        .and_then(Value::as_str)
        .ok_or_else(|| BackendError::Upstream("Chromium returned no screenshot".to_owned()))?;
    let bytes = base64_decode(data)?;
    if bytes.len() > MAX_SCREENSHOT_BYTES {
        return Err(BackendError::Upstream(format!(
            "screenshot is {} bytes, larger than the {MAX_SCREENSHOT_BYTES} byte limit",
            bytes.len()
        )));
    }
    let path = std::env::temp_dir().join(format!(
        "centola-browser-{}-{:x}.png",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    std::fs::write(&path, bytes)?;
    Ok(path.display().to_string())
}

fn truncate_dom(html: &str) -> String {
    let count = html.chars().count();
    if count <= MAX_DOM_CHARS {
        return html.to_owned();
    }
    let head_len = MAX_DOM_CHARS * 6 / 10;
    let tail_len = MAX_DOM_CHARS - head_len;
    let head: String = html.chars().take(head_len).collect();
    let tail: String = html.chars().skip(count - tail_len).collect();
    format!(
        "{head}\n… [truncated {} chars] …\n{tail}",
        count - MAX_DOM_CHARS
    )
}

#[derive(Debug, Default, PartialEq)]
struct CollectedEvents {
    console_errors: Vec<String>,
    page_errors: Vec<String>,
    failed_requests: Vec<Value>,
}

fn collect_events(events: &[Value], session_id: &str) -> CollectedEvents {
    let mut collected = CollectedEvents::default();
    let mut requests: std::collections::HashMap<String, (String, String)> =
        std::collections::HashMap::new();
    for event in events {
        if event.get("sessionId").and_then(Value::as_str) != Some(session_id) {
            continue;
        }
        let method = event.get("method").and_then(Value::as_str).unwrap_or("");
        let params = event.get("params").cloned().unwrap_or(Value::Null);
        match method {
            "Runtime.consoleAPICalled" => {
                let kind = params.get("type").and_then(Value::as_str).unwrap_or("");
                if kind == "error" {
                    let args = params
                        .get("args")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let parts: Vec<String> = args
                        .iter()
                        .map(console_arg_text)
                        .filter(|text| !text.is_empty())
                        .collect();
                    let text = if parts.is_empty() {
                        "(no arguments)".to_owned()
                    } else {
                        parts.join(" ")
                    };
                    collected.console_errors.push(text);
                }
            }
            "Runtime.exceptionThrown" => {
                let details = params
                    .get("exceptionDetails")
                    .cloned()
                    .unwrap_or(Value::Null);
                let text = details
                    .get("exception")
                    .and_then(|value| value.get("description"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| {
                        let base = details
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or("uncaught exception");
                        match details.get("url").and_then(Value::as_str) {
                            Some(url) => format!("{base} ({url})"),
                            None => base.to_owned(),
                        }
                    });
                collected.page_errors.push(text);
            }
            "Network.requestWillBeSent" => {
                if let Some(request_id) = params.get("requestId").and_then(Value::as_str) {
                    let request = params.get("request").cloned().unwrap_or(Value::Null);
                    let url = request
                        .get("url")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let method = request
                        .get("method")
                        .and_then(Value::as_str)
                        .unwrap_or("GET")
                        .to_owned();
                    requests.insert(request_id.to_owned(), (url, method));
                }
            }
            "Network.responseReceived" => {
                let status = params
                    .get("response")
                    .and_then(|value| value.get("status"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if status >= 400 {
                    let request_id = params
                        .get("requestId")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let (url, method) = requests.get(request_id).cloned().unwrap_or_else(|| {
                        (
                            params
                                .get("response")
                                .and_then(|value| value.get("url"))
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            "GET".to_owned(),
                        )
                    });
                    collected
                        .failed_requests
                        .push(json!({ "url": url, "method": method, "status": status }));
                }
            }
            "Network.loadingFailed" => {
                let request_id = params
                    .get("requestId")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let (url, method) = requests
                    .get(request_id)
                    .cloned()
                    .unwrap_or_else(|| (String::new(), "GET".to_owned()));
                let error = params
                    .get("errorText")
                    .and_then(Value::as_str)
                    .unwrap_or("request failed");
                collected.failed_requests.push(json!({
                    "url": url,
                    "method": method,
                    "error": error,
                }));
            }
            _ => {}
        }
    }
    collected
}

fn console_arg_text(arg: &Value) -> String {
    if let Some(value) = arg.get("value") {
        return match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
    }
    arg.get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_validates_arguments() {
        let args = BrowserArgs::parse(&json!({ "url": "https://example.com" })).expect("parse");
        assert_eq!(args.url, "https://example.com");
        assert_eq!(args.budget_ms, DEFAULT_BUDGET_MS);
        assert!(!args.screenshot);
        assert!(args.keys.is_empty());
        assert!(args.eval.is_none());

        let args = BrowserArgs::parse(&json!({
            "url": "http://localhost:3000/app",
            "waitFor": "#ready",
            "budgetMs": 500,
            "screenshot": true,
            "keys": ["Tab", "hello"],
            "eval": "document.title"
        }))
        .expect("parse");
        assert_eq!(args.wait_selector.as_deref(), Some("#ready"));
        assert_eq!(args.budget_ms, MIN_BUDGET_MS);
        assert!(args.screenshot);
        assert_eq!(args.keys, vec!["Tab".to_owned(), "hello".to_owned()]);
        assert_eq!(args.eval.as_deref(), Some("document.title"));

        let args =
            BrowserArgs::parse(&json!({ "url": "about:blank", "waitFor": 250 })).expect("parse");
        assert_eq!(args.wait_ms, Some(250));

        for bad in [
            json!({}),
            json!({ "url": "file:///etc/passwd" }),
            json!({ "url": "https://example.com", "waitFor": true }),
            json!({ "url": "https://example.com", "budgetMs": -1 }),
            json!({ "url": "https://example.com", "screenshot": "yes" }),
            json!({ "url": "https://example.com", "keys": "Enter" }),
            json!({ "url": "https://example.com", "eval": 5 }),
        ] {
            assert!(BrowserArgs::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn parses_key_combinations() {
        assert_eq!(
            parse_key_combo("Control+A").expect("combo"),
            (MODIFIER_CTRL, "A")
        );
        assert_eq!(
            parse_key_combo("Shift+Control+Tab").expect("combo"),
            (MODIFIER_SHIFT | MODIFIER_CTRL, "Tab")
        );
        assert_eq!(parse_key_combo("Enter").expect("key"), (0, "Enter"));
        assert_eq!(parse_key_combo("+").expect("plus"), (0, "+"));
        assert!(parse_key_combo("Control+").is_err());
        let named = key_definition("ArrowDown").expect("arrow");
        assert_eq!((named.0, named.1, named.2), ("ArrowDown", "ArrowDown", 40));
        let letter = key_definition("a").expect("letter");
        assert_eq!((letter.0, letter.1, letter.2), ("a", "KeyA", 65));
        assert!(key_definition("NotAKeyName").is_none());
    }

    #[test]
    fn collects_console_page_and_network_errors_for_the_attached_session() {
        let events = vec![
            json!({
                "sessionId": "s1",
                "method": "Runtime.consoleAPICalled",
                "params": { "type": "error", "args": [ { "value": "boom" }, { "description": "Error: x" } ] }
            }),
            json!({
                "sessionId": "s2",
                "method": "Runtime.consoleAPICalled",
                "params": { "type": "error", "args": [ { "value": "other session" } ] }
            }),
            json!({
                "sessionId": "s1",
                "method": "Runtime.exceptionThrown",
                "params": { "exceptionDetails": { "text": "Uncaught", "exception": { "description": "ReferenceError: y is not defined" } } }
            }),
            json!({
                "sessionId": "s1",
                "method": "Network.requestWillBeSent",
                "params": { "requestId": "r1", "request": { "url": "https://x.test/missing.js", "method": "GET" } }
            }),
            json!({
                "sessionId": "s1",
                "method": "Network.responseReceived",
                "params": { "requestId": "r1", "response": { "url": "https://x.test/missing.js", "status": 404 } }
            }),
            json!({
                "sessionId": "s1",
                "method": "Network.responseReceived",
                "params": { "requestId": "r2", "response": { "url": "https://x.test/ok", "status": 200 } }
            }),
            json!({
                "sessionId": "s1",
                "method": "Network.requestWillBeSent",
                "params": { "requestId": "r3", "request": { "url": "https://x.test/api", "method": "POST" } }
            }),
            json!({
                "sessionId": "s1",
                "method": "Network.loadingFailed",
                "params": { "requestId": "r3", "errorText": "net::ERR_FAILED" }
            }),
        ];
        let collected = collect_events(&events, "s1");
        assert_eq!(collected.console_errors, vec!["boom Error: x".to_owned()]);
        assert_eq!(
            collected.page_errors,
            vec!["ReferenceError: y is not defined".to_owned()]
        );
        assert_eq!(collected.failed_requests.len(), 2);
        assert_eq!(
            collected.failed_requests[0]["url"],
            "https://x.test/missing.js"
        );
        assert_eq!(collected.failed_requests[0]["status"], 404);
        assert_eq!(collected.failed_requests[0]["method"], "GET");
        assert_eq!(collected.failed_requests[1]["url"], "https://x.test/api");
        assert_eq!(collected.failed_requests[1]["method"], "POST");
        assert_eq!(collected.failed_requests[1]["error"], "net::ERR_FAILED");
    }

    #[test]
    fn dom_snapshot_truncates_head_and_tail() {
        let short = "<html></html>";
        assert_eq!(truncate_dom(short), short);
        let long = format!(
            "{}middle{}",
            "a".repeat(MAX_DOM_CHARS),
            "z".repeat(MAX_DOM_CHARS)
        );
        let truncated = truncate_dom(&long);
        assert!(truncated.contains("truncated"), "{truncated}");
        assert!(truncated.starts_with("aaaa"));
        assert!(truncated.ends_with("zzzz"));
    }
}

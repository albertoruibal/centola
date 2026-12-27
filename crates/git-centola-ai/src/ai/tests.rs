use super::commit::build_commit_user_prompt;
use super::completion::*;
use super::models::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;

#[derive(Clone)]
struct Route {
    path: &'static str,
    status: u16,
    body: &'static str,
}

async fn spawn_server(routes: Vec<Route>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let routes = routes.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 8192];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let route = routes
                    .into_iter()
                    .find(|route| route.path == path)
                    .unwrap_or(Route {
                        path: "/",
                        status: 404,
                        body: "{}",
                    });
                let status = if route.status == 200 {
                    "200 OK"
                } else {
                    "500 Internal Server Error"
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    route.body.len(),
                    route.body
                );
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });
    format!("http://{address}")
}

fn provider(base_url: String) -> StoredProvider {
    StoredProvider {
        base_url,
        model: "test-model".to_owned(),
        ..StoredProvider::default()
    }
}

#[tokio::test]
async fn lists_models_and_backfills_ollama_context() {
    let base = spawn_server(vec![
            Route {
                path: "/v1/models",
                status: 200,
                body: r#"{"data":[{"id":"llama3","max_output_tokens":2048},{"id":"qwen","n_ctx":4096},{"id":"mystery"}]}"#,
            },
            Route {
                path: "/api/ps",
                status: 200,
                body: r#"{"models":[{"name":"llama3","context_length":8192}]}"#,
            },
            Route {
                path: "/api/show",
                status: 200,
                body: r#"{"parameters":"num_ctx 16384"}"#,
            },
        ])
        .await;

    let models = list_provider_models(
        &provider(format!("{base}/v1")),
        "secret",
        &CancellationToken::new(),
    )
    .await
    .expect("models");

    assert_eq!(models.len(), 3);
    assert_eq!(models[0].id, "llama3");
    assert_eq!(models[0].context_window, Some(8192));
    assert_eq!(models[0].max_tokens, Some(2048));
    assert_eq!(models[1].context_window, Some(4096));
    assert_eq!(models[2].context_window, Some(16384));
}

#[tokio::test]
async fn talks_to_an_anthropic_endpoint() {
    let base = spawn_server(vec![
        Route {
            path: "/v1/models",
            status: 200,
            body: r#"{"data":[{"id":"claude-sonnet-4","max_input_tokens":200000,"max_tokens":8192}]}"#,
        },
        Route {
            path: "/v1/messages",
            status: 200,
            body: r#"{"content":[{"type":"text","text":"ok"}],"stop_reason":"end_turn","usage":{"input_tokens":3,"output_tokens":1}}"#,
        },
    ])
    .await;

    let claude = provider(format!("{base}/v1/messages"));
    let models = list_provider_models(&claude, "sk-ant-test", &CancellationToken::new())
        .await
        .expect("models");
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "claude-sonnet-4");
    assert_eq!(models[0].context_window, Some(200000));

    let reply = test_provider(&claude, "sk-ant-test", &CancellationToken::new())
        .await
        .expect("reply");
    assert_eq!(reply, "ok");

    let message = generate_commit_message(
        &claude,
        "sk-ant-test",
        &CommitRule::default(),
        "diff --git a/a b/a\n+hello",
        &[],
        None,
        &CancellationToken::new(),
    )
    .await
    .expect("commit message");
    assert_eq!(message, "ok");

    let result = chat_completion(
        &claude,
        "sk-ant-test",
        &serde_json::json!({
            "model": "claude-sonnet-4",
            "messages": [{"role": "user", "content": "hi"}],
            "tools": [{
                "type": "function",
                "function": {
                    "name": "read_file",
                    "description": "Read a file",
                    "parameters": {"type": "object", "properties": {"path": {"type": "string"}}}
                }
            }],
            "tool_choice": "required"
        }),
        &CancellationToken::new(),
        &mut |_| {},
        &mut |_| {},
    )
    .await
    .expect("completion");
    assert_eq!(result.content, "ok");
    assert_eq!(result.finish_reason.as_deref(), Some("stop"));
    assert_eq!(
        result.usage,
        Some(CompletionUsage {
            prompt_tokens: 3,
            completion_tokens: 1
        })
    );
}

#[tokio::test]
async fn streams_anthropic_thinking_text_and_tool_use() {
    let body = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":12,\"output_tokens\":0}}}\n\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"think\"}}\n\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"hi \"}}\n\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"read_file\",\"input\":{}}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"path\\\":\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"\\\"a.txt\\\"}\"}}\n\n",
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":4}}\n\n",
        "event: message_stop\n",
        "data: {\"type\":\"message_stop\"}\n\n"
    );
    let base = spawn_stream_server(200, "text/event-stream", body).await;
    let mut content = String::new();
    let mut reasoning = String::new();
    let result = chat_completion(
        &provider(format!("{base}/anthropic")),
        "sk-ant-test",
        &serde_json::json!({ "model": "claude-sonnet-4", "messages": [], "stream": true }),
        &CancellationToken::new(),
        &mut |chunk| content.push_str(chunk),
        &mut |chunk| reasoning.push_str(chunk),
    )
    .await
    .expect("stream");

    assert_eq!(content, "hi ");
    assert_eq!(reasoning, "think");
    assert_eq!(result.content, "hi ");
    assert_eq!(result.reasoning, "think");
    assert_eq!(result.tool_calls.len(), 1);
    assert_eq!(result.tool_calls[0].id, "toolu_1");
    assert_eq!(result.tool_calls[0].name, "read_file");
    assert_eq!(result.tool_calls[0].args["path"], "a.txt");
    assert_eq!(result.finish_reason.as_deref(), Some("tool_calls"));
    assert_eq!(
        result.usage,
        Some(CompletionUsage {
            prompt_tokens: 12,
            completion_tokens: 4
        })
    );
}

#[tokio::test]
async fn tests_a_provider_completion() {
    let base = spawn_server(vec![Route {
        path: "/v1/chat/completions",
        status: 200,
        body: r#"{"choices":[{"message":{"content":" ok "}}]}"#,
    }])
    .await;

    let reply = test_provider(
        &provider(format!("{base}/v1")),
        "",
        &CancellationToken::new(),
    )
    .await
    .expect("reply");
    assert_eq!(reply, "ok");
}

#[tokio::test]
async fn generates_and_cleans_a_commit_message() {
    let base = spawn_server(vec![Route {
        path: "/v1/chat/completions",
        status: 200,
        body: r#"{"choices":[{"message":{"content":"```\nAdd parser tests\n```"}}]}"#,
    }])
    .await;

    let message = generate_commit_message(
        &provider(format!("{base}/v1")),
        "",
        &CommitRule::default(),
        "diff --git a/a b/a\n+hello",
        &["Initial commit".to_owned()],
        Some("feature/parser"),
        &CancellationToken::new(),
    )
    .await
    .expect("commit message");
    assert_eq!(message, "Add parser tests");
}

#[test]
fn commit_user_prompt_includes_branch_only_when_available() {
    let with_branch = build_commit_user_prompt(
        "diff",
        "Recent commits (newest first):\n- init",
        Some("feature/parser"),
    );
    assert!(with_branch.starts_with("Current branch: feature/parser\nChanges to commit:\ndiff"));
    assert!(with_branch.ends_with("Recent commits (newest first):\n- init"));

    let without_branch = build_commit_user_prompt("diff", "", None);
    assert!(!without_branch.contains("Current branch:"));
    assert_eq!(without_branch, "Changes to commit:\ndiff");

    let blank_branch = build_commit_user_prompt("diff", "", Some("   "));
    assert_eq!(blank_branch, "Changes to commit:\ndiff");
}

#[tokio::test]
async fn preserves_upstream_error_text() {
    let base = spawn_server(vec![Route {
        path: "/v1/models",
        status: 500,
        body: r#"{"error":"boom"}"#,
    }])
    .await;

    let error = list_provider_models(
        &provider(format!("{base}/v1")),
        "",
        &CancellationToken::new(),
    )
    .await
    .expect_err("must fail");
    assert!(
        error
            .to_string()
            .contains("AI endpoint 500: {\"error\":\"boom\"}")
    );
}

#[tokio::test]
async fn parses_ollama_context_sources() {
    let parameters = serde_json::json!({ "parameters": "stop foo\nnum_ctx 32768" });
    assert_eq!(ollama_context(&parameters), Some(32768));

    let info = serde_json::json!({
        "model_info": { "general.architecture": "llama", "llama.context_length": 65536 }
    });
    assert_eq!(ollama_context(&info), Some(65536));

    assert_eq!(ollama_context(&serde_json::json!({})), None);
}

#[test]
fn maps_ollama_api_base_to_openai_compatible_surface() {
    assert_eq!(
        openai_base("https://ollama.com/api"),
        "https://ollama.com/v1"
    );
    assert_eq!(
        openai_base("https://ollama.com/api/"),
        "https://ollama.com/v1"
    );
    assert_eq!(
        openai_base("http://localhost:11434/api"),
        "http://localhost:11434/v1"
    );
    assert_eq!(
        openai_base("https://ollama.com/v1"),
        "https://ollama.com/v1"
    );
    assert_eq!(
        openai_base("https://api.openai.com/v1"),
        "https://api.openai.com/v1"
    );
    assert_eq!(
        openai_base("https://api.openai.com"),
        "https://api.openai.com/v1"
    );
    assert_eq!(
        openai_base("https://api.openai.com/v1/chat/completions"),
        "https://api.openai.com/v1"
    );
    assert_eq!(
        openai_base("https://api.openai.com/v1/models"),
        "https://api.openai.com/v1"
    );
    assert_eq!(openai_base("https://ollama.com"), "https://ollama.com/v1");
    assert_eq!(
        openai_base("http://localhost:11434"),
        "http://localhost:11434/v1"
    );
    assert_eq!(
        openai_base("https://openrouter.ai"),
        "https://openrouter.ai/api/v1"
    );
    assert_eq!(
        openai_base("https://openrouter.ai/api"),
        "https://openrouter.ai/api/v1"
    );
    assert_eq!(
        openai_base("https://openrouter.ai/api/v1/chat/completions"),
        "https://openrouter.ai/api/v1"
    );
    assert_eq!(
        openai_base("https://openrouter.ai/api/v1/models"),
        "https://openrouter.ai/api/v1"
    );
    assert_eq!(openai_base("/api"), "/api");
}

#[test]
fn translates_image_attachments_to_anthropic_image_blocks() {
    let provider = StoredProvider {
        model: "claude-sonnet-4".to_owned(),
        ..StoredProvider::default()
    };
    let body = serde_json::json!({
        "model": "claude-sonnet-4",
        "messages": [{
            "role": "user",
            "content": [
                { "type": "text", "text": "what is in this screenshot?" },
                { "type": "image_url", "image_url": { "url": "data:image/png;base64,Zm9v" } }
            ]
        }]
    });
    let translated = super::anthropic::translate_request(&provider, &body);
    let content = translated["messages"][0]["content"]
        .as_array()
        .expect("blocks");
    assert_eq!(content[0]["type"], "text");
    assert_eq!(content[0]["text"], "what is in this screenshot?");
    assert_eq!(content[1]["type"], "image");
    assert_eq!(content[1]["source"]["type"], "base64");
    assert_eq!(content[1]["source"]["media_type"], "image/png");
    assert_eq!(content[1]["source"]["data"], "Zm9v");
}

#[test]
fn detects_and_normalizes_anthropic_bases() {
    assert!(is_anthropic("https://api.anthropic.com"));
    assert!(is_anthropic("https://api.anthropic.com/v1"));
    assert!(is_anthropic("https://api.anthropic.com/v1/messages"));
    assert!(is_anthropic("http://localhost:8080/anthropic/v1"));
    assert!(is_anthropic("http://localhost:8080/v1/messages"));
    assert!(!is_anthropic("https://api.openai.com/v1"));
    assert!(!is_anthropic("https://openrouter.ai/api/v1"));
    assert_eq!(
        anthropic_base("https://api.anthropic.com"),
        "https://api.anthropic.com/v1"
    );
    assert_eq!(
        anthropic_base("https://api.anthropic.com/v1"),
        "https://api.anthropic.com/v1"
    );
    assert_eq!(
        anthropic_base("https://api.anthropic.com/v1/messages"),
        "https://api.anthropic.com/v1"
    );
}

#[tokio::test]
async fn talks_to_an_ollama_api_base_through_v1_routes() {
    let base = spawn_server(vec![
        Route {
            path: "/v1/models",
            status: 200,
            body: r#"{"data":[{"id":"gemma4:31b"}]}"#,
        },
        Route {
            path: "/v1/chat/completions",
            status: 200,
            body: r#"{"choices":[{"message":{"content":"ok"}}]}"#,
        },
    ])
    .await;

    let ollama = provider(format!("{base}/api"));
    let models = list_provider_models(&ollama, "secret", &CancellationToken::new())
        .await
        .expect("models");
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "gemma4:31b");

    let reply = test_provider(&ollama, "secret", &CancellationToken::new())
        .await
        .expect("reply");
    assert_eq!(reply, "ok");

    let result = chat_completion(
        &ollama,
        "secret",
        &serde_json::json!({ "model": "gemma4:31b", "messages": [] }),
        &CancellationToken::new(),
        &mut |_| {},
        &mut |_| {},
    )
    .await
    .expect("completion");
    assert_eq!(result.content, "ok");
}

#[test]
fn strips_openai_version_suffix() {
    assert_eq!(
        ollama_origin("http://localhost:11434/v1"),
        "http://localhost:11434"
    );
    assert_eq!(
        ollama_origin("http://localhost:11434/v1/"),
        "http://localhost:11434"
    );
    assert_eq!(
        ollama_origin("http://localhost:11434"),
        "http://localhost:11434"
    );
}

async fn spawn_stream_server(
    status: u16,
    content_type: &'static str,
    body: &'static str,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 8192];
                let _ = socket.read(&mut buffer).await;
                let reason = if status == 200 { "OK" } else { "Bad Request" };
                let response = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });
    format!("http://{address}")
}

#[tokio::test]
async fn captures_finish_reason_from_json_and_stream_tail() {
    let base = spawn_server(vec![Route {
        path: "/v1/chat/completions",
        status: 200,
        body: r#"{"choices":[{"message":{"content":"hi"},"finish_reason":"length"}]}"#,
    }])
    .await;
    let json_result = chat_completion(
        &provider(format!("{base}/v1")),
        "",
        &serde_json::json!({ "model": "test-model", "messages": [] }),
        &CancellationToken::new(),
        &mut |_| {},
        &mut |_| {},
    )
    .await
    .expect("json completion");
    assert_eq!(json_result.finish_reason.as_deref(), Some("length"));

    let body = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\n",
        "data: [DONE]\n\n"
    );
    let stream_base = spawn_stream_server(200, "text/event-stream", body).await;
    let stream_result = chat_completion(
        &provider(format!("{stream_base}/v1")),
        "",
        &serde_json::json!({ "model": "test-model", "messages": [] }),
        &CancellationToken::new(),
        &mut |_| {},
        &mut |_| {},
    )
    .await
    .expect("stream completion");
    assert_eq!(stream_result.finish_reason.as_deref(), Some("length"));
}

#[tokio::test]
async fn streams_content_reasoning_and_tool_calls() {
    let body = concat!(
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"think\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"hi \"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\"}}]}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"a.txt\\\"}\"}}]}}]}\n\n",
        "data: {\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":4},\"choices\":[]}\n\n",
        "data: [DONE]\n\n"
    );
    let base = spawn_stream_server(200, "text/event-stream", body).await;
    let mut content = String::new();
    let mut reasoning = String::new();
    let result = chat_completion(
        &provider(format!("{base}/v1")),
        "",
        &serde_json::json!({ "model": "test-model", "messages": [] }),
        &CancellationToken::new(),
        &mut |chunk| content.push_str(chunk),
        &mut |chunk| reasoning.push_str(chunk),
    )
    .await
    .expect("stream");

    assert_eq!(content, "hi ");
    assert_eq!(reasoning, "think");
    assert_eq!(result.content, "hi ");
    assert_eq!(result.reasoning, "think");
    assert_eq!(result.tool_calls.len(), 1);
    assert_eq!(result.tool_calls[0].name, "read_file");
    assert_eq!(result.tool_calls[0].args["path"], "a.txt");
    assert_eq!(
        result.usage,
        Some(CompletionUsage {
            prompt_tokens: 10,
            completion_tokens: 4
        })
    );
}

#[tokio::test]
async fn preserves_multibyte_characters_split_across_chunks() {
    use tokio::io::AsyncWriteExt;

    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"あ\"}}]}\n\ndata: [DONE]\n\n";
    let bytes = body.as_bytes().to_vec();
    let split = bytes
        .iter()
        .position(|byte| *byte >= 0x80)
        .expect("multibyte character")
        + 1;
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buffer = vec![0u8; 8192];
        let _ = socket.read(&mut buffer).await;
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bytes.len()
        );
        socket.write_all(header.as_bytes()).await.expect("header");
        socket
            .write_all(&bytes[..split])
            .await
            .expect("first chunk");
        socket.flush().await.expect("flush");
        tokio::time::sleep(Duration::from_millis(50)).await;
        socket
            .write_all(&bytes[split..])
            .await
            .expect("second chunk");
    });

    let mut content = String::new();
    let result = chat_completion(
        &provider(format!("http://{address}/v1")),
        "",
        &serde_json::json!({ "model": "test-model", "messages": [] }),
        &CancellationToken::new(),
        &mut |chunk| content.push_str(chunk),
        &mut |_| {},
    )
    .await
    .expect("stream");

    assert_eq!(content, "あ");
    assert_eq!(result.content, "あ");
}

#[tokio::test]
async fn times_out_a_stream_that_stalls_after_headers() {
    use tokio::io::AsyncWriteExt;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buffer = vec![0u8; 8192];
        let _ = socket.read(&mut buffer).await;
        socket
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            )
            .await
            .expect("headers");
        socket
            .write_all(b"data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n")
            .await
            .expect("partial event");
        socket.flush().await.expect("flush");
        tokio::time::sleep(Duration::from_secs(30)).await;
    });

    let started = std::time::Instant::now();
    let result = chat_completion(
        &provider(format!("http://{address}/v1")),
        "",
        &serde_json::json!({ "model": "test-model", "messages": [] }),
        &CancellationToken::new(),
        &mut |_| {},
        &mut |_| {},
    )
    .await;
    assert!(result.is_err(), "stalled stream must fail");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "timed out too slowly: {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn streaming_progress_longer_than_the_timeout_is_not_aborted() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buffer = vec![0u8; 8192];
        let _ = socket.read(&mut buffer).await;
        socket
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            )
            .await
            .expect("headers");
        socket.flush().await.expect("flush");
        for _ in 0..4 {
            tokio::time::sleep(Duration::from_millis(600)).await;
            socket
                .write_all(b"data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\n")
                .await
                .expect("stream chunk");
            socket.flush().await.expect("flush");
        }
        socket.write_all(b"data: [DONE]\n\n").await.expect("done");
        let _ = socket.shutdown().await;
    });

    let started = std::time::Instant::now();
    let result = chat_completion(
        &provider(format!("http://{address}/v1")),
        "",
        &serde_json::json!({ "model": "test-model", "messages": [] }),
        &CancellationToken::new(),
        &mut |_| {},
        &mut |_| {},
    )
    .await
    .expect("long stream");
    assert_eq!(result.content, "aaaa");
    assert!(
        started.elapsed() > Duration::from_secs(2),
        "the test should outlast the configured test timeout"
    );
}

#[tokio::test]
async fn accepts_non_sse_json_for_streaming_requests() {
    let base = spawn_server(vec![Route {
        path: "/v1/chat/completions",
        status: 200,
        body: r#"{"choices":[{"message":{"content":"plain","tool_calls":[]}}]}"#,
    }])
    .await;
    let result = chat_completion(
        &provider(format!("{base}/v1")),
        "",
        &serde_json::json!({ "model": "test-model", "messages": [], "stream": true }),
        &CancellationToken::new(),
        &mut |_| {},
        &mut |_| {},
    )
    .await
    .expect("json fallback");
    assert_eq!(result.content, "plain");
}

#[tokio::test]
async fn reports_context_overflow_with_llama_cpp_details() {
    let base = spawn_stream_server(
            400,
            "application/json",
            r#"{"error":"the request exceeds the available context size (4096 tokens), n_prompt_tokens 9000"}"#,
        )
        .await;
    let error = chat_completion(
        &provider(format!("{base}/v1")),
        "",
        &serde_json::json!({ "model": "test-model", "messages": [] }),
        &CancellationToken::new(),
        &mut |_| {},
        &mut |_| {},
    )
    .await
    .expect_err("overflow");
    let details = error.context_overflow().expect("details");
    assert_eq!(details.context_size, Some(4096));
    assert_eq!(details.prompt_tokens, Some(9000));
}

#[test]
fn parses_context_overflow_shapes() {
    let llama = parse_context_overflow("n_ctx: 8192, n_prompt_tokens=9000 too many tokens", 400)
        .expect("llama");
    assert_eq!(llama.context_size, Some(8192));
    assert_eq!(llama.prompt_tokens, Some(9000));

    let vllm = parse_context_overflow(
        "This model's maximum context length is 4096 tokens. However, you requested 5000 tokens",
        400,
    )
    .expect("vllm");
    assert_eq!(vllm.context_size, Some(4096));

    let llama_cpp = parse_context_overflow(
            r#"{"error":{"code":400,"message":"request (65611 tokens) exceeds the available context size (65536 tokens), try increasing it","type":"exceed_context_size_error","n_prompt_tokens":65611,"n_ctx":65536}}"#,
            400,
        )
        .expect("llama.cpp fields");
    assert_eq!(llama_cpp.context_size, Some(65536));
    assert_eq!(llama_cpp.prompt_tokens, Some(65611));

    assert!(parse_context_overflow("rate limit exceeded", 429).is_none());
}

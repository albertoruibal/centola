use super::*;

pub(super) const MAX_PROTOCOL_LINE: usize = 10 * 1024 * 1024;

pub(super) async fn serve() -> Result<(), Box<dyn Error>> {
    let backend = Backend::new(AppPaths::discover()?)?;
    backend.sweep_orphaned_sandboxes().await;
    let cancel = CancellationToken::new();
    let (commands, command_rx) = mpsc::channel(64);
    let (event_tx, mut event_rx) = mpsc::channel(128);
    let protocol_events = event_tx.clone();

    let dispatcher = tokio::spawn(run_dispatcher(backend, command_rx, event_tx, cancel));

    let writer = tokio::spawn(async move {
        let mut output = BufWriter::new(tokio::io::stdout());
        while let Some(event) = event_rx.recv().await {
            let shutdown = matches!(&event, Event::ShutdownRequested);
            let line = serde_json::to_string(&event).map_err(std::io::Error::other)?;
            output.write_all(line.as_bytes()).await?;
            output.write_all(b"\n").await?;
            output.flush().await?;
            if shutdown {
                break;
            }
        }
        Ok::<(), std::io::Error>(())
    });

    let mut lines = BufReader::new(tokio::io::stdin());
    loop {
        let Some(line) = read_capped_line(&mut lines, MAX_PROTOCOL_LINE).await? else {
            break;
        };
        let line = match line {
            Ok(line) => line,
            Err(()) => {
                let message = format!(
                    "protocol error: command line exceeds {MAX_PROTOCOL_LINE} bytes or is not valid UTF-8"
                );
                let _ = protocol_events.send(protocol_error(message)).await;
                continue;
            }
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let envelope = match serde_json::from_str::<CommandEnvelope>(line) {
            Ok(envelope) => envelope,
            Err(error) => {
                if is_bare_shutdown(line) {
                    CommandEnvelope::new(RequestId(0), Command::Shutdown)
                } else {
                    let message = format!("protocol error: malformed command line: {error}");
                    let _ = protocol_events.send(protocol_error(message)).await;
                    continue;
                }
            }
        };
        let shutdown = matches!(&envelope.command, Command::Shutdown);
        commands
            .send(envelope)
            .await
            .map_err(|_| std::io::Error::other("dispatcher stopped accepting commands"))?;
        if shutdown {
            break;
        }
    }
    drop(commands);

    dispatcher.await?;
    writer.await??;
    Ok(())
}

pub(super) fn protocol_error(message: String) -> Event {
    Event::CommandFailed {
        request_id: RequestId(0),
        command: CommandKind::Activity,
        error: ErrorPayload::new("protocol_error", message.clone(), message),
    }
}

pub(super) fn is_bare_shutdown(line: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(line)
        .ok()
        .and_then(|value| {
            value
                .get("type")
                .and_then(|kind| kind.as_str())
                .map(str::to_owned)
        })
        .is_some_and(|kind| kind == "shutdown")
}

pub(super) async fn read_capped_line<R>(
    reader: &mut R,
    max: usize,
) -> std::io::Result<Option<Result<String, ()>>>
where
    R: tokio::io::AsyncBufRead + Unpin,
{
    let mut buffer = Vec::new();
    let mut too_long = false;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            if buffer.is_empty() && !too_long {
                return Ok(None);
            }
            break;
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let content_end = newline.unwrap_or(available.len());
        let consumed = newline
            .map(|position| position + 1)
            .unwrap_or(available.len());
        if !too_long {
            if buffer.len() + content_end > max {
                too_long = true;
                buffer.clear();
            } else {
                buffer.extend_from_slice(&available[..content_end]);
            }
        }
        reader.consume(consumed);
        if newline.is_some() {
            break;
        }
    }
    if too_long {
        return Ok(Some(Err(())));
    }
    Ok(Some(String::from_utf8(buffer).map_err(|_| ())))
}

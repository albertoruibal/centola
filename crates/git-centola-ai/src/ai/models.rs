use super::*;

/// List the models an OpenAI-compatible endpoint reports, backfilling Ollama limits.
pub async fn list_provider_models(
    provider: &StoredProvider,
    api_key: &str,
    cancel: &CancellationToken,
) -> Result<Vec<AiModelInfo>, BackendError> {
    if is_anthropic(&provider.base_url) {
        return super::anthropic::list_models(provider, api_key, cancel).await;
    }
    let client = client()?;
    let base = openai_base(&provider.base_url);
    let raw = request_json(
        &client,
        &format!("{base}/models"),
        api_key,
        None,
        PROBE_TIMEOUT,
        cancel,
    )
    .await?;
    let mut models = parse_openai_models(&raw);

    if !models.is_empty() && models.len() <= 32 {
        let origin = ollama_origin(&base);
        let loaded = match request_json(
            &client,
            &format!("{origin}/api/ps"),
            api_key,
            None,
            PROBE_TIMEOUT,
            cancel,
        )
        .await
        {
            Ok(raw) => ollama_loaded_contexts(&raw),
            Err(BackendError::Cancelled) => return Err(BackendError::Cancelled),
            Err(_) => HashMap::new(),
        };

        for model in &mut models {
            let runtime = loaded
                .get(&model.id)
                .or_else(|| loaded.get(model.id.split(':').next().unwrap_or(&model.id)));
            if let Some(context) = runtime {
                model.context_window = Some(*context);
            }
        }

        let pending: Vec<usize> = models
            .iter()
            .enumerate()
            .filter(|(_, model)| model.context_window.is_none())
            .map(|(index, _)| index)
            .collect();
        // Probe in small batches so a slow endpoint cannot serialize dozens of
        // 10-second timeouts back to back.
        for batch in pending.chunks(4) {
            let mut probes = tokio::task::JoinSet::new();
            for &index in batch {
                let client = client.clone();
                let origin = origin.clone();
                let api_key = api_key.to_owned();
                let cancel = cancel.clone();
                let model_id = models[index].id.clone();
                probes.spawn(async move {
                    let body = serde_json::json!({ "model": model_id });
                    let result = request_json(
                        &client,
                        &format!("{origin}/api/show"),
                        &api_key,
                        Some(&body),
                        PROBE_TIMEOUT,
                        &cancel,
                    )
                    .await;
                    (index, result)
                });
            }
            while let Some(joined) = probes.join_next().await {
                match joined {
                    Ok((index, Ok(raw))) => {
                        models[index].context_window = ollama_context(&raw);
                    }
                    Ok((_, Err(BackendError::Cancelled))) => {
                        probes.abort_all();
                        return Err(BackendError::Cancelled);
                    }
                    Ok((_, Err(_))) | Err(_) => {}
                }
            }
        }
    }

    Ok(models)
}

/// One-shot chat completion against the provider's OpenAI-compatible endpoint.
pub(super) fn parse_openai_models(raw: &Value) -> Vec<AiModelInfo> {
    let Some(entries) = raw["data"].as_array() else {
        return Vec::new();
    };

    let mut models = Vec::new();
    for entry in entries {
        let id = entry["id"]
            .as_str()
            .or_else(|| entry["name"].as_str())
            .unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let meta = &entry["meta"];
        models.push(AiModelInfo {
            id: id.to_owned(),
            context_window: pick_number(&[
                &meta["n_ctx"],
                &entry["n_ctx"],
                &entry["context_length"],
                &entry["max_model_len"],
                &entry["max_context_length"],
                &meta["n_ctx_train"],
            ]),
            max_tokens: pick_number(&[
                &entry["max_output_tokens"],
                &entry["max_completion_tokens"],
                &entry["top_provider"]["max_completion_tokens"],
            ]),
        });
    }
    models
}

pub(super) fn ollama_loaded_contexts(raw: &Value) -> HashMap<String, u32> {
    let mut contexts = HashMap::new();
    let Some(models) = raw["models"].as_array() else {
        return contexts;
    };
    for entry in models {
        let name = entry["name"]
            .as_str()
            .or_else(|| entry["model"].as_str())
            .unwrap_or_default();
        let context = pick_number(&[&entry["context_length"], &entry["num_ctx"]]);
        if !name.is_empty()
            && let Some(context) = context
        {
            contexts.insert(name.to_owned(), context);
        }
    }
    contexts
}

pub(super) fn ollama_context(raw: &Value) -> Option<u32> {
    if let Some(parameters) = raw["parameters"].as_str()
        && let Some(index) = parameters.find("num_ctx")
    {
        let digits: String = parameters[index + "num_ctx".len()..]
            .trim_start()
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect();
        if let Ok(value) = digits.parse::<u32>()
            && value > 0
        {
            return Some(value);
        }
    }

    let info = raw["model_info"].as_object()?;
    for (key, value) in info {
        if (key == "context_length" || key.ends_with(".context_length"))
            && let Some(value) = pick_number(&[value])
        {
            return Some(value);
        }
    }
    None
}

pub(super) fn pick_number(values: &[&Value]) -> Option<u32> {
    for value in values {
        if let Some(number) = value.as_f64()
            && number.is_finite()
            && number > 0.0
        {
            return Some(number.floor().min(u32::MAX as f64) as u32);
        }
    }
    None
}

pub(super) fn ollama_origin(base: &str) -> String {
    let mut base = base.trim_end_matches('/');
    if let Some((prefix, suffix)) = base.rsplit_once('/')
        && suffix.len() >= 2
        && suffix.starts_with('v')
        && suffix[1..].chars().all(|ch| ch.is_ascii_digit())
    {
        base = prefix;
    }
    if let Some(prefix) = base.strip_suffix("/api")
        && !prefix.is_empty()
    {
        base = prefix;
    }
    base.to_owned()
}

use super::*;

/// Prompt journal operations are append-only; updates are expressed as a new
/// `set` for the same index and truncations as a `truncate` record.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(super) enum PromptOp {
    Set {
        index: usize,
        prompt: ReviewPromptStep,
    },
    Truncate {
        len: usize,
    },
}

pub(super) fn prompt_journal_path(sessions_dir: &Path, id: &str) -> PathBuf {
    sessions_dir.join(format!("{id}.prompts.jsonl"))
}

pub(super) fn load_prompt_journal(
    sessions_dir: &Path,
    id: &str,
) -> Option<(Vec<ReviewPromptStep>, u64)> {
    let text = fs::read_to_string(prompt_journal_path(sessions_dir, id)).ok()?;
    let mut prompts: Vec<ReviewPromptStep> = Vec::new();
    let mut lines = 0u64;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        lines += 1;
        match serde_json::from_str::<PromptOp>(line) {
            Ok(PromptOp::Set { index, prompt }) => {
                if index < prompts.len() {
                    prompts[index] = prompt;
                } else if index == prompts.len() {
                    prompts.push(prompt);
                }
            }
            Ok(PromptOp::Truncate { len }) => prompts.truncate(len),
            Err(_) => {}
        }
    }
    Some((prompts, lines))
}

pub(super) fn append_prompt_ops(
    sessions_dir: &Path,
    id: &str,
    ops: &[PromptOp],
) -> std::io::Result<()> {
    if ops.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(sessions_dir)?;
    let path = prompt_journal_path(sessions_dir, id);
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    restrict_file(&path)?;
    for op in ops {
        let line = serde_json::to_string(op).map_err(std::io::Error::other)?;
        writeln!(file, "{line}")?;
    }
    Ok(())
}

pub(super) fn rewrite_prompt_journal(
    sessions_dir: &Path,
    id: &str,
    prompts: &[ReviewPromptStep],
) -> std::io::Result<()> {
    let path = prompt_journal_path(sessions_dir, id);
    let temp = path.with_extension(format!("jsonl.tmp.{}", std::process::id()));
    let mut data = String::new();
    for (index, prompt) in prompts.iter().enumerate() {
        let op = PromptOp::Set {
            index,
            prompt: prompt.clone(),
        };
        data.push_str(&serde_json::to_string(&op).map_err(std::io::Error::other)?);
        data.push('\n');
    }
    fs::write(&temp, data)?;
    restrict_file(&temp)?;
    fs::rename(&temp, &path)?;
    Ok(())
}

pub(super) fn drop_prompts(stored: &mut git_centola_types::StoredSession) {
    if let Some(job) = stored.content.get_mut("job").and_then(Value::as_object_mut) {
        job.remove("prompts");
    }
}

pub(super) fn remove_prompt_journal(sessions_dir: &Path, id: &str) {
    let _ = fs::remove_file(prompt_journal_path(sessions_dir, id));
}

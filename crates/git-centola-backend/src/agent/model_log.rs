use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use git_centola_types::{ReviewPromptStep, StoredSession};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Prompt journal operations are append-only; updates are expressed as a new
/// `set` for the same index and truncations as a `truncate` record.
///
/// The journal is shared by both harnesses: review prompts carry batch indexes,
/// while the coding agent logs one batch, so the model-log widget can render
/// either without a second persistence format.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(crate) enum PromptOp {
    Set {
        index: usize,
        prompt: ReviewPromptStep,
    },
    Truncate {
        len: usize,
    },
}

pub(crate) fn prompt_journal_path(sessions_dir: &Path, id: &str) -> PathBuf {
    sessions_dir.join(format!("{id}.prompts.jsonl"))
}

pub(crate) fn load_prompt_journal(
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

pub(crate) fn append_prompt_ops(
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
    crate::paths::restrict_permissions(&path, 0o600)?;
    for op in ops {
        let line = serde_json::to_string(op).map_err(std::io::Error::other)?;
        writeln!(file, "{line}")?;
    }
    Ok(())
}

pub(crate) fn rewrite_prompt_journal(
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
    crate::paths::restrict_permissions(&temp, 0o600)?;
    fs::rename(&temp, &path)?;
    Ok(())
}

pub(crate) fn drop_prompts(stored: &mut StoredSession) {
    if let Some(job) = stored.content.get_mut("job").and_then(Value::as_object_mut) {
        job.remove("prompts");
    }
}

pub(crate) fn remove_prompt_journal(sessions_dir: &Path, id: &str) {
    let _ = fs::remove_file(prompt_journal_path(sessions_dir, id));
}

/// Bring a prompt journal up to date, appending changed steps and rewriting it
/// once it grows too far beyond the live prompt count.
///
/// `journaled` and `journal_lines` are the caller's cached view of the file;
/// they are updated in place so the next call can stay append-only.
pub(crate) fn sync_prompt_journal(
    sessions_dir: &Path,
    id: &str,
    prompts: &[ReviewPromptStep],
    journaled: &mut Vec<ReviewPromptStep>,
    journal_lines: &mut u64,
) {
    let mut ops = Vec::new();
    if *journaled != prompts {
        for (index, prompt) in prompts.iter().enumerate() {
            if journaled.get(index) != Some(prompt) {
                ops.push(PromptOp::Set {
                    index,
                    prompt: prompt.clone(),
                });
            }
        }
        if prompts.len() < journaled.len() {
            ops.push(PromptOp::Truncate { len: prompts.len() });
        }
    }
    let prompt_count = prompts.len() as u64;
    let line_count = *journal_lines + ops.len() as u64;
    let rewrite = line_count > (prompt_count.max(1) * 8).max(512);
    if rewrite {
        if rewrite_prompt_journal(sessions_dir, id, prompts).is_ok() {
            *journal_lines = prompt_count;
            *journaled = prompts.to_vec();
        }
    } else if !ops.is_empty() && append_prompt_ops(sessions_dir, id, &ops).is_ok() {
        *journal_lines = line_count;
        *journaled = prompts.to_vec();
    }
}

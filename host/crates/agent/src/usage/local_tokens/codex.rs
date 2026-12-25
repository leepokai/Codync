//! Codex CLI rollout logs: `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl[.zst]`.
//!
//! `token_usage_record` rows carry `payload.usage` for one response, plus `turn_token_usage` and
//! `thread_token_usage` which are cumulative within a turn/thread. Only `payload.usage` is summed, keyed by
//! `response_id` (falling back to `turn_id` + timestamp), so repeated or cumulative entries never double count.
//! `turn_context` rows name the model for a turn; `session_meta` gives an opaque session id. No prompt, cwd,
//! credentials or file path is ever read or returned.

use super::{Adapter, Agent, ReadResult, UsageEvent, count, iso_ms, label};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MAX_DECOMPRESSED: u64 = 8 * 1024 * 1024;

pub struct Codex;

impl Adapter for Codex {
    fn agent(&self) -> Agent {
        Agent::Codex
    }

    fn root(&self, home: &Path) -> Option<PathBuf> {
        let root = home.join(".codex").join("sessions");
        root.is_dir().then_some(root)
    }

    fn read(&self, root: &Path, since_ms: i64, max_bytes: u64) -> ReadResult {
        let mut result = ReadResult::default();
        let mut files = Vec::new();
        collect_files(root, &mut files, 4);
        files.sort();
        for path in files {
            let Some(bytes) = read_bounded(&path, max_bytes) else {
                result.skipped_files += 1;
                continue;
            };
            let text = match decode(&bytes) {
                Ok(text) => text,
                Err(partial) => {
                    if partial {
                        result.partial_files += 1;
                    } else {
                        result.skipped_files += 1;
                    }
                    continue;
                }
            };
            parse_rollout(&text, since_ms, &mut result);
        }
        result
    }
}

/// At most `depth` levels below `root`, to avoid wandering into unrelated folders.
fn collect_files(dir: &Path, out: &mut Vec<PathBuf>, depth: u8) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            if depth > 0 {
                collect_files(&path, out, depth - 1);
            }
        } else if kind.is_file() && is_rollout(&path) {
            out.push(path);
        }
    }
}

fn is_rollout(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return false };
    let name = name.strip_suffix(".zst").unwrap_or(name);
    name.starts_with("rollout-") && Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case("jsonl"))
}

fn read_bounded(path: &Path, max_bytes: u64) -> Option<Vec<u8>> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len > max_bytes {
        return None;
    }
    let len = usize::try_from(len).ok()?;
    let mut bytes = Vec::with_capacity(len);
    file.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// `Ok(text)` for plain JSON Lines or zstd-compressed JSON Lines (via the local `zstd` CLI, if present).
/// `Err(true)` when the decompressed size cap was hit; `Err(false)` for corrupt, unsupported or unreadable input.
fn decode(bytes: &[u8]) -> Result<String, bool> {
    if bytes.starts_with(b"\x28\xb5\x2f\xfd") {
        let mut child = Command::new("zstd")
            .args(["-dc", "--"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| false)?;
        let mut stdin = child.stdin.take().ok_or(false)?;
        stdin.write_all(bytes).map_err(|_| false)?;
        drop(stdin);
        let mut out = String::new();
        let taken =
            child.stdout.take().ok_or(false)?.take(MAX_DECOMPRESSED + 1).read_to_string(&mut out).map_err(|_| false)?;
        let status = child.wait().map_err(|_| false)?;
        if taken as u64 > MAX_DECOMPRESSED {
            return Err(true);
        }
        if !status.success() {
            return Err(false);
        }
        return Ok(out);
    }
    if bytes.starts_with(b"{") {
        return String::from_utf8(bytes.to_vec()).map_err(|_| false);
    }
    Err(false)
}

fn parse_rollout(text: &str, since_ms: i64, result: &mut ReadResult) {
    let mut models: BTreeMap<String, String> = BTreeMap::new();
    let mut session = String::new();
    let mut seen = BTreeSet::new();
    let mut session_start = false;
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            // A trailing partial line is a concurrent write, not a corrupt archive.
            continue;
        };
        let at_ms = value.get("timestamp").and_then(|t| t.as_str()).and_then(iso_ms);
        match value.get("type").and_then(|t| t.as_str()) {
            Some("session_meta") => {
                if let Some(id) = value.pointer("/payload/session_id").and_then(label)
                    && session.is_empty()
                {
                    session = id;
                    session_start = true;
                }
            }
            Some("turn_context") => {
                if let (Some(turn), Some(model)) =
                    (value.pointer("/payload/turn_id").and_then(label), value.pointer("/payload/model").and_then(label))
                {
                    models.insert(turn, model);
                }
            }
            Some("token_usage_record") => {
                let Some(at_ms) = at_ms else { continue };
                if at_ms <= since_ms {
                    continue;
                }
                let payload = &value["payload"];
                let Some(usage) = payload.get("usage").filter(|u| u.is_object()) else { continue };
                let turn = payload.get("turn_id").and_then(label);
                let response = payload.get("response_id").and_then(label);
                let key = match (&response, &turn) {
                    (Some(response), _) => format!("resp:{response}"),
                    (None, Some(turn)) => format!("turn:{turn}:{at_ms}"),
                    (None, None) => format!("ts:{at_ms}"),
                };
                if !seen.insert(key.clone()) {
                    continue;
                }
                // `usage` is per response; `cached_input_tokens` is already part of `input_tokens`.
                // `reasoning_output_tokens` is part of `output_tokens` (OpenAI's usage convention).
                let total = count(&usage["total_tokens"]).or_else(|| {
                    let input = count(&usage["input_tokens"])?;
                    let output = count(&usage["output_tokens"])?;
                    input.checked_add(output)
                });
                let model = turn.as_deref().and_then(|turn| models.get(turn)).cloned();
                result.events.push(UsageEvent {
                    key,
                    at_ms,
                    provider: Some("openai".into()),
                    model,
                    input: count(&usage["input_tokens"]),
                    cached_input: count(&usage["cached_input_tokens"]),
                    output: count(&usage["output_tokens"]),
                    total,
                    requests: Some(1),
                    reported_cost: None,
                    currency: None,
                    session: session.clone(),
                    session_start,
                });
                session_start = false;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::local_tokens::tests_support::fixture;

    #[test]
    fn reads_plain_and_zstd_rollouts_without_double_counting_cumulative_fields() {
        let root = fixture("codex");
        let result = Codex.read(&root, 0, 1024 * 1024);
        assert_eq!(result.skipped_files, 1);
        // One plain rollout with two response records, one zstd rollout with one, one corrupt file skipped.
        assert_eq!(result.events.len(), 3);
        let first = &result.events[0];
        assert_eq!(first.model.as_deref(), Some("gpt-5.4"));
        assert_eq!(first.input, Some(1000));
        assert_eq!(first.cached_input, Some(400));
        assert_eq!(first.output, Some(100));
        assert_eq!(first.total, Some(1100));
        assert_eq!(first.requests, Some(1));
        assert_eq!(first.session, "sess-1");
        assert_eq!(result.events.iter().filter(|e| e.session_start).count(), 2);
        let keys: BTreeSet<_> = result.events.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys.len(), 3);
    }

    #[test]
    fn incremental_read_uses_timestamp_and_skips_corrupt_zstd() {
        let root = fixture("codex");
        let all = Codex.read(&root, 0, 1024 * 1024);
        let later = Codex.read(&root, all.events[0].at_ms, 1024 * 1024);
        assert!(later.events.iter().all(|e| e.at_ms > all.events[0].at_ms));
        assert_eq!(later.events.len(), 2);
        assert_eq!(later.skipped_files, 1, "a corrupt .zst is skipped, never guessed");
    }
}

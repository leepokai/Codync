//! Claude Code session logs: `~/.claude/projects/<encoded-folder>/*.jsonl`.
//!
//! `assistant` rows with `message.usage` carry `input_tokens`, `cache_creation_input_tokens`,
//! `cache_read_input_tokens` and `output_tokens`. `message.model` and `requestedModel` name the actual model,
//! which can change within a session. `uuid` is the dedup key. `cache_read_input_tokens` is already included in
//! `input_tokens`, so `cached_input` is `cache_read + cache_creation` and is never added again to `input`.

use super::{Adapter, Agent, ReadResult, UsageEvent, count, iso_ms, label};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub struct ClaudeCode;

impl Adapter for ClaudeCode {
    fn agent(&self) -> Agent {
        Agent::ClaudeCode
    }

    fn root(&self, home: &Path) -> Option<PathBuf> {
        let root = home.join(".claude").join("projects");
        root.is_dir().then_some(root)
    }

    fn read(&self, root: &Path, since_ms: i64, max_bytes: u64) -> ReadResult {
        let mut result = ReadResult::default();
        let mut files = Vec::new();
        collect_files(root, &mut files);
        files.sort();
        for path in files {
            let Ok(bytes) = std::fs::read(&path) else {
                result.skipped_files += 1;
                continue;
            };
            if bytes.len() as u64 > max_bytes || !bytes.starts_with(b"{") {
                result.skipped_files += 1;
                continue;
            }
            let Ok(text) = String::from_utf8(bytes) else {
                result.skipped_files += 1;
                continue;
            };
            parse_session(&text, since_ms, &mut result);
        }
        result
    }
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            collect_files(&entry.path(), out);
        } else if kind.is_file() && entry.path().extension().is_some_and(|e| e == "jsonl") {
            out.push(entry.path());
        }
    }
}

fn parse_session(text: &str, since_ms: i64, result: &mut ReadResult) {
    let mut session = String::new();
    let mut session_start = false;
    let mut seen = BTreeSet::new();
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<Value>(line) else { continue };
        let at_ms = value.get("timestamp").and_then(|t| t.as_str()).and_then(iso_ms);
        let uuid = value.get("uuid").and_then(label);
        match value.get("type").and_then(|t| t.as_str()) {
            Some("assistant") if uuid.is_some() && value.pointer("/message/usage").is_some_and(Value::is_object) => {
                let Some(at_ms) = at_ms else { continue };
                if at_ms <= since_ms {
                    continue;
                }
                let Some(uuid) = uuid else { continue };
                let key = format!("uuid:{uuid}");
                if !seen.insert(key.clone()) {
                    continue;
                }
                let usage = &value["message"]["usage"];
                if session.is_empty()
                    && let Some(id) = value.get("sessionId").and_then(label)
                {
                    session = id;
                    session_start = true;
                }
                let input = count(&usage["input_tokens"]);
                let cache_read = count(&usage["cache_read_input_tokens"]);
                let cache_creation = count(&usage["cache_creation_input_tokens"]);
                let cached_input = match (cache_read, cache_creation) {
                    (Some(a), Some(b)) => a.checked_add(b),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                };
                let output = count(&usage["output_tokens"]);
                let total = match (input, cached_input, output) {
                    (Some(input), Some(cached), Some(output)) => {
                        input.checked_add(cached).and_then(|n| n.checked_add(output))
                    }
                    _ => None,
                };
                let model = value
                    .pointer("/message/model")
                    .and_then(label)
                    .or_else(|| value.get("requestedModel").and_then(label));
                result.events.push(UsageEvent {
                    key,
                    at_ms,
                    provider: Some("anthropic".into()),
                    model,
                    input,
                    cached_input,
                    output,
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
    fn reads_claude_cache_and_model_switch_without_double_counting() {
        let root = fixture("claude");
        let result = ClaudeCode.read(&root, 0, 1024 * 1024);
        assert_eq!(result.skipped_files, 0);
        assert_eq!(result.events.len(), 2);
        let first = &result.events[0];
        assert_eq!(first.provider.as_deref(), Some("anthropic"));
        assert_eq!(first.model.as_deref(), Some("claude-opus-5-6"));
        assert_eq!(first.input, Some(1000));
        assert_eq!(first.cached_input, Some(500), "cache_read + cache_creation");
        assert_eq!(first.output, Some(120));
        assert_eq!(first.total, Some(1620));
        assert_eq!(first.session, "claude-sess-1");
        assert_eq!(result.events[1].model.as_deref(), Some("claude-sonnet-5-6"));
        assert_eq!(result.events.iter().filter(|e| e.session_start).count(), 1);
    }

    #[test]
    fn incremental_read_deduplicates_by_uuid_using_timestamp() {
        let root = fixture("claude");
        let all = ClaudeCode.read(&root, 0, 1024 * 1024);
        let later = ClaudeCode.read(&root, all.events[0].at_ms, 1024 * 1024);
        assert_eq!(later.events.len(), 1);
        assert_eq!(later.events[0].key, all.events[1].key);
    }
}

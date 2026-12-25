//! Pi session logs: `~/.pi/agent/sessions/<folder>/*.jsonl`.
//!
//! `usage` rows carry `provider`, `model`, `usage.{input,output,cacheRead,cacheWrite,totalTokens,cost}` and an
//! `id`. `model_change` rows track the current model in case a usage row omits it. `cacheRead` and `cacheWrite` are
//! reported separately from `input`; `cached_input` is their sum. Cost is Pi's own reported number, never a guess.

use super::{Adapter, Agent, ReadResult, UsageEvent, count, iso_ms, label, money};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub struct Pi;

impl Adapter for Pi {
    fn agent(&self) -> Agent {
        Agent::Pi
    }

    fn root(&self, home: &Path) -> Option<PathBuf> {
        let root = home.join(".pi").join("agent").join("sessions");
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
    let mut model: Option<String> = None;
    let mut provider: Option<String> = None;
    let mut session = String::new();
    let mut session_start = false;
    let mut seen = BTreeSet::new();
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<Value>(line) else { continue };
        let at_ms = value.get("timestamp").and_then(|t| t.as_str()).and_then(iso_ms);
        match value.get("type").and_then(|t| t.as_str()) {
            Some("session") => {
                if session.is_empty()
                    && let Some(id) = value.get("id").and_then(label)
                {
                    session = id;
                    session_start = true;
                }
            }
            Some("model_change") => {
                model = value.get("modelId").and_then(label);
                provider = value.get("provider").and_then(label);
            }
            Some("usage") => {
                let Some(at_ms) = at_ms else { continue };
                if at_ms <= since_ms {
                    continue;
                }
                let Some(usage) = value.get("usage").filter(|u| u.is_object()) else { continue };
                let id = value.get("id").and_then(label);
                let key = match id {
                    Some(id) => format!("id:{id}"),
                    None => format!("pi:{session}:{at_ms}"),
                };
                if !seen.insert(key.clone()) {
                    continue;
                }
                let cache_read = count(&usage["cacheRead"]);
                let cache_write = count(&usage["cacheWrite"]);
                let cached_input = match (cache_read, cache_write) {
                    (Some(a), Some(b)) => a.checked_add(b),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                };
                let input = count(&usage["input"]);
                let output = count(&usage["output"]);
                let total = count(&usage["totalTokens"]).or_else(|| {
                    let input = input?;
                    let output = output?;
                    input.checked_add(output).and_then(|n| n.checked_add(cached_input.unwrap_or(0)))
                });
                let cost = usage.get("cost").and_then(|c| money(&c["total"]));
                let currency = cost.map(|_| "USD".to_owned());
                result.events.push(UsageEvent {
                    key,
                    at_ms,
                    provider: value.get("provider").and_then(label).or_else(|| provider.clone()),
                    model: value.get("model").and_then(label).or_else(|| model.clone()),
                    input,
                    cached_input,
                    output,
                    total,
                    requests: Some(1),
                    reported_cost: cost,
                    currency,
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
    fn reads_pi_cache_and_model_changes_and_reported_cost() {
        let root = fixture("pi");
        let result = Pi.read(&root, 0, 1024 * 1024);
        assert_eq!(result.skipped_files, 0);
        assert_eq!(result.events.len(), 2);
        let first = &result.events[0];
        assert_eq!(first.provider.as_deref(), Some("magpie"));
        assert_eq!(first.model.as_deref(), Some("group/model-a"));
        assert_eq!(first.input, Some(1000));
        assert_eq!(first.cached_input, Some(300), "cacheRead + cacheWrite");
        assert_eq!(first.output, Some(50));
        assert_eq!(first.total, Some(1350));
        assert_eq!(first.reported_cost, Some(0.02));
        assert_eq!(first.currency.as_deref(), Some("USD"));
        assert_eq!(first.session, "pi-sess-1");
        assert_eq!(result.events[1].model.as_deref(), Some("group/model-b"), "model changed mid-session");
        assert_eq!(result.events.iter().filter(|e| e.session_start).count(), 1);
    }

    #[test]
    fn incremental_read_filters_by_timestamp() {
        let root = fixture("pi");
        let all = Pi.read(&root, 0, 1024 * 1024);
        let later = Pi.read(&root, all.events[0].at_ms, 1024 * 1024);
        assert_eq!(later.events.len(), 1);
        assert_eq!(later.events[0].model.as_deref(), Some("group/model-b"));
    }
}

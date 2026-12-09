//! A tool call's arguments as its entry keeps them (`input`): what the apps show when the call is opened, with
//! secrets hidden and long values cut, so the transcript stays small and never holds a key.

use crate::chat::files::digest_hex;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// The longest string an argument keeps, in characters.
const MAX_STRING: usize = 400;
/// The most items an array or object keeps at each level.
const MAX_ITEMS: usize = 24;
/// How deep arguments are kept; deeper ones read as `…`.
const MAX_DEPTH: usize = 4;
/// The most a call's arguments take in the transcript, as JSON bytes; past it only the top level stays, briefly.
const MAX_TOTAL: usize = 6000;
/// A top-level string's length once arguments are past [`MAX_TOTAL`].
const BRIEF_STRING: usize = 160;
/// What a hidden value reads as.
pub const HIDDEN: &str = "••••";

/// A key whose value is a credential, by its words (`apiKey`, `x-api-key`, `access_token`, `password`).
fn secret(key: &str) -> bool {
    let k = key.to_ascii_lowercase().replace(['-', '_'], "");
    ["token", "secret", "password", "passwd", "apikey", "authorization", "cookie", "credential", "privatekey", "bearer"]
        .iter()
        .any(|word| k.contains(word))
}

/// A privacy-safe fingerprint of the call's full parsed arguments: SHA-256 of their canonical JSON (object keys
/// sorted, array order kept), truncated to 16 bytes. The input itself is never persisted for this; display truncation
/// and redaction are separate.
pub fn hash(input: &Value) -> String {
    digest_hex(&Sha256::digest(canonical(input).to_string().as_bytes())[..16])
}

/// The same JSON however an object's keys were ordered: objects sort recursively, arrays keep their order.
fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<String, Value> = map.iter().map(|(k, v)| (k.clone(), canonical(v))).collect();
            serde_json::to_value(sorted).expect("a map of JSON values serializes")
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

/// The arguments to keep, or `None` when there are none worth showing.
pub fn kept(input: &Value) -> Option<Value> {
    let mut kept = trim(input, 0);
    if kept.to_string().len() > MAX_TOTAL {
        kept = brief(&kept);
    }
    match &kept {
        Value::Null => None,
        Value::Object(m) if m.is_empty() => None,
        _ => Some(kept),
    }
}

fn trim(value: &Value, depth: usize) -> Value {
    if depth >= MAX_DEPTH && (value.is_object() || value.is_array()) {
        return Value::from("…");
    }
    match value {
        Value::String(s) => Value::from(cut(s)),
        Value::Array(items) => {
            let mut out: Vec<Value> = items.iter().take(MAX_ITEMS).map(|v| trim(v, depth + 1)).collect();
            if items.len() > MAX_ITEMS {
                out.push(Value::from(format!("… {} more", items.len() - MAX_ITEMS)));
            }
            Value::Array(out)
        }
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map.iter().take(MAX_ITEMS) {
                let hide = secret(k) && !v.is_null() && v != &Value::Bool(false);
                out.insert(k.clone(), if hide { Value::from(HIDDEN) } else { trim(v, depth + 1) });
            }
            if map.len() > MAX_ITEMS {
                out.insert("…".into(), Value::from(format!("{} more", map.len() - MAX_ITEMS)));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// Arguments too big to keep whole: their top level, strings shortened and anything nested as `…`.
fn brief(kept: &Value) -> Value {
    let Value::Object(map) = kept else { return Value::from("…") };
    let short = |v: &Value| match v {
        Value::String(s) => Value::from(cut_at(s, BRIEF_STRING)),
        Value::Array(_) | Value::Object(_) => Value::from("…"),
        other => other.clone(),
    };
    Value::Object(map.iter().map(|(k, v)| (k.clone(), short(v))).collect())
}

fn cut(s: &str) -> String {
    cut_at(s, MAX_STRING)
}

fn cut_at(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn secrets_are_hidden_at_any_depth() {
        let kept =
            kept(&json!({"title": "Fix", "apiKey": "sk-1", "headers": {"Authorization": "Bearer x", "x-api-key": "k"},
            "auth": {"password": "p", "access_token": "t"}, "tokenCount": 3}))
            .expect("kept");
        assert_eq!(kept["title"], "Fix");
        assert_eq!(kept["apiKey"], HIDDEN);
        assert_eq!(kept["headers"]["Authorization"], HIDDEN);
        assert_eq!(kept["headers"]["x-api-key"], HIDDEN);
        assert_eq!(kept["auth"]["password"], HIDDEN);
        assert_eq!(kept["auth"]["access_token"], HIDDEN);
        assert_eq!(kept["tokenCount"], HIDDEN, "a count named like a token is hidden too: better safe");
        assert!(!kept.to_string().contains("sk-1"));
    }

    #[test]
    fn long_arguments_are_cut() {
        let long = "x".repeat(5000);
        let many: Vec<u32> = (0..100).collect();
        let kept = kept(&json!({"body": long, "ids": many, "deep": {"a": {"b": {"c": {"d": 1}}}}})).expect("kept");
        assert_eq!(kept["body"].as_str().expect("body").chars().count(), MAX_STRING + 1);
        assert_eq!(kept["ids"].as_array().expect("ids").len(), MAX_ITEMS + 1);
        assert_eq!(kept["deep"]["a"]["b"]["c"], "…");
        let wide: Map<String, Value> =
            (0..24).map(|i| (format!("k{i}"), json!([long.clone(), long.clone()]))).collect();
        let kept = super::kept(&Value::Object(wide)).expect("kept");
        assert!(kept.to_string().len() <= MAX_TOTAL, "{}", kept.to_string().len());
        assert_eq!(kept["k0"], "…");
    }

    #[test]
    fn nothing_to_show() {
        assert_eq!(kept(&json!({})), None);
        assert_eq!(kept(&Value::Null), None);
    }

    #[test]
    fn an_inputs_hash_is_a_truncated_digest_of_all_of_it() {
        let input = json!({"command": "pwd"});
        let hashed = hash(&input);
        assert_eq!(hashed, "d66a53fedbf412beeadb3868ece33ec9");
        assert_eq!(hashed.len(), 32);
        assert!(hashed.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_eq!(hash(&input), hashed, "deterministic");
        let forward = json!({"a": 1, "b": {"c": [2, 3], "d": 4}});
        let backward = json!({"b": {"d": 4, "c": [2, 3]}, "a": 1});
        assert_eq!(hash(&forward), hash(&backward), "object key order is not semantic");
        assert_ne!(hash(&json!({"command": "pwd", "shell_id": "s1"})), hashed, "one argument changes it");
        assert!(!hashed.contains("pwd"), "never the input");
        assert_eq!(hash(&json!({})).len(), 32, "even parameterless input is meaningful");
        assert_eq!(kept(&json!({})), None, "though it has nothing to show");
    }
}

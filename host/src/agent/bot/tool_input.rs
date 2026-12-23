//! A tool call's arguments as its entry keeps them (`input`): what the apps show when the call is opened, with
//! secrets hidden and long values cut, so the transcript stays small and never holds a key. An approval card keeps
//! them whole ([`whole`]): the user answers on what it shows.

use serde_json::{Map, Value};

/// How much of a call's arguments an entry keeps.
struct Limits {
    /// The longest string an argument keeps, in characters.
    string: usize,
    /// The most items an array or object keeps at each level.
    items: usize,
    /// How deep arguments are kept; deeper ones read as `…`.
    depth: usize,
    /// The most a call's arguments take in the transcript, as JSON bytes; past it only the top level stays, briefly.
    total: usize,
    /// A top-level value's length once arguments are past `total`.
    brief: usize,
    /// Whether a cut value says how much is missing.
    says_cut: bool,
}

/// A step's: its start says what the call is.
const STEP: Limits = Limits { string: 400, items: 24, depth: 4, total: 6000, brief: 160, says_cut: false };
/// An approval card's: whole up to [`MAX_CARD`], and past it every value says what it leaves out.
const CARD: Limits =
    Limits { string: usize::MAX, items: usize::MAX, depth: 64, total: MAX_CARD, brief: 2000, says_cut: true };
/// The most each part of a request (its arguments, a file's change, its own text) takes on an approval card, in bytes.
pub const MAX_CARD: usize = 64 * 1024;
/// What a hidden value reads as.
pub const HIDDEN: &str = "••••";

/// A key whose value is a credential, by its words (`apiKey`, `x-api-key`, `access_token`, `password`).
fn secret(key: &str) -> bool {
    let k = key.to_ascii_lowercase().replace(['-', '_'], "");
    ["token", "secret", "password", "passwd", "apikey", "authorization", "cookie", "credential", "privatekey", "bearer"]
        .iter()
        .any(|word| k.contains(word))
}

/// The arguments a step keeps, or `None` when there are none worth showing.
pub fn kept(input: &Value) -> Option<Value> {
    within(input, &STEP).0
}

/// The arguments an approval card shows, or `None` when there are none, and whether some of them didn't fit.
pub fn whole(input: &Value) -> (Option<Value>, bool) {
    within(input, &CARD)
}

/// The arguments within `limits`, or `None` when there are none, and whether they were past its `total`.
fn within(input: &Value, limits: &Limits) -> (Option<Value>, bool) {
    let mut kept = trim(input, 0, limits);
    let over = kept.to_string().len() > limits.total;
    if over {
        kept = brief(&kept, limits);
    }
    let kept = match &kept {
        Value::Null => None,
        Value::Object(m) if m.is_empty() => None,
        _ => Some(kept),
    };
    (kept, over)
}

fn trim(value: &Value, depth: usize, limits: &Limits) -> Value {
    if depth >= limits.depth && (value.is_object() || value.is_array()) {
        return Value::from("…");
    }
    match value {
        Value::String(s) => Value::from(cut(s, limits.string, limits)),
        Value::Array(items) => {
            let mut out: Vec<Value> = items.iter().take(limits.items).map(|v| trim(v, depth + 1, limits)).collect();
            if items.len() > limits.items {
                out.push(Value::from(format!("… {} more", items.len() - limits.items)));
            }
            Value::Array(out)
        }
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map.iter().take(limits.items) {
                let hide = secret(k) && !v.is_null() && v != &Value::Bool(false);
                out.insert(k.clone(), if hide { Value::from(HIDDEN) } else { trim(v, depth + 1, limits) });
            }
            if map.len() > limits.items {
                out.insert("…".into(), Value::from(format!("{} more", map.len() - limits.items)));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// Arguments too big to keep whole: their top level, shortened. A step's nested ones read as `…`, a card's as the start
/// of their JSON.
fn brief(kept: &Value, limits: &Limits) -> Value {
    let Value::Object(map) = kept else { return Value::from("…") };
    let short = |v: &Value| match v {
        Value::String(s) => Value::from(cut(s, limits.brief, limits)),
        Value::Array(_) | Value::Object(_) if limits.says_cut => Value::from(cut(&v.to_string(), limits.brief, limits)),
        Value::Array(_) | Value::Object(_) => Value::from("…"),
        other => other.clone(),
    };
    Value::Object(map.iter().map(|(k, v)| (k.clone(), short(v))).collect())
}

fn cut(s: &str, max: usize, limits: &Limits) -> String {
    match s.char_indices().nth(max) {
        Some((at, _)) if limits.says_cut => format!("{}… {} more characters", &s[..at], s[at..].chars().count()),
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
        assert_eq!(kept["body"].as_str().expect("body").chars().count(), STEP.string + 1);
        assert_eq!(kept["ids"].as_array().expect("ids").len(), STEP.items + 1);
        assert_eq!(kept["deep"]["a"]["b"]["c"], "…");
        let wide: Map<String, Value> =
            (0..24).map(|i| (format!("k{i}"), json!([long.clone(), long.clone()]))).collect();
        let kept = super::kept(&Value::Object(wide)).expect("kept");
        assert!(kept.to_string().len() <= STEP.total, "{}", kept.to_string().len());
        assert_eq!(kept["k0"], "…");
    }

    #[test]
    fn an_approval_card_keeps_long_arguments_whole_with_secrets_hidden() {
        let body = "word ".repeat(2000);
        let many: Vec<u32> = (0..100).collect();
        let (whole, cut) =
            whole(&json!({"body": body, "ids": many, "a": {"b": {"c": {"d": {"e": 1}}}}, "apiKey": "sk-1"}));
        let whole = whole.expect("kept");
        assert!(!cut);
        assert_eq!(whole["body"], body);
        assert_eq!(whole["ids"].as_array().expect("ids").len(), 100);
        assert_eq!(whole["a"]["b"]["c"]["d"]["e"], 1);
        assert_eq!(whole["apiKey"], HIDDEN);
    }

    #[test]
    fn an_approval_card_says_what_it_leaves_out_of_arguments_too_big_for_it() {
        let (whole, cut) = whole(&json!({"body": "x".repeat(MAX_CARD), "list": vec!["y".repeat(5000)]}));
        let whole = whole.expect("kept");
        assert!(cut);
        let said = |key: &str| whole[key].as_str().expect("text").to_owned();
        assert!(said("body").ends_with(&format!("… {} more characters", MAX_CARD - CARD.brief)));
        assert!(said("list").contains("more characters"), "a nested value is the start of its JSON");
        assert!(whole.to_string().len() < MAX_CARD);
    }

    #[test]
    fn nothing_to_show() {
        assert_eq!(kept(&json!({})), None);
        assert_eq!(kept(&Value::Null), None);
    }
}

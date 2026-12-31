//! Reading what the user set in an agent's own config files: a missing or unreadable file reads as unset, which
//! leaves the agent's default.

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// Variable `name` of a process started with `env`, else of this one; none when unset or empty.
pub(crate) fn var(env: &[(String, String)], name: &str) -> Option<PathBuf> {
    env.iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| PathBuf::from(v))
        .or_else(|| std::env::var_os(name).map(PathBuf::from))
        .filter(|p| !p.as_os_str().is_empty())
}

/// Sets variable `name` in `env`, in place of any value it had there.
pub(crate) fn set(env: &mut Vec<(String, String)>, name: &str, value: String) {
    env.retain(|(k, _)| k != name);
    env.push((name.to_owned(), value));
}

/// Lays `settings` over the inline config a process started with `env` would have in variable `name` (from `env`, else
/// this one's, JSONC as OpenCode reads it; none: an empty object). An inline config that isn't a JSON object is left as
/// it is: its harness would reject it anyway.
pub(crate) fn merge_inline_config(env: &mut Vec<(String, String)>, name: &str, settings: &Value) {
    let theirs = env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
    let theirs = theirs.or_else(|| std::env::var(name).ok()).filter(|c| !c.trim().is_empty());
    let mut config = match theirs {
        None => Value::Object(Map::new()),
        Some(c) => match opencode_json(&c) {
            Some(config @ Value::Object(_)) => config,
            _ => return,
        },
    };
    overlay(&mut config, settings);
    set(env, name, config.to_string());
}

/// Lays `settings` over `target`, object by object, keeping the rest of it.
pub(crate) fn overlay(target: &mut Value, settings: &Value) {
    match (target, settings) {
        (Value::Object(target), Value::Object(settings)) => {
            for (key, value) in settings {
                overlay(target.entry(key.clone()).or_insert(Value::Null), value);
            }
        }
        (target, value) => *target = value.clone(),
    }
}

/// A JSON (or JSONC) settings file; none when it's missing or unreadable, which leaves the agent's default.
pub(crate) fn json_file(path: &Path) -> Option<Value> {
    parse_json(&std::fs::read_to_string(path).ok()?)
}

/// JSON, or JSONC.
pub(crate) fn parse_json(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok().or_else(|| serde_json::from_str(&strip_comments(text)).ok())
}

/// JSON, or JSONC as OpenCode reads its own: trailing commas too, which its guide's examples have. Only for its files:
/// an agent that refuses such a file goes without its settings, so they mustn't read as set.
fn opencode_json(text: &str) -> Option<Value> {
    parse_json(text).or_else(|| serde_json::from_str(&strip_trailing_commas(&strip_comments(text))).ok())
}

/// One of OpenCode's config files; none when it's missing or unreadable.
pub(crate) fn opencode_file(path: &Path) -> Option<Value> {
    opencode_json(&std::fs::read_to_string(path).ok()?)
}

/// OpenCode's inline config variable, above every file.
pub(crate) const OPENCODE_CONFIG_CONTENT: &str = "OPENCODE_CONFIG_CONTENT";

/// OpenCode's configs for a process started with `env` in `cwd`, the one that wins first: the inline
/// `OPENCODE_CONFIG_CONTENT`, the project's `.opencode` folder, its `opencode.json(c)`, the `OPENCODE_CONFIG` file,
/// then the user's (no `cwd`: none of a project's). <https://opencode.ai/docs/config/#precedence-order>
pub(crate) fn opencode_configs(env: &[(String, String)], cwd: Option<&Path>) -> impl Iterator<Item = Value> {
    opencode_configs_of(env, cwd.as_slice())
}

/// [`opencode_configs`] with each of `folders`' own as the project's, the closest folder first: OpenCode reads those of
/// every folder up from the one it works in, any `.opencode` over any file beside one.
fn opencode_configs_of(env: &[(String, String)], folders: &[&Path]) -> impl Iterator<Item = Value> + use<> {
    let inline = env.iter().find(|(k, _)| k == OPENCODE_CONFIG_CONTENT).map(|(_, v)| v.clone());
    let inline = inline.or_else(|| std::env::var(OPENCODE_CONFIG_CONTENT).ok()).and_then(|c| opencode_json(&c));
    let project = [[".opencode/opencode.jsonc", ".opencode/opencode.json"], ["opencode.jsonc", "opencode.json"]];
    let user = var(env, "XDG_CONFIG_HOME").or_else(|| Some(dirs::home_dir()?.join(".config")));
    let files: Vec<PathBuf> = project
        .into_iter()
        .flat_map(|names| folders.iter().flat_map(move |folder| names.map(|name| folder.join(name))))
        .chain(var(env, "OPENCODE_CONFIG"))
        .chain(user.into_iter().flat_map(|d| [d.join("opencode/opencode.jsonc"), d.join("opencode/opencode.json")]))
        .collect();
    inline.into_iter().chain(files.into_iter().filter_map(|f| opencode_file(&f)))
}

/// What an OpenCode started with `env` in `cwd` knows of `provider`: its entries in every config it reads there, laid
/// over each other as it does, in the shape of its version 2 (`env`, `settings`, `headers`, `models`).
pub(crate) fn opencode_provider(provider: &str, env: &[(String, String)], cwd: &Path) -> Value {
    let folders: Vec<&Path> = cwd.ancestors().collect();
    let configs: Vec<Value> = opencode_configs_of(env, &folders).collect();
    let mut merged = Value::Object(Map::new());
    for config in configs.iter().rev() {
        let older = config["provider"][provider].as_object().map(from_opencode_1);
        let newer = config["providers"][provider].as_object().cloned();
        for entry in older.into_iter().chain(newer) {
            overlay(&mut merged, &Value::Object(entry));
        }
    }
    merged
}

/// A provider in the shape of OpenCode 1 in that of 2, which reads it so: `options` hold its settings, and its headers
/// and body among them.
fn from_opencode_1(provider: &Map<String, Value>) -> Map<String, Value> {
    let mut provider = provider.clone();
    if let Some(Value::Object(mut options)) = provider.remove("options") {
        for apart in ["headers", "body"] {
            provider.extend(options.remove_entry(apart));
        }
        provider.insert("settings".to_owned(), options.into());
    }
    provider
}

/// The variables OpenCode fills in anywhere in `settings` of its config (`{env:NAME}`).
/// <https://opencode.ai/docs/config#variables>
pub(crate) fn opencode_variables(settings: &Value) -> Vec<&str> {
    match settings {
        Value::String(text) => text.split("{env:").skip(1).filter_map(|part| Some(part.split_once('}')?.0)).collect(),
        Value::Array(items) => items.iter().flat_map(opencode_variables).collect(),
        Value::Object(fields) => fields.values().flat_map(opencode_variables).collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn yaml_file(path: &Path) -> Option<Value> {
    serde_saphyr::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// JSONC without its `//` and `/* */` comments, outside strings.
fn strip_comments(text: &str) -> String {
    let (mut out, mut chars) = (String::with_capacity(text.len()), text.chars().peekable());
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            match c {
                '\\' => out.extend(chars.next()),
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match (c, chars.peek()) {
            ('"', _) => {
                in_string = true;
                out.push(c);
            }
            ('/', Some('/')) => while chars.next_if(|&n| n != '\n').is_some() {},
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for n in chars.by_ref() {
                    if last == '*' && n == '/' {
                        break;
                    }
                    last = n;
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// JSON without the comma before a closing `}` or `]`, outside strings.
fn strip_trailing_commas(text: &str) -> String {
    let (mut out, mut chars) = (String::with_capacity(text.len()), text.chars());
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if !in_string
            && matches!(c, '}' | ']')
            && let Some(before) = out.trim_end().strip_suffix(',')
        {
            out.truncate(before.len());
        }
        out.push(c);
        match c {
            '"' => in_string = !in_string,
            '\\' if in_string => out.extend(chars.next()),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencodes_inline_config_wins_then_the_project_then_the_user() {
        let dir = std::env::temp_dir().join(format!("codync-agent-opencode-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("user/opencode")).expect("dir");
        std::fs::create_dir_all(dir.join("work/.opencode")).expect("dir");
        let work = dir.join("work");
        let user = ("XDG_CONFIG_HOME".to_owned(), dir.join("user").to_string_lossy().into_owned());
        let first = |env: &[(String, String)]| opencode_configs(env, Some(&work)).next().map(|c| c["at"].clone());
        std::fs::write(dir.join("user/opencode/opencode.json"), r#"{"at": "user"}"#).expect("write");
        assert_eq!(first(std::slice::from_ref(&user)), Some("user".into()));
        std::fs::write(work.join("opencode.json"), r#"{"at": "project"}"#).expect("write");
        assert_eq!(first(std::slice::from_ref(&user)), Some("project".into()));
        std::fs::write(work.join(".opencode/opencode.jsonc"), "{\"at\": \"folder\" // its own\n}").expect("write");
        assert_eq!(first(std::slice::from_ref(&user)), Some("folder".into()));
        let inline = (OPENCODE_CONFIG_CONTENT.to_owned(), r#"{"at": "inline"}"#.to_owned());
        assert_eq!(first(&[user, inline]), Some("inline".into()));
        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn comments_go_but_strings_stay() {
        assert_eq!(strip_comments("{\"a\": \"//x\" /* c */ } // end"), "{\"a\": \"//x\"  } ");
    }

    #[test]
    fn a_trailing_comma_is_fine_in_opencodes_config_alone() {
        let config = r#"{
            "a": [1, 2, /* the last */], // as in its guide
            "b": { "c": "\\\",}", },
        }"#;
        assert_eq!(opencode_json(config), Some(serde_json::json!({"a": [1, 2], "b": {"c": "\\\",}"}})));
        assert_eq!(parse_json(config), None, "another agent may refuse it");
        assert_eq!(opencode_json("[1 2,]"), None);
    }
}

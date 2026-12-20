//! Reading what the user set in an agent's own config files: a missing or unreadable file reads as unset, which
//! leaves the agent's default.

use serde_json::Value;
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

/// Changes OpenCode's inline config for a process started with `env` by `change`, starting from what the process
/// would have had (from `env`, else this one's, JSONC as OpenCode reads it), or an empty object. An inline config
/// that isn't a JSON object is left as it is: OpenCode would reject it anyway.
pub(crate) fn merge_opencode_config(env: &mut Vec<(String, String)>, change: impl FnOnce(&mut Value)) {
    let theirs = env.iter().find(|(k, _)| k == OPENCODE_CONFIG_CONTENT).map(|(_, v)| v.clone());
    let theirs = theirs.or_else(|| std::env::var(OPENCODE_CONFIG_CONTENT).ok()).filter(|c| !c.trim().is_empty());
    let mut config = match theirs {
        None => Value::Object(serde_json::Map::new()),
        Some(c) => match json_text(&c) {
            Some(config @ Value::Object(_)) => config,
            _ => return,
        },
    };
    change(&mut config);
    set(env, OPENCODE_CONFIG_CONTENT, config.to_string());
}

/// A JSON (or JSONC) settings file; none when it's missing or unreadable, which leaves the agent's default.
pub(crate) fn json_file(path: &Path) -> Option<Value> {
    json_text(&std::fs::read_to_string(path).ok()?)
}

fn json_text(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok().or_else(|| serde_json::from_str(&strip_comments(text)).ok())
}

/// OpenCode's inline config variable, above every file.
pub(crate) const OPENCODE_CONFIG_CONTENT: &str = "OPENCODE_CONFIG_CONTENT";

/// OpenCode's configs for a process started with `env` in `cwd`, the one that wins first: the inline
/// `OPENCODE_CONFIG_CONTENT`, the project's `.opencode` folder, its `opencode.json(c)`, the `OPENCODE_CONFIG` file,
/// then the user's. <https://opencode.ai/docs/config/#precedence-order>
pub(crate) fn opencode_configs(env: &[(String, String)], cwd: &Path) -> impl Iterator<Item = Value> {
    let inline = env.iter().find(|(k, _)| k == OPENCODE_CONFIG_CONTENT).map(|(_, v)| v.clone());
    let inline = inline.or_else(|| std::env::var(OPENCODE_CONFIG_CONTENT).ok()).and_then(|c| json_text(&c));
    let project = [".opencode/opencode.jsonc", ".opencode/opencode.json", "opencode.jsonc", "opencode.json"];
    let user = var(env, "XDG_CONFIG_HOME").or_else(|| Some(dirs::home_dir()?.join(".config")));
    let files: Vec<PathBuf> = project
        .map(|f| cwd.join(f))
        .into_iter()
        .chain(var(env, "OPENCODE_CONFIG"))
        .chain(user.into_iter().flat_map(|d| [d.join("opencode/opencode.jsonc"), d.join("opencode/opencode.json")]))
        .collect();
    inline.into_iter().chain(files.into_iter().filter_map(|f| json_file(&f)))
}

/// oh-my-pi's overlay files, above its other configs.
pub(crate) const OMP_OVERLAY: &str = "PI_CONFIG_FILES";

/// oh-my-pi's configs for a process started with `env` in `cwd`: the user's own overlays, which rank above the rest,
/// the global one, then the project's `.omp` folder's.
pub(crate) fn omp_configs(env: &[(String, String)], cwd: &Path) -> impl Iterator<Item = Value> {
    let overlays = var(env, OMP_OVERLAY).map(|v| std::env::split_paths(&v).collect::<Vec<_>>());
    let global = var(env, "PI_CODING_AGENT_DIR").or_else(|| Some(dirs::home_dir()?.join(".omp").join("agent")));
    let files: Vec<PathBuf> = overlays
        .into_iter()
        .flatten()
        .chain(global.into_iter().flat_map(|d| [d.join("config.yml"), d.join("config.yaml")]))
        .chain([cwd.join(".omp").join("config.yml"), cwd.join(".omp").join("config.yaml")])
        .collect();
    files.into_iter().filter_map(|f| yaml_file(&f))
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
        let first = |env: &[(String, String)]| opencode_configs(env, &work).next().map(|c| c["at"].clone());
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
}

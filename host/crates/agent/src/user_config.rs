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

/// A JSON (or JSONC) settings file; none when it's missing or unreadable, which leaves the agent's default.
pub(crate) fn json_file(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok().or_else(|| serde_json::from_str(&strip_comments(&text)).ok())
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
    fn comments_go_but_strings_stay() {
        assert_eq!(strip_comments("{\"a\": \"//x\" /* c */ } // end"), "{\"a\": \"//x\"  } ");
    }
}

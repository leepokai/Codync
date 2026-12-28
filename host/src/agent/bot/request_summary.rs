//! What a tool request did, on the one line its answered card folds to (`summary` on the card): the agent's own words
//! for it, else a sentence of Codync's from the file or page it is about, else its command, shortened. And, once the
//! call it allowed has failed, that it did and why (`failed`, `error`).

use serde::Serialize;
use serde_json::Value;

/// Where agents put their own words for a call, among its arguments: Antigravity on every call, Claude Code on a command.
/// Any other tool's `description` is what it is asked to write, not words about it.
const NOTES: [(&str, Option<&str>); 2] = [("toolSummary", None), ("description", Some("execute"))];
/// The most of a line, in characters.
const LONGEST: usize = 200;
/// The most of a failed call's output its card keeps, in bytes: its end, where the error is.
const ERROR: usize = 2000;

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "text")]
enum Summary {
    /// The agent's own words, shown as they are.
    Note(String),
    /// A sentence of Codync's, which every client translates through its `{token}` phrases.
    Phrase(String),
    /// The command, shortened: the whole one is on the card.
    Code(String),
}

/// Writes `summary` on a request's card whose other parts are complete. A call the host already has a sentence for
/// (`tool`) and a card with none of these keep their title. The agent's words then leave the arguments for the request's
/// own text (`detail`), where apps that don't know `summary` read them, and the others what the line shortens.
pub(super) fn write(card: &mut Value) {
    if !card["tool"].is_null() {
        return;
    }
    let Some(summary) = file(card).or_else(|| note(card)).or_else(|| page(card)).or_else(|| code(card)) else {
        return;
    };
    card["summary"] = serde_json::to_value(&summary).expect("a summary is plain strings");
}

/// The files a change touches.
fn file(card: &Value) -> Option<Summary> {
    let verb = match card["toolKind"].as_str() {
        Some("edit") => "Edit",
        Some("delete") => "Delete",
        _ => return None,
    };
    let mut paths: Vec<&str> =
        card["diffs"].as_array().into_iter().flatten().filter_map(|diff| diff["path"].as_str()).collect();
    paths.dedup();
    let words = match paths[..] {
        [] => format!("{verb} {}", last(argument(&card["arguments"], &["file_path", "path"])?)),
        [path] => format!("{verb} {}", last(path)),
        _ => format!("Change {} files", paths.len()),
    };
    Some(Summary::Phrase(words))
}

fn note(card: &mut Value) -> Option<Summary> {
    let said = |part: &str, key: &str| card[part][key].as_str().map(str::trim).filter(|words| !words.is_empty());
    // Words the request's own text repeats are in `detail` and the step's `input` alone.
    let (key, words) = NOTES
        .into_iter()
        .filter(|(_, kind)| kind.is_none_or(|kind| card["toolKind"] == kind))
        .find_map(|(key, _)| Some((key, said("arguments", key).or_else(|| said("input", key))?)))?;
    let words = words.to_owned();
    // A text that says something else keeps its place, and the words theirs.
    if card["detail"].as_str().is_none_or(|text| text.trim().is_empty())
        && card["arguments"].as_object_mut().is_some_and(|arguments| arguments.remove(key).is_some())
    {
        card["detail"] = words.as_str().into();
    }
    Some(Summary::Note(one_line(&words)))
}

/// The page or file a call reads.
fn page(card: &Value) -> Option<Summary> {
    let arguments = &card["arguments"];
    let name = match card["toolKind"].as_str() {
        Some("fetch") => {
            let url = argument(arguments, &["url"])?;
            let bare = url.split_once("://").map_or(url, |(_, rest)| rest);
            bare.split(['?', '#']).next()?.trim_end_matches('/')
        }
        Some("read") => last(argument(arguments, &["file_path", "path"])?),
        _ => return None,
    };
    Some(Summary::Phrase(format!("Read {}", one_line(name))))
}

/// A command without where it starts (`cd … &&`), its long paths as their last part.
fn code(card: &Value) -> Option<Summary> {
    let command = card["command"].as_str()?;
    let mut lines = command.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.find(|line| !sets_up(line)).or_else(|| command.lines().find(|line| !line.trim().is_empty()))?;
    let first = first.trim();
    let bare = first.split_once("&&").filter(|(start, _)| sets_up(start)).map_or(first, |(_, rest)| rest.trim());
    let words = bare.split_whitespace().map(short_word).collect::<Vec<_>>().join(" ");
    let more = if lines.next().is_some() { " …" } else { "" };
    Some(Summary::Code(format!("{}{more}", one_line(&words))))
}

/// Whether a part of a script only says where or how the rest runs.
fn sets_up(part: &str) -> bool {
    let part = part.trim();
    part.starts_with("cd ") && !part.contains("&&") || part.starts_with("set -") || part.starts_with('#')
}

/// A word that is an absolute path, alone or after `--option=`, as the path's last part.
fn short_word(word: &str) -> String {
    let (option, value) = match word.split_once('=') {
        Some((option, value)) if option.starts_with('-') => (format!("{option}="), value),
        _ => (String::new(), word),
    };
    let quote = value.chars().next().filter(|c| matches!(c, '\'' | '"')).map(String::from).unwrap_or_default();
    let path = &value[quote.len()..];
    if !(path.starts_with('/') || path.starts_with("~/")) || path.starts_with("/dev/") {
        return word.to_owned();
    }
    format!("{option}{quote}{}", last(path))
}

/// A path's last part, with the slash that ends a folder's.
fn last(path: &str) -> &str {
    let bare = path.trim_end_matches(['/', '\\']);
    let start = bare.rfind(['/', '\\']).map_or(0, |at| at + 1);
    if start == bare.len() { path } else { &path[start..] }
}

fn argument<'a>(arguments: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|key| arguments[*key].as_str()).filter(|value| !value.trim().is_empty())
}

fn one_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

/// The end of what a call returned, where the error is.
pub(super) fn end(output: &str) -> String {
    let output = output.trim();
    let from = output.ceil_char_boundary(output.len().saturating_sub(ERROR));
    let end = &output[from..];
    if from == 0 {
        return end.to_owned();
    }
    // From the start of a line, when there is one to start from.
    format!("…\n{}", end.split_once('\n').map_or(end, |(_, rest)| rest))
}

/// What the card of a call that failed gains: that it did, and the [`end`] of what the call returned.
pub(super) fn failed(card: &mut Value, end: &str) {
    card["failed"] = true.into();
    if !end.is_empty() {
        card["error"] = end.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn summary(mut card: Value) -> Value {
        write(&mut card);
        card["summary"].take()
    }

    #[test]
    fn the_agents_own_words_say_what_a_command_did_and_leave_the_arguments() {
        for (key, _) in NOTES {
            let mut card = json!({"toolKind": "execute", "command": "python3 x.py", "arguments": {key: "Restart the\n watch", "timeout": 5}});
            write(&mut card);
            assert_eq!(card["summary"], json!({"kind": "note", "text": "Restart the watch"}), "{key}");
            assert_eq!(card["arguments"], json!({"timeout": 5}));
            assert_eq!(card["detail"], "Restart the\n watch", "whole, where older apps read it");
        }
        let mut alone = json!({"toolKind": "execute", "command": "ls", "arguments": {"description": "List it"}});
        write(&mut alone);
        assert_eq!(alone["arguments"], json!({}), "set, so no app falls back to the step's input");
        let repeated = summary(json!({"toolKind": "execute", "command": "ls", "arguments": {}, "detail": "List it",
            "input": {"description": "List it"}}));
        assert_eq!(repeated["text"], "List it", "words the request's own text says too");
    }

    #[test]
    fn a_waiting_card_keeps_the_agents_words_whole_whatever_the_line_shortens() {
        let long = "word ".repeat(100);
        let mut card =
            json!({"toolKind": "execute", "command": "ls", "arguments": {"description": long}, "detail": ""});
        write(&mut card);
        assert!(card["summary"]["text"].as_str().expect("a note").ends_with('…'));
        assert_eq!(card["detail"], long.trim());
        let arguments = json!({"description": "List it"});
        let mut other =
            json!({"toolKind": "execute", "command": "ls", "arguments": arguments, "detail": "Runs in /srv"});
        write(&mut other);
        assert_eq!((&other["arguments"], &other["detail"]), (&arguments, &json!("Runs in /srv")), "nothing lost");
    }

    #[test]
    fn a_command_without_words_reads_short_with_its_paths_as_their_names() {
        let code = |command: &str| summary(json!({"toolKind": "execute", "command": command}))["text"].clone();
        assert_eq!(
            code("python3 -B /srv/harbor-app/tools/watch.py --repo sam/harbor-app --log=/srv/harbor-app/gate.log"),
            "python3 -B watch.py --repo sam/harbor-app --log=gate.log"
        );
        assert_eq!(code("cd /srv/harbor-app && npm test"), "npm test");
        assert_eq!(code("set -euo pipefail\ncd /srv/app\nnpm ci\nnpm test"), "npm ci …");
        assert_eq!(code("cat '/srv/a/notes.txt' > /dev/null"), "cat 'notes.txt' > /dev/null");
        assert_eq!(code("cd /srv/app"), "cd app");
        assert_eq!(code("ls ~/projects/"), "ls projects/");
        assert_eq!(code(&"x".repeat(500)).as_str().expect("text").chars().count(), LONGEST + 1);
    }

    #[test]
    fn a_change_and_a_page_read_as_sentences_of_their_names() {
        let diff = |path: &str| json!({"path": path});
        let edit =
            |diffs: Value| summary(json!({"toolKind": "edit", "diffs": diffs, "arguments": {"description": "x"}}));
        assert_eq!(edit(json!([diff("/srv/docs/notes.md")])), json!({"kind": "phrase", "text": "Edit notes.md"}));
        assert_eq!(edit(json!([diff("/a"), diff("/b")]))["text"], "Change 2 files");
        let fetch = json!({"toolKind": "fetch", "arguments": {"url": "https://example.com/changelog/?a=1"}});
        assert_eq!(summary(fetch), json!({"kind": "phrase", "text": "Read example.com/changelog"}));
        let read = json!({"toolKind": "read", "arguments": {"file_path": "/srv/docs/notes.md"}});
        assert_eq!(summary(read)["text"], "Read notes.md");
    }

    #[test]
    fn what_another_tool_is_asked_to_write_stays_an_argument() {
        let arguments = json!({"title": "Relay times out", "description": "Every night at two"});
        let mut card = json!({"title": "create_issue", "toolKind": "other", "arguments": arguments});
        write(&mut card);
        assert_eq!((&card["summary"], &card["arguments"]), (&Value::Null, &arguments));
        let said = json!({"toolKind": "other", "arguments": {"toolSummary": "File the issue"}});
        assert_eq!(summary(said), json!({"kind": "note", "text": "File the issue"}));
    }

    #[test]
    fn a_labeled_call_and_a_bare_request_keep_their_title() {
        let labeled =
            json!({"tool": {"title": "Tracker · Create issue"}, "arguments": {"description": "Relay test times out"}});
        assert!(summary(labeled).is_null());
        assert!(summary(json!({"title": "Do it", "toolKind": "other"})).is_null());
    }

    #[test]
    fn a_failed_calls_card_keeps_the_end_of_its_output() {
        let mut card = json!({"status": "answered"});
        failed(&mut card, &end("Exit code 1\nconnection refused\n"));
        assert_eq!((&card["failed"], &card["error"]), (&json!(true), &json!("Exit code 1\nconnection refused")));
        failed(&mut card, &end(&format!("{}the error", "a line\n".repeat(1000))));
        let error = card["error"].as_str().expect("an error");
        assert!(
            error.starts_with("…\na line\n") && error.ends_with("the error") && error.len() < ERROR + 10,
            "{error}"
        );
        let mut silent = json!({});
        failed(&mut silent, &end(""));
        assert_eq!(silent, json!({"failed": true}));
    }
}

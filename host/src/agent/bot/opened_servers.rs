//! The MCP server set each session opened with, kept in `kv` as `context.servers.<bot>.<session>`: each server's
//! name and, for Codync's own, its arguments, never a port or a token. An agent stopped while its session's cache
//! still holds (its idle stop, a crash, a host restart) reopens with that set, so the tool list the cache holds stays
//! as it was; a server added since waits for the conversation to be folded in (a set that differs from the current one
//! is a warm patch to fold, `Actor::waiting_patches`), and one taken away never comes back
//! ([warm reopen](../../../../docs/plans/cold-rebase.md#the-rule)). A rebase forgets the session's record, so it
//! reopens with the current set and records that ([`forget_session`]).

use crate::store::Store;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One server of a session's opening.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(super) struct Opened {
    name: String,
    /// Codync's own server's arguments (`codync-host mcp …`) up to a project command's `--`, without `--port`: the
    /// project's own command after it is read from its `.mcp.json` as it is now, which may hold its secrets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    args: Vec<String>,
}

fn key(bot: &str, session: &str) -> String {
    format!("context.servers.{bot}.{session}")
}

/// The path Codync's own servers run (`command` of each), as [`of`] and [`keep`] compare it; empty when unknown.
pub(super) fn own_exe() -> String {
    std::env::current_exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The `--port` flag every Codync server takes (`mcp::acp_server`).
const PORT: &str = "--port";

/// What `servers` (the session's `mcpServers`, before any rename) records, where `exe` runs Codync's own.
pub(super) fn of(servers: &Value, exe: &str) -> Vec<Opened> {
    let servers = servers.as_array().map(Vec::as_slice).unwrap_or_default();
    servers
        .iter()
        .filter_map(|s| {
            let name = s["name"].as_str()?.to_owned();
            let own = s["command"].as_str() == Some(exe);
            let args = if own { own_args(s) } else { Vec::new() };
            Some(Opened { name, args })
        })
        .collect()
}

/// The names of `opened`.
pub(super) fn names(opened: &[Opened]) -> Vec<String> {
    opened.iter().map(|o| o.name.clone()).collect()
}

/// A Codync server's arguments up to `--`, without its port.
fn own_args(server: &Value) -> Vec<String> {
    let args = server["args"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut out = Vec::new();
    let mut words = args.iter().filter_map(Value::as_str).take_while(|a| *a != "--");
    while let Some(word) = words.next() {
        if word == PORT {
            words.next();
        } else {
            out.push(word.to_owned());
        }
    }
    out
}

pub(super) fn save(store: &Store, bot: &str, session: &str, opened: &[Opened]) {
    let saved =
        serde_json::to_string(opened).map_err(anyhow::Error::from).and_then(|v| store.kv_set(&key(bot, session), &v));
    if let Err(error) = saved {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't record the servers a session opened with");
    }
}

/// Every session of `bot` opens next with the servers as they are now: a change that must reach them (a connector
/// turned off, one the bot asked for) holds even with no process to restart, or across a host restart.
pub(super) fn forget(store: &Store, bot: &str) {
    for k in store.kv_prefix(&key(bot, "")) {
        forget_key(store, bot, &k);
    }
}

/// A rebase or a retry with the current servers forgets only this session's opening.
pub(super) fn forget_session(store: &Store, bot: &str, session: &str) {
    forget_key(store, bot, &key(bot, session));
}

fn forget_key(store: &Store, bot: &str, key: &str) {
    if let Err(error) = store.kv_delete(key) {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't forget the servers a session opened with");
    }
}

pub(super) fn load(store: &Store, bot: &str, session: &str) -> Option<Vec<Opened>> {
    store.kv_get(&key(bot, session)).and_then(|v| serde_json::from_str(&v).ok())
}

/// What a session of chat `from` `opened` with, for a fork of it in chat `to`: Codync's own servers take whose session
/// they serve from their arguments, so a fork's must name the fork's own chat, never its source's.
pub(super) fn for_chat(mut opened: Vec<Opened>, from: &str, to: &str) -> Vec<Opened> {
    for server in &mut opened {
        if let Some(bot) = server.args.iter().position(|arg| arg == "--bot").and_then(|i| server.args.get_mut(i + 1))
            && bot.as_str() == from
        {
            to.clone_into(bot);
        }
    }
    opened
}

/// Whether every server a session `opened` with is still among `current`: else its tool list changes on a reopen
/// whatever is sent, and it reopens with `current` as it is.
pub(super) fn all_in(current: &Value, opened: &[Opened]) -> bool {
    let current = current.as_array().map(Vec::as_slice).unwrap_or_default();
    opened.iter().all(|o| current.iter().any(|s| s["name"].as_str() == Some(o.name.as_str())))
}

/// `current` (the servers as they are now, fresh ports and tokens) kept to the set a session `opened` with: only the
/// servers it had, Codync's own with the arguments it had. A server it had that isn't in `current` stays out: a
/// connector turned off, a server taken away, never comes back ([`all_in`] sends `current` itself then).
pub(super) fn keep(current: &mut Value, opened: &[Opened], exe: &str) {
    let Some(list) = current.as_array_mut() else { return };
    list.retain(|s| opened.iter().any(|o| s["name"].as_str() == Some(o.name.as_str())));
    for server in list.iter_mut().filter(|s| s["command"].as_str() == Some(exe)) {
        let Some(had) = opened.iter().find(|o| server["name"].as_str() == Some(o.name.as_str())) else { continue };
        if had.args.is_empty() || own_args(server) == had.args {
            continue;
        }
        let args = server["args"].as_array().cloned().unwrap_or_default();
        let port = args.iter().skip_while(|a| a.as_str() != Some(PORT)).nth(1).cloned();
        let tail = args.iter().skip_while(|a| a.as_str() != Some("--")).cloned();
        let mut rebuilt: Vec<Value> = had.args.iter().map(|a| Value::from(a.as_str())).collect();
        if let Some(port) = port {
            rebuilt.extend([Value::from(PORT), port]);
        }
        rebuilt.extend(tail);
        // Kept by another version, whose server took a flag this one's doesn't: it wouldn't start at all.
        if !crate::takes_args(rebuilt.iter().filter_map(Value::as_str)) {
            continue;
        }
        server["args"] = Value::Array(rebuilt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const EXE: &str = "/opt/codync-host";

    fn own(name: &str, args: &[&str], port: u16) -> Value {
        let port = port.to_string();
        let args: Vec<&str> = ["mcp"].into_iter().chain(args.iter().copied()).chain(["--port", &port]).collect();
        json!({"name": name, "command": EXE, "args": args, "env": [{"name": "TOKEN", "value": "secret"}]})
    }

    #[test]
    fn a_record_holds_names_and_codyncs_own_arguments_never_ports_or_tokens() {
        let project = json!({"name": "db", "command": EXE,
            "args": ["mcp", "project", "--bot", "b", "--port", "4000", "--dir", "/p", "--", "db-server", "--key", "k"]});
        let http = json!({"type": "http", "name": "web", "url": "https://x/?token=t", "headers": []});
        let servers = json!([own("chat", &["chat", "--bot", "b", "--lead"], 4000), project, http]);
        let opened = of(&servers, EXE);
        let text = serde_json::to_string(&opened).expect("json");
        assert!(!text.contains("4000") && !text.contains("secret") && !text.contains("token"), "{text}");
        assert!(!text.contains("db-server") && !text.contains("\"k\""), "the project's own command stays out: {text}");
        assert_eq!(names(&opened), ["chat", "db", "web"]);
    }

    #[test]
    fn a_warm_reopen_sends_the_set_the_session_opened_with_on_fresh_ports() {
        let opened =
            of(&json!([own("chat", &["chat", "--bot", "b", "--lead"], 4000), own("gh", &["remote"], 4000)]), EXE);
        // Since then: the lead role went, a connector came, another went.
        let mut now = json!([own("chat", &["chat", "--bot", "b"], 5000), own("linear", &["remote"], 5000)]);
        keep(&mut now, &opened, EXE);
        assert_eq!(now.as_array().map(Vec::len), Some(1), "the new one waits, the one turned off stays off: {now}");
        assert_eq!(now[0]["args"], json!(["mcp", "chat", "--bot", "b", "--lead", "--port", "5000"]));
        assert_eq!(now[0]["env"][0]["value"], "secret", "its token as it is now");
    }

    #[test]
    fn arguments_this_version_no_longer_takes_give_way_to_the_current_ones() {
        let opened = of(&json!([own("chat", &["chat", "--bot", "b", "--gone"], 4000)]), EXE);
        let mut now = json!([own("chat", &["chat", "--bot", "b"], 5000)]);
        keep(&mut now, &opened, EXE);
        assert_eq!(now[0]["args"], json!(["mcp", "chat", "--bot", "b", "--port", "5000"]));
    }

    #[test]
    fn a_fork_lists_what_its_source_opened_with_as_its_own_chat() {
        let opened = of(
            &json!([
                own("chat", &["chat", "--bot", "b"], 4000),
                own("b", &["local", "--connector", "b", "--bot", "b"], 4000)
            ]),
            EXE,
        );
        let mut now = json!([
            own("chat", &["chat", "--bot", "t"], 5000),
            own("b", &["local", "--connector", "b", "--bot", "t"], 5000),
            own("linear", &["remote", "--connector", "linear"], 5000),
        ]);
        keep(&mut now, &for_chat(opened, "b", "t"), EXE);
        assert_eq!(now.as_array().map(Vec::len), Some(2), "one turned on since waits for both alike: {now}");
        assert_eq!(now[0]["args"], json!(["mcp", "chat", "--bot", "t", "--port", "5000"]), "never as its source");
        assert_eq!(
            now[1]["args"],
            json!(["mcp", "local", "--connector", "b", "--bot", "t", "--port", "5000"]),
            "the connector id stays as it was"
        );
    }

    #[test]
    fn a_project_server_keeps_its_own_command_as_it_is_now() {
        let at = |port: &str, own: &str| {
            json!({"name": "db", "command": EXE,
                "args": ["mcp", "project", "--bot", "b", "--name", own, "--port", port, "--dir", "/p", "--", "db-server", "--new"]})
        };
        let opened = of(&json!([at("4000", "db")]), EXE);
        let mut now = json!([at("5000", "db2")]);
        keep(&mut now, &opened, EXE);
        assert_eq!(
            now[0]["args"],
            json!([
                "mcp",
                "project",
                "--bot",
                "b",
                "--name",
                "db",
                "--dir",
                "/p",
                "--port",
                "5000",
                "--",
                "db-server",
                "--new"
            ])
        );
    }
}

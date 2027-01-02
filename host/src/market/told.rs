//! What a session knows of the bot's connectors: the ones it opened with, and what it heard since. A connector turned
//! on, paused or back while the session's cache is warm reaches it as a `<warm_patch kind="connectors">` on its next
//! message, and its tools come once that cache is gone; until then the session's tool list stays as the cache holds it
//! ([warm patch](../../../docs/architecture/agent-prompt-and-cache.md#5-warm-patch)). An agent that restarts
//! into the session with the current servers opens with them ([`opened`]), so it hears nothing: on an agent that defers
//! its MCP tools (Claude Code), the agent's own notice of new tools says it ([a tool
//! given](../../../docs/features/context-and-memory/changes-in-a-session.md#a-tool-given)).

use super::Connector;
use crate::prompt::PatchKind;
use crate::remote_work::notice::Due;
use crate::store::Store;
use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Where a connector stands for a session.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Its tools are in the session's servers (or would be in a new session's).
    On,
    /// It kept failing to start, so sessions go without it for a while (`unavailable::paused_now`).
    Paused,
}

/// One connector as a session knows it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Known {
    id: String,
    name: String,
    state: State,
}

fn opened_key(bot: &str, session: &str) -> String {
    format!("connectors.opened.{bot}.{session}")
}

fn heard_key(bot: &str, session: &str) -> String {
    format!("connectors.heard.{bot}.{session}")
}

fn asked_key(bot: &str, id: &str) -> String {
    format!("connectors.asked.{bot}.{id}")
}

/// The bot's connectors among `enabled` (none for a session that gets no connectors), each with what `state` says
/// of it; one it leaves out (`None`) isn't listed.
fn listed(store: &Store, enabled: &[String], state: impl Fn(&Connector) -> Option<State>) -> Vec<Known> {
    if enabled.is_empty() {
        return Vec::new();
    }
    let all = super::connectors(store).unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the connectors a session knows");
        Vec::new()
    });
    let mut known: Vec<Known> = all
        .iter()
        .filter(|c| enabled.contains(&c.id))
        .filter_map(|c| state(c).map(|state| Known { id: c.id.clone(), name: c.name.clone(), state }))
        .collect();
    known.sort_by(|a, b| a.id.cmp(&b.id));
    known
}

/// The connectors a new session would get now: each one turned on for the bot that can run here, or paused.
fn now(store: &Store, enabled: &[String]) -> Vec<Known> {
    listed(store, enabled, |c| {
        if super::unavailable::paused_now(&c.id) {
            Some(State::Paused)
        } else if super::unavailable::missing(c) || c.oauth.as_ref().is_some_and(|o| !o.signed_in()) {
            None
        } else {
            Some(State::On)
        }
    })
}

fn read(store: &Store, key: &str) -> Option<Vec<Known>> {
    store.kv_get(key).and_then(|v| serde_json::from_str(&v).ok())
}

fn write(store: &Store, key: &str, known: &[Known]) {
    let saved = serde_json::to_string(known).map_err(anyhow::Error::from).and_then(|v| store.kv_set(key, &v));
    if let Err(error) = saved {
        tracing::warn!(error = format!("{error:#}"), "couldn't keep what a session knows of its connectors");
    }
}

/// Session `session` of `bot` opened (or reopened) with the servers named `sent` (their names before any rename):
/// what it knows of its connectors starts over from them.
pub fn opened(store: &Store, bot: &str, session: &str, enabled: &[String], sent: &[String]) {
    let known = listed(store, enabled, |c| {
        if sent.contains(&c.id) {
            Some(State::On)
        } else {
            super::unavailable::paused_now(&c.id).then_some(State::Paused)
        }
    });
    write(store, &opened_key(bot, session), &known);
    write(store, &heard_key(bot, session), &known);
    for k in known.iter().filter(|k| k.state == State::On) {
        drop_key(store, &asked_key(bot, &k.id));
    }
}

/// Whether session `session` of `bot` opened with the tools of connector `id`. One with no record (opened before this
/// was kept) is taken to have them.
pub(super) fn has_tools(store: &Store, bot: &str, session: &str, id: &str) -> bool {
    let opened = read(store, &opened_key(bot, session));
    opened.is_none_or(|opened| opened.iter().any(|k| k.id == id && k.state == State::On))
}

/// What `bot` asks for the tools of connector `id` under: the same until a session opens with them ([`opened`]). Not the
/// session it asks in, since an agent that can't reopen one is in a new one after each restart.
pub(super) fn ask(store: &Store, bot: &str, id: &str) -> Result<String> {
    let key = asked_key(bot, id);
    if let Some(ask) = store.kv_get(&key) {
        return Ok(ask);
    }
    let ask = uuid::Uuid::new_v4().to_string();
    store.kv_set(&key, &ask)?;
    Ok(ask)
}

/// The warm patch session `session` is owed, if its connectors changed since it heard of them. A session with no
/// record (opened before this was kept) hears nothing until it opens again.
pub fn due(store: &Store, bot: &str, session: &str, enabled: &[String]) -> Option<Due> {
    let heard = read(store, &heard_key(bot, session))?;
    let opened = read(store, &opened_key(bot, session)).unwrap_or_default();
    let now = now(store, enabled);
    if heard == now {
        return None;
    }
    let lines = changes(&opened, &heard, &now);
    if lines.is_empty() {
        return None;
    }
    // Connector names are the user's words.
    let text = PatchKind::Connectors.element().ours("Your connectors changed:").data(&lines.join("\n")).to_string();
    Some(Due { text, key: heard_key(bot, session), told: serde_json::to_string(&now).ok()? })
}

/// Session `session` of `bot` is to reopen with the servers as they are then (the rebase): it hears nothing of its
/// connectors until it does ([`opened`]).
pub fn forget(store: &Store, bot: &str, session: &str) {
    for key in [opened_key(bot, session), heard_key(bot, session)] {
        drop_key(store, &key);
    }
}

fn drop_key(store: &Store, key: &str) {
    if let Err(error) = store.kv_delete(key) {
        tracing::warn!(error = format!("{error:#}"), "couldn't forget what a session knew of its connectors");
    }
}

/// A compaction may have dropped the patches: the session knows what it opened with, and hears the rest again.
pub fn compacted(store: &Store, bot: &str, session: &str) {
    if let Some(opened) = read(store, &opened_key(bot, session)) {
        write(store, &heard_key(bot, session), &opened);
    }
}

/// What changed from `heard` to `now`, for a session that opened with `opened`.
fn changes(opened: &[Known], heard: &[Known], now: &[Known]) -> Vec<String> {
    const LATER: &str = "its tools join your tool list later, once this conversation has been quiet a while";
    let find = |list: &[Known], id: &str| list.iter().find(|k| k.id == id).map(|k| k.state);
    let mut lines = Vec::new();
    for k in now {
        let has_tools = find(opened, &k.id) == Some(State::On);
        let line = match (find(heard, &k.id), k.state, has_tools) {
            (before, now, _) if before == Some(now) => continue,
            (_, State::Paused, _) => {
                format!("- {} is paused: it kept failing to start, so its tools won't answer for now.", k.name)
            }
            (Some(State::Paused), State::On, true) => format!("- {} works again.", k.name),
            (Some(State::Paused), State::On, false) => format!("- {} is back; {LATER}.", k.name),
            (_, State::On, true) => format!("- {} is on again.", k.name),
            (_, State::On, false) => format!("- {} is on; {LATER}.", k.name),
        };
        lines.push(line);
    }
    for gone in heard.iter().filter(|h| find(now, &h.id).is_none()) {
        lines.push(format!("- {} is off for you now: don't use its tools.", gone.name));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(id: &str, state: State) -> Known {
        Known { id: id.into(), name: id.to_uppercase(), state }
    }

    #[test]
    fn a_connector_turned_on_while_warm_says_its_tools_come_later() {
        let opened = [known("gh", State::On)];
        let now = [known("gh", State::On), known("linear", State::On)];
        assert_eq!(
            changes(&opened, &opened, &now),
            ["- LINEAR is on; its tools join your tool list later, once this conversation has been quiet a while."]
        );
        // Off and on again before the session heard: its tools never left.
        assert_eq!(changes(&opened, &[], &opened), ["- GH is on again."]);
    }

    #[test]
    fn a_paused_connector_and_its_return_are_told() {
        let opened = [known("gh", State::On)];
        let paused = [known("gh", State::Paused)];
        assert!(changes(&opened, &opened, &paused)[0].contains("GH is paused"));
        assert_eq!(changes(&opened, &paused, &opened), ["- GH works again."]);
        // Opened while it was paused: its tools aren't there yet.
        assert_eq!(
            changes(&paused, &paused, &opened),
            ["- GH is back; its tools join your tool list later, once this conversation has been quiet a while."]
        );
    }

    #[test]
    fn a_connector_gone_is_told_off() {
        let opened = [known("gh", State::On)];
        assert_eq!(changes(&opened, &opened, &[]), ["- GH is off for you now: don't use its tools."]);
        assert_eq!(changes(&opened, &opened, &opened), [] as [String; 0]);
    }

    #[test]
    fn a_session_hears_a_change_once_and_again_after_a_compaction() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("store");
        let connector = |id: &str| -> Connector {
            serde_json::from_value(serde_json::json!({"id": id, "name": id, "url": "https://example.com/mcp"}))
                .expect("connector")
        };
        super::super::save_connectors(&store, &[connector("gh"), connector("linear")]).expect("save");
        let enabled = ["gh".to_owned()];
        assert!(due(&store, "b", "s", &enabled).is_none(), "nothing kept, nothing said");
        opened(&store, "b", "s", &enabled, &["gh".into(), "chat".into()]);
        assert!(due(&store, "b", "s", &enabled).is_none(), "it opened with them");
        let both = ["gh".to_owned(), "linear".to_owned()];
        let owed = due(&store, "b", "s", &both).expect("linear turned on");
        let open = format!("<{} kind=\"connectors\">", crate::prompt::Tag::WarmPatch.name());
        assert!(owed.text.starts_with(&open), "{}", owed.text);
        assert!(owed.text.contains("linear is on; its tools join your tool list later"), "{}", owed.text);
        crate::remote_work::notice::mark_told(&store, &owed.key, &owed.told);
        assert!(due(&store, "b", "s", &both).is_none(), "said once");
        compacted(&store, "b", "s");
        assert!(due(&store, "b", "s", &both).is_some(), "said again after a compaction");
        // Restarted into the session with the current servers: nothing to say.
        opened(&store, "b", "s", &both, &["gh".into(), "linear".into()]);
        assert!(due(&store, "b", "s", &both).is_none());
        // Rebased: until its next start sends the servers, it is owed nothing.
        let none: [String; 0] = [];
        forget(&store, "b", "s");
        assert!(due(&store, "b", "s", &none).is_none(), "the rebase's reopen tells it");
    }
}

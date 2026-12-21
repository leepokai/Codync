//! The table as the apps see and change it: `networkView`'s `accessRules`, grouped Cloud assistants, Sessions on this
//! computer, Apps, each network's computers and this computer's own threads and bots, every row with the levels it can
//! take; and `setAccessRules`, the whole table at once (loopback only, like the network rules it holds).

use super::{
    Kind, LOCAL_DEFAULT, Level, Row, assistants_on, check, counts, filled_in, load, local_level, network_rules,
};
use crate::hub::Hub;
use anyhow::{Context, Result};
use codync_network::rules::ANY;
use serde::Deserialize;
use serde_json::{Value, json};

/// What this computer's own row is about, as the apps say it: their key for its translations, so it changes with them.
const LOCAL_DETAIL: &str = "Messages your threads and bots send each other here, answers included. What you write, work \
    a chat hands to its threads and their reports don't follow it.";
/// Any app, for the apps that don't know `app:*`.
const ANY_APP: &str = "Any app";

/// The groups the apps show, each with the levels a new row of it can take, and its rows in order, each with its
/// own levels, `label` (whom `from` names, as the apps show it), `toLabel` (a bot's name), for a default row
/// `defaultLevel` (what it is until the user changes it) and `default` (it is at it, so it is no rule of the user's); a
/// row between two apps says `toKind: "app"`, and Apps lists the apps a new one can name (`targets`, `{id, label}`).
/// Each group shows its default rows even when the table has none, and Apps a row for each app, `inherited` when it is
/// filled in. This computer's own row is a group without rows (`local`): older apps send back every row they get.
pub fn view(hub: &Hub) -> Value {
    let rows = load(&hub.store);
    let assistants = crate::remote::assistants::view(hub);
    let apps = crate::chat::team::control::clients::active(&hub.store);
    let shown = |r: &Row| row(hub, r, &assistants, &apps);
    let of = |kind: Kind| rows.iter().filter(move |r| r.kind() == kind);
    let mut groups = Vec::new();
    for kind in [Kind::Cloud, Kind::Session, Kind::App] {
        let mut list: Vec<Row> = of(kind).cloned().collect();
        let any = format!("{}{ANY}", kind.prefix());
        if !list.iter().any(Row::is_catch_all) {
            list.push(Row::new(any.as_str(), ANY, kind.default_level()));
        }
        let mut inherited = Vec::new();
        if kind == Kind::App {
            if !list.iter().any(Row::is_any_apps) {
                list.push(Row::new(any.as_str(), any.as_str(), Level::Allow));
            }
            for (id, _) in &apps {
                if !list.iter().any(|r| r.who() == id && r.to == ANY) {
                    let from = format!("app:{id}");
                    let level = super::level(&rows, &super::Sender::App(id.clone()), &[]);
                    list.push(Row::new(from.as_str(), ANY, level));
                    inherited.push(from);
                }
            }
        }
        super::normalize(&mut list);
        let shown = |r: &Row| {
            let mut v = shown(r);
            if r.to == ANY && inherited.contains(&r.from) {
                v["inherited"] = true.into();
            }
            v
        };
        let mut group =
            json!({"kind": kind, "levels": kind.levels(), "rows": list.iter().map(shown).collect::<Vec<_>>()});
        if kind == Kind::App {
            let target = |(id, label): &(String, String)| json!({"id": format!("app:{id}"), "label": label});
            group["targets"] = apps.iter().map(target).collect();
        }
        groups.push(group);
    }
    for slot in hub.network.slots().iter().filter(|s| s.node.name().is_some()) {
        let list: Vec<Value> =
            of(Kind::Computer).filter(|r| r.network.as_deref() == Some(&slot.id)).map(shown).collect();
        groups.push(json!({
            "kind": Kind::Computer, "network": slot.id, "name": slot.name, "levels": Kind::Computer.levels(),
            "defaultAccess": Level::of(slot.node.default_access()),
            "defaultLevel": Level::of(crate::network::DEFAULT_ACCESS), "rows": list,
        }));
    }
    groups.push(json!({
        "kind": "local", "levels": Level::ALL, "access": local_level(&hub.store), "defaultLevel": LOCAL_DEFAULT,
        "detail": LOCAL_DETAIL, "rows": [],
    }));
    Value::Array(groups)
}

/// A row as the apps show it.
fn row(hub: &Hub, r: &Row, assistants: &Value, apps: &[(String, String)]) -> Value {
    let who = r.who();
    let app = |id: &str| {
        if id == ANY {
            return Some(ANY_APP.to_owned());
        }
        apps.iter().find(|(app, _)| app == id).map(|(_, label)| label.clone())
    };
    let label = match r.kind() {
        Kind::App => app(who),
        _ if who == ANY => None,
        Kind::Cloud => assistants
            .as_array()
            .and_then(|list| list.iter().find(|a| a["clientId"] == who))
            .and_then(|a| a["address"].as_str())
            .map(|address| format!("{address}@cloud")),
        Kind::Session | Kind::Computer => None,
    };
    let to_app = r.to_app();
    let bot =
        (r.to != ANY && to_app.is_none()).then(|| hub.store.bot(&r.to).ok().flatten()).flatten().filter(|b| !b.deleted);
    let mut v = json!(r);
    v["levels"] = json!(levels(hub, r));
    v["label"] = json!(label);
    v["toLabel"] = json!(to_app.map_or_else(|| bot.map(|b| b.config.name), app));
    if to_app.is_some() {
        v["toKind"] = json!(Kind::App);
    }
    v["default"] = json!(r.default_level() == Some(r.access));
    if let Some(level) = r.default_level() {
        v["defaultLevel"] = json!(level);
    }
    v
}

/// Whether `to` is a session's mailbox on this computer, which another computer's letter is delivered to or not.
fn is_mailbox(hub: &Hub, to: &str) -> bool {
    hub.network.sessions.by_address(&hub.store, to).is_some()
}

/// The levels `r` can take: a row to a session's mailbox only deny or delivered.
fn levels(hub: &Hub, r: &Row) -> &'static [Level] {
    if r.kind() == Kind::Computer && is_mailbox(hub, &r.to) {
        return &Level::MAILBOX;
    }
    r.kind().levels()
}

/// What a row from another computer to `to` at `level` is saved at: a session can't be held to a ceiling, so one at
/// ask or auto (an older rule, or from the API) denies it instead, and saving the rest still works.
pub fn to_mailbox(hub: &Hub, to: &str, level: Level) -> Level {
    if Level::MAILBOX.contains(&level) || !is_mailbox(hub, to) { level } else { Level::Deny }
}

/// A row naming a bot by its address names it by its id, as every bot's own check reads it.
fn by_bot_id(hub: &Hub, r: &mut Row) {
    if r.kind() == Kind::Computer
        || r.to == ANY
        || r.to_app().is_some()
        || hub.store.bot(&r.to).ok().flatten().is_some()
    {
        return;
    }
    let bots = hub.store.bots().unwrap_or_default();
    let named = |id: &str| hub.network.handle_of(id).is_some_and(|h| h.eq_ignore_ascii_case(&r.to));
    if let Some(bot) = bots.into_iter().find(|b| !b.deleted && named(&b.config.id)) {
        r.to = bot.config.id;
    }
}

/// `setAccessRules`: the whole table, in order (`rows`: `{from, to, access, network?}`), save the rows of a network the
/// apps don't show now (one whose node didn't start), which stay as they were, and the rows the view filled in, which
/// aren't the user's ([`filled_in`]). `local`: this computer's own row. Either may be left out, and stays.
pub async fn set(hub: &Hub, rows: &Value, local: &Value) -> Result<Value> {
    let local = (!local.is_null()).then(|| Level::deserialize(local)).transpose().context("local is a level")?;
    if rows.is_null() {
        super::set_local(&hub.store, local.context("rows or local is required")?)?;
        applied(hub);
        return Ok(crate::network::status(hub));
    }
    let mut rows: Vec<Row> = serde_json::from_value(rows.clone()).context("rows are {from, to, access, network?}")?;
    for r in &mut rows {
        if r.kind() == Kind::Computer {
            r.access = to_mailbox(hub, &r.to, r.access);
        }
        by_bot_id(hub, r);
    }
    check(&rows, crate::chat::team::assistant::available(hub))?;
    let _one = hub.network.changing.lock().await;
    let shown: Vec<String> =
        hub.network.slots().into_iter().filter(|s| s.node.name().is_some()).map(|s| s.id).collect();
    let hidden = |r: &Row| r.network.as_ref().is_some_and(|n| !shown.contains(n));
    if let Some(r) = rows.iter().find(|r| hidden(r)) {
        anyhow::bail!("this computer isn't in the network {}", r.network.as_deref().unwrap_or_default());
    }
    let before = load(&hub.store);
    super::change(&hub.store, |table| {
        let was = std::mem::take(table);
        table.extend(rows.into_iter().filter(|r| !filled_in(&was, r)));
        table.extend(was.into_iter().filter(hidden));
        Ok(())
    })?;
    if let Some(level) = local {
        super::set_local(&hub.store, level)?;
    }
    applied(hub);
    // A bot whose Reachable by cloud assistants changed with the table: the apps hold its switch, and an edit that
    // sent the old one back would undo it.
    for bot in super::switched(&before, &load(&hub.store)) {
        hub.emit_bot(&bot);
    }
    Ok(crate::network::status(hub))
}

/// After a change to the table: each network's node gets its rows, the apps and the network what changed, and the
/// cloud status whether assistants are let in.
pub fn applied(hub: &Hub) {
    for slot in hub.network.slots() {
        if let Err(error) = slot.node.set_rules(network_rules(&hub.store, &slot.id)) {
            tracing::warn!(network = slot.name, error = format!("{error:#}"), "couldn't apply a network's rules");
        }
    }
    crate::remote::cloud::update_status(hub, |s| s.assistants = assistants_on(&hub.store));
    let rows = load(&hub.store);
    tracing::info!(rows = rows.len(), "access rules changed");
    let mut properties = counts(&rows);
    properties.insert("local".into(), local_level(&hub.store).word().into());
    for slot in hub.network.slots() {
        let key = format!("network_default_{}", slot.node.default_access().word());
        let n = properties.get(&key).and_then(Value::as_u64).unwrap_or_default() + 1;
        properties.insert(key, n.into());
    }
    crate::analytics::capture(hub, crate::analytics::Event::AccessRulesChanged, properties);
    // A rule may open a session to the network, or close it; phones see the table through the network view.
    crate::network::publish(hub);
    crate::network::emit(hub);
}

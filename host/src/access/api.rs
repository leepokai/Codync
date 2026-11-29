//! The table as the apps see and change it: `networkView`'s `accessRules`, grouped Cloud assistants, Sessions on this
//! computer, Apps and each network's computers, every row with the levels it can take; and `setAccessRules`, the
//! whole table at once (loopback only, like the network rules it holds).

use super::{Kind, Level, Row, check, counts, load, network_rules};
use crate::hub::Hub;
use anyhow::{Context, Result};
use codync_network::rules::ANY;
use serde_json::{Value, json};

/// The groups the apps show, each with the levels a new row of it can take, and its rows in order, each with its
/// own levels, `label` (whom `from` names, as the apps show it) and `toLabel` (a bot's name).
/// Each group shows its catch-all row even when the table has none (its default), and Apps a row for each app.
pub fn view(hub: &Hub) -> Value {
    let rows = load(&hub.store);
    let assistants = crate::remote::assistants::view(hub);
    let apps = crate::chat::team::control::clients::active(&hub.store);
    let shown = |r: &Row| row(hub, r, &assistants, &apps);
    let of = |kind: Kind| rows.iter().filter(move |r| r.kind() == kind);
    let mut groups = Vec::new();
    for (kind, catch_all) in [(Kind::Cloud, Some(Level::Deny)), (Kind::Session, Some(Level::Auto)), (Kind::App, None)] {
        let mut list: Vec<Row> = of(kind).cloned().collect();
        if let Some(default) = catch_all.filter(|_| !list.iter().any(Row::is_catch_all)) {
            list.push(Row::new(format!("{}{ANY}", kind.prefix()), ANY, default));
        }
        if kind == Kind::App {
            for (id, _) in &apps {
                if !list.iter().any(|r| r.who() == id && r.to == ANY) {
                    list.push(Row::new(format!("app:{id}"), ANY, Level::Auto));
                }
            }
        }
        groups.push(json!({"kind": kind, "levels": kind.levels(), "rows": list.iter().map(shown).collect::<Vec<_>>()}));
    }
    for slot in hub.network.slots().iter().filter(|s| s.node.name().is_some()) {
        let list: Vec<Value> =
            of(Kind::Computer).filter(|r| r.network.as_deref() == Some(&slot.id)).map(shown).collect();
        groups.push(json!({
            "kind": Kind::Computer, "network": slot.id, "name": slot.name, "levels": Kind::Computer.levels(),
            "defaultAccess": Level::of(slot.node.default_access()), "rows": list,
        }));
    }
    Value::Array(groups)
}

/// A row as the apps show it.
fn row(hub: &Hub, r: &Row, assistants: &Value, apps: &[(String, String)]) -> Value {
    let who = r.who();
    let label = match r.kind() {
        _ if who == ANY => None,
        Kind::Cloud => assistants
            .as_array()
            .and_then(|list| list.iter().find(|a| a["clientId"] == who))
            .and_then(|a| a["address"].as_str())
            .map(|address| format!("{address}@cloud")),
        Kind::App => apps.iter().find(|(id, _)| id == who).map(|(_, label)| label.clone()),
        Kind::Session | Kind::Computer => None,
    };
    let bot = (r.to != ANY).then(|| hub.store.bot(&r.to).ok().flatten()).flatten().filter(|b| !b.deleted);
    let mut v = json!(r);
    v["levels"] = json!(levels(hub, r));
    v["label"] = json!(label);
    v["toLabel"] = json!(bot.map(|b| b.config.name));
    v
}

/// The levels `r` can take: a row to a session's mailbox only deny or delivered.
fn levels(hub: &Hub, r: &Row) -> &'static [Level] {
    if r.kind() == Kind::Computer && hub.network.sessions.by_address(&hub.store, &r.to).is_some() {
        return &Level::MAILBOX;
    }
    r.kind().levels()
}

/// `setAccessRules`: the whole table, in order (`rows`: `{from, to, access, network?}`). A row to a session's mailbox
/// at a ceiling (which a session can't be held to) is saved as deny, so saving the rest still works.
pub async fn set(hub: &Hub, rows: &Value) -> Result<Value> {
    let mut rows: Vec<Row> = serde_json::from_value(rows.clone()).context("rows are {from, to, access, network?}")?;
    for r in &mut rows {
        if !levels(hub, r).contains(&r.access) && r.kind() == Kind::Computer {
            r.access = Level::Deny;
        }
    }
    check(&rows, crate::chat::team::assistant::available(hub))?;
    let _one = hub.network.changing.lock().await;
    let slots = hub.network.slots();
    if let Some(r) = rows.iter().find(|r| r.network.as_ref().is_some_and(|n| !slots.iter().any(|s| s.id == *n))) {
        anyhow::bail!("this computer isn't in the network {}", r.network.as_deref().unwrap_or_default());
    }
    super::change(&hub.store, |table| {
        *table = rows;
        Ok(())
    })?;
    applied(hub, &slots);
    Ok(crate::network::status(hub))
}

/// After a change to the table: each network's node gets its rows, the apps and the network what changed.
pub fn applied(hub: &Hub, slots: &[crate::network::Slot]) {
    for slot in slots {
        if let Err(error) = slot.node.set_rules(network_rules(&hub.store, &slot.id)) {
            tracing::warn!(network = slot.name, error = format!("{error:#}"), "couldn't apply a network's rules");
        }
    }
    let rows = load(&hub.store);
    tracing::info!(rows = rows.len(), "access rules changed");
    crate::analytics::capture(hub, crate::analytics::Event::AccessRulesChanged, counts(&rows));
    // A rule may open a session to the network, or close it; phones see the table through the network view.
    crate::network::publish(hub);
    crate::network::emit(hub);
}

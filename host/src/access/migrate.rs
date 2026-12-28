//! The table from the settings before it, once, at the first start of a host that has it (kv `access_migrated`):
//! every row a cap on what those settings let a sender do on some path, never a raise, and never `allow` for
//! anything that can be held to a ceiling (decision 1 of docs/plans/cloud-assistant-addresses.md). The old keys stay
//! until the cleanup phase; nothing else reads them.

use super::{Level, Row, change, counts};
use crate::hub::Hub;
use crate::store::Store;
use anyhow::Result;
use codync_network::Rule;
use codync_network::rules::ANY;
use serde_json::Value;

const DONE_KV: &str = "access_migrated";

/// What the settings before the table said.
#[derive(Clone, Debug)]
pub(super) struct Old {
    /// The Cloud assistants switch (kv `cloud_assistants`).
    pub cloud_on: bool,
    /// The user's bots with Reachable by cloud assistants off.
    pub closed: Vec<String>,
    /// MCP access's most an app may do, and what a session here without a token may do (`mcp.maxAccess`,
    /// `mcp.localAccess`; both Auto unset).
    pub max: Level,
    pub local: Level,
    /// Each app still let in, with the level it was given.
    pub apps: Vec<(String, Level)>,
    /// Each network's rules.
    pub networks: Vec<(String, Vec<Rule>)>,
}

impl Old {
    fn read(store: &Store) -> Self {
        let level = |key: &str| store.kv_get(key).as_deref().and_then(Level::parse).unwrap_or(Level::Auto);
        let closed = store.bots().unwrap_or_default().into_iter().filter(|r| !r.deleted).map(|r| r.config);
        let closed = closed.filter(|c| !c.reachable_by_assistants && !c.plain && !c.is_thread()).map(|c| c.id);
        let apps: Vec<Value> =
            store.kv_get("mcp.clients").and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let apps = apps.iter().filter(|a| a["revokedAt"].is_null()).filter_map(|a| {
            let level = a["access"].as_str().and_then(Level::parse).unwrap_or(Level::Read);
            Some((a["id"].as_str()?.to_owned(), level))
        });
        Self {
            cloud_on: store.kv_get("cloud_assistants").as_deref() == Some("on"),
            closed: closed.collect(),
            max: level("mcp.maxAccess"),
            local: level("mcp.localAccess"),
            apps: apps.collect(),
            networks: crate::network::saved::load(store).into_iter().map(|s| (s.id, s.rules)).collect(),
        }
    }
}

/// The rows `old` becomes.
pub(super) fn rows(old: &Old) -> Vec<Row> {
    let mut rows: Vec<Row> = old.closed.iter().map(|bot| Row::new("cloud:*", bot, Level::Deny)).collect();
    // #649's cloud level never reached a release, where Cloud assistants on let every assistant message every bot open
    // to it: that becomes Auto, the most a default gives.
    if old.cloud_on {
        rows.push(Row::new("cloud:*", ANY, Level::Auto));
    }
    let session = old.local.min(old.max).min(Level::Auto);
    if session < Level::Auto {
        rows.push(Row::new("session:*", ANY, session));
    }
    // An app keeps what it could do under the maximum: Allow only where the user set both it and the maximum to Full.
    for (id, level) in &old.apps {
        let level = (*level).min(old.max);
        if level != Level::Auto {
            // interface-text-ok: an app's id
            rows.push(Row::new(format!("app:{id}"), ANY, level));
        }
    }
    for (network, rules) in &old.networks {
        rows.extend(rules.iter().map(|rule| Row::of_rule(rule, network)));
    }
    rows
}

/// Makes the table from the old settings, once; `access_migrated` reports how many rows of each kind and level.
pub fn run(hub: &Hub) -> Result<()> {
    if hub.store.kv_get(DONE_KV).is_some() {
        return Ok(());
    }
    let made = rows(&Old::read(&hub.store));
    change(&hub.store, |table| {
        table.extend(made.iter().cloned());
        Ok(())
    })?;
    hub.store.kv_set(DONE_KV, "1")?;
    tracing::info!(rows = made.len(), "access rules made from the settings before them");
    crate::analytics::capture(hub, crate::analytics::Event::AccessMigrated, counts(&made));
    Ok(())
}

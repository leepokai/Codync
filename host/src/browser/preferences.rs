//! The idle interval belongs to one computer. Sign-in notifications belong to each browser profile.
use super::{Browsers, Hub, LockExt, Map, Value, json};
use crate::analytics::Event;
use crate::store::Store;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::time::Duration;

const KEY: &str = "browser_preferences";

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Preferences {
    extended: bool,
    muted: BTreeSet<String>,
}

impl Preferences {
    pub(super) fn idle(&self) -> Duration {
        Duration::from_mins(if self.extended { 30 } else { 10 })
    }

    pub(super) fn wire(&self) -> Value {
        json!({"idleMinutes": self.idle().as_secs() / 60, "mutedBots": self.muted})
    }
}

impl Browsers {
    pub(crate) fn load(store: &Store) -> Self {
        Self { preferences: store.kv_get_json::<Preferences>(KEY).unwrap_or_default().into(), ..Self::default() }
    }

    pub(crate) fn reminds(&self, owner: &str) -> bool {
        !self.preferences.locked().muted.contains(owner)
    }
}

fn edit(hub: &Hub, change: impl FnOnce(&mut Preferences) -> Result<()>) -> Result<()> {
    {
        let mut saved = hub.browsers.preferences.locked();
        let mut next = saved.clone();
        change(&mut next)?;
        hub.store.kv_set_json(KEY, &next)?;
        *saved = next;
    }
    let _ = hub.events.send(json!({"type":"browser", "browser":hub.browsers.state()}));
    Ok(())
}

pub(super) fn forget(hub: &Hub, id: &str) {
    if !hub.browsers.reminds(id)
        && let Err(error) = edit(hub, |prefs| {
            prefs.muted.remove(id);
            Ok(())
        })
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't forget browser preferences");
    }
}

/// Update one setting only, so another device's changes are never overwritten.
pub(crate) fn change(hub: &Hub, body: &Value) -> Result<()> {
    let computer = body.get("idleMinutes").is_some();
    let result = edit(hub, |prefs| {
        if computer {
            ensure!(body.get("botId").is_none() && body.get("reminders").is_none(), "Choose one setting.");
            let minutes = body["idleMinutes"].as_u64().context("Expected minutes.")?;
            ensure!(matches!(minutes, 10 | 30), "Choose 10 or 30 minutes.");
            prefs.extended = minutes == 30;
        } else {
            let id = body["botId"].as_str().context("Missing bot.")?;
            let on = body["reminders"].as_bool().context("Expected reminders switch.")?;
            ensure!(hub.store.bot(id)?.is_some_and(|b| !b.deleted && b.config.owner() == id), "Unknown bot.");
            if on {
                prefs.muted.remove(id);
            } else {
                prefs.muted.insert(id.into());
            }
        }
        Ok(())
    });
    let scope = if computer { "computer" } else { "bot" };
    let outcome = if result.is_ok() { "saved" } else { "refused" };
    let props = Map::from_iter([("scope".into(), scope.into()), ("outcome".into(), outcome.into())]);
    crate::analytics::capture(hub, Event::BrowserPreferences, props);
    result
}

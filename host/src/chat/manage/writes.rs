//! The team lock: changes to the team through `manage`, by a bot or any of its threads, are written one at a time.
//! None holds it while its approval card waits (that can take hours): each change keeps what its card was built on,
//! and at the moment of writing, under the lock, one whose card shows what has changed since is refused, naming who
//! changed it, so it looks again.

use super::{Refused, fields, is_member};
use crate::LockExt;
use crate::hub::Hub;
use crate::store::{BotConfig, Store};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

/// Who changed a bot when no manager's change left it as it is.
const SOMEONE: &str = "The user or another bot";

/// The last change a manager, or the host itself, wrote to a bot.
struct Write {
    /// Who wrote it, as others are told (`work::session_name`).
    who: String,
    /// The manager's bot (its own, or its thread's); none for the host's own change (auto-naming), stale to no one.
    bot: Option<String>,
    /// What it found, none for a bot it created: it accounts only for a card built on this, so an edit someone made
    /// before it isn't taken for its.
    from: Option<Seen>,
    /// What it left.
    left: Seen,
}

impl Write {
    /// Whether it leaves a change by the manager `bot` stale: one another manager wrote.
    fn stales(&self, bot: &str) -> bool {
        self.bot.as_deref().is_some_and(|b| b != bot)
    }
}

/// The team lock, with the last change a manager wrote to each bot, by bot id.
#[derive(Default)]
pub struct Writes(Mutex<HashMap<String, Write>>);

impl Writes {
    /// Takes the team lock, to check and write one change.
    pub(super) fn lock(&self) -> Writing<'_> {
        Writing(self.0.locked())
    }

    /// Applies the host's own change to a bot (auto-naming) under the team lock: no manager's card goes stale for it.
    pub fn host_update(&self, hub: &Arc<Hub>, patch: &Value) -> Result<Value> {
        let mut writing = self.lock();
        let id = patch["id"].as_str().unwrap_or_default();
        let from = hub.store.bot(id)?.map(|row| Seen::of(hub, &row.config));
        let updated = hub.update_bot(patch)?;
        if let Some(row) = hub.store.bot(id)? {
            writing.record(hub, &row.config, "Codync", None, from);
        }
        Ok(updated)
    }
}

/// What a change's approval card was built on, of one bot: its setup and its routines, as `list_team` shows them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Seen {
    fields: Value,
    routines: Value,
}

impl Seen {
    pub(super) fn of(hub: &Hub, cfg: &BotConfig) -> Self {
        Self { fields: fields(cfg), routines: routines(hub, &cfg.id) }
    }
}

/// `bot`'s routines as `list_team` shows them, without what their runs change (their next run, last error).
fn routines(hub: &Hub, bot: &str) -> Value {
    let mut routines = hub.routines.list(bot)["routines"].take();
    for routine in routines.as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
        routine.remove("nextRunAt");
        routine.remove("lastError");
    }
    routines
}

/// The team's bots by id, with their names: what a new bot's card is built on.
pub(super) type Roster = BTreeMap<String, String>;

pub(super) fn roster(store: &Store) -> Result<Roster> {
    Ok(store.bots()?.into_iter().filter(is_member).map(|b| (b.config.id, b.config.name)).collect())
}

/// The team lock, held while one change is checked and written.
pub(super) struct Writing<'a>(MutexGuard<'a, HashMap<String, Write>>);

impl Writing<'_> {
    /// Refuses a change to `cfg` (named `name` on its card) whose card was built on `seen`, when it is no longer
    /// that bot through anyone but the manager `bot` itself (its chat, or any of its threads). What it is now: what
    /// the change found, for [`Self::wrote`].
    pub(super) fn check(&self, hub: &Hub, cfg: &BotConfig, name: &str, seen: &Seen, bot: &str) -> Result<Seen> {
        let now = Seen::of(hub, cfg);
        self.unchanged(&cfg.id, name, now == *seen, |w| w.left == now && w.from.as_ref() == Some(seen), bot)?;
        Ok(now)
    }

    /// [`Self::check`] on `cfg`'s setup alone, under the save's own lock (`Hub::update_bot_if`), where its routines
    /// can't be read.
    pub(super) fn check_fields(&self, cfg: &BotConfig, name: &str, seen: &Seen, bot: &str) -> Result<()> {
        let now = fields(cfg);
        let accounts = |w: &Write| w.left.fields == now && w.from.as_ref().is_some_and(|f| f.fields == seen.fields);
        self.unchanged(&cfg.id, name, now == seen.fields, accounts, bot)
    }

    /// Refuses a new bot when the team's bots, or their names, changed since its card was built on `seen`, by
    /// anyone but the manager `bot` itself (its chat, or any of its threads).
    pub(super) fn check_roster(&self, now: &Roster, seen: &Roster, bot: &str) -> Result<()> {
        let changed = now.iter().filter(|(id, name)| seen.get(*id) != Some(name));
        let by_another = changed
            .map(|(id, name)| {
                self.writer(id, |w| {
                    let found = w.from.as_ref().and_then(|f| f.fields["name"].as_str());
                    w.left.fields["name"] == **name && found == seen.get(id).map(String::as_str)
                })
            })
            .find(|write| write.is_none_or(|w| w.stales(bot)));
        let removed = seen.keys().any(|id| !now.contains_key(id));
        match by_another {
            None if !removed => Ok(()),
            write => Err(stale(
                &format!("{} changed the team", who(write.flatten())),
                "this bot wasn't created",
                "create it, if it's still needed,",
            )),
        }
    }

    /// `who`, managing as `bot`, wrote a change that found `from` (none: it created `cfg`) and left `cfg` as it is now.
    pub(super) fn wrote(&mut self, hub: &Hub, cfg: &BotConfig, who: &str, bot: &str, from: Option<Seen>) {
        self.record(hub, cfg, who, Some(bot.to_owned()), from);
    }

    fn record(&mut self, hub: &Hub, cfg: &BotConfig, who: &str, bot: Option<String>, from: Option<Seen>) {
        self.0.insert(cfg.id.clone(), Write { who: who.to_owned(), bot, from, left: Seen::of(hub, cfg) });
    }

    /// The last change written to bot `id`, when it `accounts` for how the bot changed since a card.
    fn writer(&self, id: &str, accounts: impl Fn(&Write) -> bool) -> Option<&Write> {
        self.0.get(id).filter(|w| accounts(w))
    }

    /// Refuses a change by the manager `bot` to bot `id` (named `name` on its card) unless it is the `same` as
    /// its card showed, or the one change since was `bot`'s own (or the host's).
    fn unchanged(&self, id: &str, name: &str, same: bool, accounts: impl Fn(&Write) -> bool, bot: &str) -> Result<()> {
        let write = self.writer(id, accounts);
        if same || write.is_some_and(|w| !w.stales(bot)) {
            return Ok(());
        }
        Err(stale(&format!("{} changed {name}", who(write)), "this change wasn't made", "make it"))
    }
}

fn who(write: Option<&Write>) -> &str {
    write.map_or(SOMEONE, |w| w.who.as_str())
}

pub(super) fn stale(what: &str, outcome: &str, again: &str) -> anyhow::Error {
    Refused::error(
        "stale",
        format!(
            "{what} while your approval card waited, so {outcome}: look at the team again with list_team and {again} \
             on what it shows now"
        ),
    )
}

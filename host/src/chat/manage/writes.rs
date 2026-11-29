//! The team lock: changes to the team through `manage`, by a bot or any of its threads, are written one at a time.
//! None holds it while its approval card waits (that can take hours): each change keeps what its card was built on,
//! and at the moment of writing, under the lock, one whose card shows what has changed since is refused, naming who
//! changed it, so it looks again.

use super::{Refused, fields, is_member};
use crate::LockExt;
use crate::hub::Hub;
use crate::store::{BotConfig, Store};
use anyhow::Result;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};

/// Who changed a bot when no manager's change left it as it is.
const SOMEONE: &str = "The user or another bot";

/// The last change a manager wrote to a bot.
struct Write {
    /// Who wrote it, as others are told (`work::session_name`).
    who: String,
    /// The manager's bot: its own, or its thread's.
    bot: String,
    /// What it left.
    left: Seen,
}

/// The team lock, with the last change a manager wrote to each bot, by bot id.
#[derive(Default)]
pub struct Writes(Mutex<HashMap<String, Write>>);

impl Writes {
    /// Takes the team lock, to check and write one change.
    pub(super) fn lock(&self) -> Writing<'_> {
        Writing(self.0.locked())
    }
}

/// What a change's approval card was built on, of one bot: its setup and its routines, as `list_team` shows them.
#[derive(Clone, PartialEq)]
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
    /// that bot.
    pub(super) fn check(&self, hub: &Hub, cfg: &BotConfig, name: &str, seen: &Seen) -> Result<()> {
        let now = Seen::of(hub, cfg);
        self.unchanged(&cfg.id, name, now == *seen, |left| *left == now)
    }

    /// [`Self::check`] on `cfg`'s setup alone, under the save's own lock (`Hub::update_bot_if`), where its routines
    /// can't be read.
    pub(super) fn check_fields(&self, cfg: &BotConfig, name: &str, seen: &Seen) -> Result<()> {
        let now = fields(cfg);
        self.unchanged(&cfg.id, name, now == seen.fields, |left| left.fields == now)
    }

    /// Refuses a new bot when the team's bots, or their names, changed since its card was built on `seen`, by
    /// anyone but the manager `bot` itself (its chat, or any of its threads).
    pub(super) fn check_roster(&self, now: &Roster, seen: &Roster, bot: &str) -> Result<()> {
        let changed = now.iter().filter(|(id, name)| seen.get(*id) != Some(name));
        let by_another = changed
            .map(|(id, name)| self.writer(id, |left| left.fields["name"] == **name))
            .find(|write| write.is_none_or(|w| w.bot != bot));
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

    /// `who`, managing as `bot`, wrote a change that left `cfg` as it is now.
    pub(super) fn wrote(&mut self, hub: &Hub, cfg: &BotConfig, who: &str, bot: &str) {
        let write = Write { who: who.to_owned(), bot: bot.to_owned(), left: Seen::of(hub, cfg) };
        self.0.insert(cfg.id.clone(), write);
    }

    /// The manager's change that left bot `id` as it is now, by what it `left`.
    fn writer(&self, id: &str, left: impl Fn(&Seen) -> bool) -> Option<&Write> {
        self.0.get(id).filter(|w| left(&w.left))
    }

    /// Refuses a change to bot `id` (named `name` on its card) unless it is the `same` as its card showed.
    fn unchanged(&self, id: &str, name: &str, same: bool, left: impl Fn(&Seen) -> bool) -> Result<()> {
        if same {
            return Ok(());
        }
        let who = who(self.writer(id, left));
        Err(stale(&format!("{who} changed {name}"), "this change wasn't made", "make it"))
    }
}

fn who(write: Option<&Write>) -> &str {
    write.map_or(SOMEONE, |w| w.who.as_str())
}

fn stale(what: &str, outcome: &str, again: &str) -> anyhow::Error {
    Refused::error(
        "stale",
        format!(
            "{what} while your approval card waited, so {outcome}: look at the team again with list_team and {again} \
             on what it shows now"
        ),
    )
}

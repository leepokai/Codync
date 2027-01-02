//! Whom an address was given to, and the one they go by now. An address is given once and never to another
//! ([`super::Network::reserve`], [`handles`]), so whatever names an agent here by one (an access rule, a thread a
//! session started) means whom it was given to, also once they took another (`set_name`, a bot's new name).

use super::{KV_HANDLES, handles, sessions};
use crate::store::{BotConfig, Store};
use anyhow::{Context, Result};
use std::collections::HashMap;

/// What the holder of a session's address starts with; the session's key follows.
const SESSION: &str = "session:";

/// The session at `key`, as the address book holds it.
pub fn session_holder(key: &str) -> String {
    format!("{SESSION}{key}")
}

/// What the session `address` was given to goes by now; `address` itself when that is no session here any more, or the
/// address book can't be read.
pub fn session_now(store: &Store, address: &str) -> String {
    match Addresses::read(store) {
        Ok(book) => book.session(address).unwrap_or(address).to_owned(),
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't look a session's address up");
            address.to_owned()
        }
    }
}

/// The address book, read once for whatever is looked up in it.
pub struct Addresses<'a> {
    store: &'a Store,
    /// Every address ever given, and to whom.
    given: HashMap<String, String>,
    /// Each session's address now, by its key.
    sessions: HashMap<String, String>,
}

impl<'a> Addresses<'a> {
    pub fn read(store: &'a Store) -> Result<Self> {
        let given = store.kv_read(KV_HANDLES)?.map(|v| serde_json::from_str(&v)).transpose();
        let given = given.context("couldn't understand the address names")?.unwrap_or_default();
        Ok(Self { store, given, sessions: sessions::addresses(store)? })
    }

    /// Whom `address` was given to: a bot's id, a session ([`session_holder`]) or `cloud:<clientId>`.
    pub fn holder(&self, address: &str) -> Option<&str> {
        self.given.get(&address.to_lowercase()).map(String::as_str)
    }

    /// What the session `address` was given to goes by now; `None` when that was no session, or it is forgotten.
    pub fn session(&self, address: &str) -> Option<&str> {
        let key = self.holder(address)?.strip_prefix(SESSION)?;
        self.sessions.get(key).map(String::as_str)
    }

    /// What the session or bot `address` was given to goes by now; `None` when it is gone.
    pub fn now(&self, address: &str) -> Result<Option<String>> {
        if let Some(session) = self.session(address) {
            return Ok(Some(session.to_owned()));
        }
        let Some(id) = self.holder(address) else { return Ok(None) };
        let bot = self.store.bot(id)?.filter(|bot| !bot.deleted);
        Ok(bot.map(|bot| self.of_bot(&bot.config)))
    }

    /// Whether a session or a bot here goes by `address` now: not one that is gone, nor one that took another since.
    pub fn in_use(&self, address: &str) -> Result<bool> {
        Ok(self.now(address)?.is_some_and(|now| now.eq_ignore_ascii_case(address)))
    }

    /// The address `bot` goes by now, which a rule that names it is read with ([`Self::now`]), also while no network
    /// offers it ([`super::Network::handle_of`]): it is hidden, or none is up yet.
    pub fn of_bot(&self, bot: &BotConfig) -> String {
        handles::name_of(&bot.id, &bot.name, &self.given)
    }
}

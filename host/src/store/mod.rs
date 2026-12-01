//! SQLite persistence. Every mutation stamps a global, monotonically increasing
//! `rev`; clients sync with `since: rev` and never need a separate event log.
//!
//! Calls are synchronous. They're single-row or indexed queries measured in
//! microseconds, so async callers use them directly; the one bulk read (a fresh
//! client's catch-up) is capped per bot, and the history search runs through `spawn_blocking`.

mod actions;
mod archive;
mod bots;
pub(crate) use bots::DELETIONS;
mod devices;
mod durable;
mod entries;
mod limits;
mod memory;
mod model;
mod plans;
mod remote_activity;
mod schema;
mod workspaces;

pub use actions::{ActionRow, ActionState, Move};
pub use archive::Archived;
pub use bots::Badge;
pub use devices::{Device, DeviceAccount, DeviceSource, Scope};
pub(crate) use durable::{Durable, Put, Reason, Unreadable, no_upgrade};
pub use entries::INTERRUPTED;
pub use limits::{Limit, LimitKey, Limits, Scale};
pub use model::{
    AVATAR_COLORS, AVATAR_SHAPES, BRAKE_PERCENTS, BRAKE_STEP, BotConfig, BotKind, BotRow, Conversation, DreamModelRule,
    Entry, EntryKind, Fallback, GROUP_CHAT_PREFIX, Lane, MAX_THREADS, NotificationLevel, Peer, PeerRule, ProjectChoice,
    THREAD_PREFIX, WorktreeMode, group_chat_member, is_group_chat_id, is_side_id, is_thread_side_id, message_text,
    run_session_key,
};
pub use plans::Plan;
pub use remote_activity::RemoteActivity;
pub use schema::SCHEMA;

use crate::LockExt;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::sync::Mutex;

pub struct Store {
    pub(crate) icon_lock: tokio::sync::Mutex<()>,
    db: Mutex<Connection>,
    pub(crate) connector_lock: Mutex<()>,
    pub(crate) secret_key: Mutex<Option<zeroize::Zeroizing<Vec<u8>>>>,
    /// Held by the one keyring read in flight (`market::vault::unlock`).
    pub(crate) vault_unlock: std::sync::Arc<tokio::sync::Mutex<()>>,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Logs a failed read and treats it as "nothing there" — for the read paths that feed
/// best-effort details (previews, unread badges), where one bad query mustn't fail a request.
fn logged<T>(what: &str, r: rusqlite::Result<T>) -> Option<T> {
    r.map_err(|error| tracing::warn!(error = format!("{error:#}"), what, "database read failed")).ok()
}

fn next_rev(c: &Connection) -> Result<i64> {
    Ok(c.query_row(
        "INSERT INTO kv(k, v) VALUES('rev', '1') ON CONFLICT(k) DO UPDATE SET v = CAST(v AS INTEGER) + 1 RETURNING CAST(v AS INTEGER)",
        [],
        |r| r.get(0),
    )?)
}

/// Sets a kv row's number, unless it holds a higher one already.
const ADVANCE: &str =
    "INSERT INTO kv(k,v) VALUES(?1,?2) ON CONFLICT(k) DO UPDATE SET v=excluded.v WHERE CAST(v AS INTEGER) < ?2";

impl Store {
    /// Durable control state must distinguish a missing key from a failed read.
    pub fn kv_read(&self, k: &str) -> Result<Option<String>> {
        Ok(self.db.locked().query_row("SELECT v FROM kv WHERE k = ?", [k], |r| r.get(0)).optional()?)
    }

    pub fn kv_get(&self, k: &str) -> Option<String> {
        let c = self.db.locked();
        logged("kv", c.query_row("SELECT v FROM kv WHERE k = ?", [k], |r| r.get(0)).optional()).flatten()
    }

    pub fn kv_set(&self, k: &str, v: &str) -> Result<()> {
        let c = self.db.locked();
        c.execute("INSERT INTO kv(k, v) VALUES(?1, ?2) ON CONFLICT(k) DO UPDATE SET v = ?2", params![k, v])?;
        Ok(())
    }

    /// Moves the number under `k` up to `to`, never back.
    pub(crate) fn kv_advance(&self, k: &str, to: i64) -> Result<()> {
        self.db.locked().execute(ADVANCE, params![k, to])?;
        Ok(())
    }

    /// Publish a side's conclusion and advance the exchange boundary together (`None`: the exchange goes on). Concurrent
    /// ends of the same exchange may each publish their own conclusion, but each side publishes at most once.
    pub(crate) fn save_conclusion(
        &self,
        settled: &str,
        newest: i64,
        boundary: Option<&str>,
        entries: &[(String, serde_json::Value)],
        delete: &[String],
        set: &[(String, String)],
    ) -> Result<Option<Vec<Entry>>> {
        let mut db = self.db.locked();
        let tx = db.transaction()?;
        if tx.execute(ADVANCE, params![settled, newest])? == 0 {
            return Ok(None);
        }
        let updated = Self::write_entries_kv(&tx, entries, delete, set, &[])?;
        if let Some(boundary) = boundary {
            tx.execute(ADVANCE, params![boundary, newest])?;
        }
        tx.commit()?;
        Ok(Some(updated))
    }

    /// Sets `k` to `new` only while it still holds `old`; answers whether it did.
    pub fn kv_replace(&self, k: &str, old: &str, new: &str) -> Result<bool> {
        Ok(self.db.locked().execute("UPDATE kv SET v = ?3 WHERE k = ?1 AND v = ?2", params![k, old, new])? == 1)
    }

    /// `k`'s value read as JSON; none when it's missing or doesn't read as `T`.
    pub fn kv_get_json<T: serde::de::DeserializeOwned>(&self, k: &str) -> Option<T> {
        serde_json::from_str(&self.kv_get(k)?).ok()
    }

    /// Keeps `value` under `k` as JSON.
    pub fn kv_set_json(&self, k: &str, value: &impl serde::Serialize) -> Result<()> {
        self.kv_set(k, &serde_json::to_string(value)?)
    }

    pub fn kv_delete(&self, k: &str) -> Result<()> {
        self.db.locked().execute("DELETE FROM kv WHERE k = ?1", [k])?;
        Ok(())
    }

    /// Deletes every row whose value starts with `prefix`; returns how many went.
    pub fn kv_delete_values(&self, prefix: &str) -> Result<usize> {
        Ok(self.db.locked().execute("DELETE FROM kv WHERE substr(v, 1, length(?1)) = ?1", [prefix])?)
    }

    /// Keys starting with `prefix`.
    pub fn kv_prefix(&self, prefix: &str) -> Vec<String> {
        let c = self.db.locked();
        let rows = c
            .prepare("SELECT k FROM kv WHERE substr(k, 1, length(?1)) = ?1")
            .and_then(|mut st| st.query_map([prefix], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>());
        logged("kv prefix", rows).unwrap_or_default()
    }

    /// One immediate transaction. Workflow writes use it so a save replaces the graph in one step.
    pub(crate) fn with_immediate<T>(&self, body: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<T>) -> Result<T> {
        let mut c = self.db.locked();
        let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let out = body(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn current_rev(&self) -> i64 {
        self.kv_get("rev").and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    /// Saves a row stamped with the next rev, in one transaction: `value` gets the rev and returns what to save.
    pub fn kv_set_stamped(&self, k: &str, value: impl FnOnce(i64) -> Result<String>) -> Result<()> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let rev = next_rev(&tx)?;
        tx.execute("INSERT INTO kv(k, v) VALUES(?1, ?2) ON CONFLICT(k) DO UPDATE SET v = ?2", params![k, value(rev)?])?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn temp_store() -> Store {
        let dir = std::env::temp_dir().join(format!("codync-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Store::open(&dir.join("t.db")).unwrap()
    }
}

//! Context insight kept beside the transcript: each turn's token usage, the occupancy series of a
//! session, and the events that changed its window. Caps and the 400-day ledger live here so a
//! delete of the bot takes them with it.

use super::{Store, now_ms};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

/// Tables made with the others (`Store::open`): nothing older changes, so the schema stays.
pub(super) const TABLES: &str = "CREATE TABLE IF NOT EXISTS turn_usage(
        id INTEGER PRIMARY KEY AUTOINCREMENT, bot TEXT NOT NULL, chat TEXT NOT NULL, session TEXT NOT NULL,
        at INTEGER NOT NULL, input INTEGER NOT NULL, cached_read INTEGER NOT NULL, cached_write INTEGER NOT NULL,
        output INTEGER NOT NULL, cache TEXT NOT NULL, hit_rate REAL, cache_writes TEXT);
     CREATE INDEX IF NOT EXISTS turn_usage_bot ON turn_usage(bot, at);
     CREATE INDEX IF NOT EXISTS turn_usage_chat ON turn_usage(chat, at);
     CREATE TABLE IF NOT EXISTS occupancy_series(
        chat TEXT NOT NULL, session TEXT NOT NULL, at INTEGER NOT NULL, used INTEGER NOT NULL, size INTEGER NOT NULL,
        PRIMARY KEY(chat, session, at));
     CREATE TABLE IF NOT EXISTS context_events(
        id INTEGER PRIMARY KEY AUTOINCREMENT, chat TEXT NOT NULL, session TEXT NOT NULL, at INTEGER NOT NULL,
        kind TEXT NOT NULL, used_before INTEGER, size_before INTEGER, used_after INTEGER, size_after INTEGER,
        cache TEXT);
     CREATE INDEX IF NOT EXISTS context_events_chat ON context_events(chat, session, at);";

/// How long a turn-usage row is kept.
pub const LEDGER_DAYS: i64 = 400;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Points kept of one session's occupancy.
const SERIES_CAP: i64 = 400;
/// Events kept of one session.
const EVENTS_CAP: i64 = 200;

/// Token counts stored as SQLite integers.
fn sql_u64(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn from_sql(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

/// One window event, as [`Store::insert_context_event`] writes it.
pub struct ContextEvent<'a> {
    pub chat: &'a str,
    pub session: &'a str,
    pub at: i64,
    pub kind: &'a str,
    pub before: Option<(u64, u64)>,
    pub after: Option<(u64, u64)>,
    pub cache: Option<&'a str>,
}

/// One finished turn's usage, never the prompt.
#[derive(Clone, Debug)]
pub struct TurnUsage {
    pub bot: String,
    pub chat: String,
    pub session: String,
    pub at: i64,
    pub input: u64,
    pub cached_read: u64,
    pub cached_write: u64,
    pub output: u64,
    pub cache: String,
    pub hit_rate: Option<f64>,
    pub cache_writes: Option<String>,
}

impl Store {
    /// Records one turn and drops ledger rows older than [`LEDGER_DAYS`].
    pub fn insert_turn_usage(&self, row: &TurnUsage) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            "INSERT INTO turn_usage(bot, chat, session, at, input, cached_read, cached_write, output, cache, hit_rate, cache_writes)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                row.bot,
                row.chat,
                row.session,
                row.at,
                sql_u64(row.input),
                sql_u64(row.cached_read),
                sql_u64(row.cached_write),
                sql_u64(row.output),
                row.cache,
                row.hit_rate,
                row.cache_writes,
            ],
        )?;
        let cutoff = now_ms() - LEDGER_DAYS * DAY_MS;
        c.execute("DELETE FROM turn_usage WHERE at < ?1", [cutoff])?;
        Ok(())
    }

    /// The newest turn of `chat`, if any.
    pub fn last_turn_usage(&self, chat: &str) -> Result<Option<TurnUsage>> {
        let c = self.db.locked();
        Ok(c.query_row(
            "SELECT bot, chat, session, at, input, cached_read, cached_write, output, cache, hit_rate, cache_writes
             FROM turn_usage WHERE chat = ?1 ORDER BY at DESC, id DESC LIMIT 1",
            [chat],
            row_usage,
        )
        .optional()?)
    }

    /// Turns of `chat` in `session`, oldest first.
    pub fn session_turn_usage(&self, chat: &str, session: &str) -> Result<Vec<TurnUsage>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT bot, chat, session, at, input, cached_read, cached_write, output, cache, hit_rate, cache_writes
             FROM turn_usage WHERE chat = ?1 AND session = ?2 ORDER BY at, id",
        )?;
        Ok(st.query_map(params![chat, session], row_usage)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Turns of every chat of `bot` (the bot itself and its threads) since `since`.
    pub fn bot_turn_usage_since(&self, bot: &str, since: i64) -> Result<Vec<TurnUsage>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT bot, chat, session, at, input, cached_read, cached_write, output, cache, hit_rate, cache_writes
             FROM turn_usage WHERE bot = ?1 AND at >= ?2 ORDER BY at, id",
        )?;
        Ok(st.query_map(params![bot, since], row_usage)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Turns of every bot since `since`.
    pub fn turn_usage_since(&self, since: i64) -> Result<Vec<TurnUsage>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT bot, chat, session, at, input, cached_read, cached_write, output, cache, hit_rate, cache_writes
             FROM turn_usage WHERE at >= ?1 ORDER BY at, id",
        )?;
        Ok(st.query_map([since], row_usage)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Appends one occupancy point and drops the oldest past [`SERIES_CAP`].
    pub fn append_occupancy(&self, chat: &str, session: &str, at: i64, used: u64, size: u64) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            "INSERT OR REPLACE INTO occupancy_series(chat, session, at, used, size) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![chat, session, at, sql_u64(used), sql_u64(size)],
        )?;
        c.execute(
            "DELETE FROM occupancy_series WHERE chat = ?1 AND session = ?2 AND at NOT IN (
                SELECT at FROM occupancy_series WHERE chat = ?1 AND session = ?2 ORDER BY at DESC LIMIT ?3)",
            params![chat, session, SERIES_CAP],
        )?;
        Ok(())
    }

    /// Occupancy points of `chat` in `session`, oldest first.
    pub fn occupancy_series(&self, chat: &str, session: &str) -> Result<Vec<Value>> {
        let c = self.db.locked();
        let mut st =
            c.prepare("SELECT at, used, size FROM occupancy_series WHERE chat = ?1 AND session = ?2 ORDER BY at")?;
        let rows = st.query_map(params![chat, session], |r| {
            Ok(json!({"at": r.get::<_, i64>(0)?, "used": r.get::<_, i64>(1)?, "size": r.get::<_, i64>(2)?}))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Records one window event and drops the oldest past [`EVENTS_CAP`].
    pub fn insert_context_event(&self, event: &ContextEvent<'_>) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            "INSERT INTO context_events(chat, session, at, kind, used_before, size_before, used_after, size_after, cache)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                event.chat,
                event.session,
                event.at,
                event.kind,
                event.before.map(|(u, _)| sql_u64(u)),
                event.before.map(|(_, s)| sql_u64(s)),
                event.after.map(|(u, _)| sql_u64(u)),
                event.after.map(|(_, s)| sql_u64(s)),
                event.cache,
            ],
        )?;
        c.execute(
            "DELETE FROM context_events WHERE chat = ?1 AND session = ?2 AND id NOT IN (
                SELECT id FROM context_events WHERE chat = ?1 AND session = ?2 ORDER BY at DESC, id DESC LIMIT ?3)",
            params![event.chat, event.session, EVENTS_CAP],
        )?;
        Ok(())
    }

    /// Window events of `chat` in `session`, oldest first.
    pub fn context_events(&self, chat: &str, session: &str) -> Result<Vec<Value>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT at, kind, used_before, size_before, used_after, size_after, cache
             FROM context_events WHERE chat = ?1 AND session = ?2 ORDER BY at, id",
        )?;
        let rows = st.query_map(params![chat, session], |r| {
            Ok(json!({
                "at": r.get::<_, i64>(0)?,
                "kind": r.get::<_, String>(1)?,
                "usedBefore": r.get::<_, Option<i64>>(2)?,
                "sizeBefore": r.get::<_, Option<i64>>(3)?,
                "usedAfter": r.get::<_, Option<i64>>(4)?,
                "sizeAfter": r.get::<_, Option<i64>>(5)?,
                "cache": r.get::<_, Option<String>>(6)?,
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Tool entries of `chat`, oldest first.
    pub fn tool_entries(&self, chat: &str) -> Result<Vec<super::Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {} FROM entries WHERE bot_id = ?1 AND kind = 'tool' ORDER BY seq",
            super::entries::ENTRY_COLS
        ))?;
        Ok(st.query_map([chat], super::entries::row_entry)?.collect::<rusqlite::Result<_>>()?)
    }
}

fn row_usage(r: &rusqlite::Row) -> rusqlite::Result<TurnUsage> {
    Ok(TurnUsage {
        bot: r.get(0)?,
        chat: r.get(1)?,
        session: r.get(2)?,
        at: r.get(3)?,
        input: from_sql(r.get(4)?),
        cached_read: from_sql(r.get(5)?),
        cached_write: from_sql(r.get(6)?),
        output: from_sql(r.get(7)?),
        cache: r.get(8)?,
        hit_rate: r.get(9)?,
        cache_writes: r.get(10)?,
    })
}

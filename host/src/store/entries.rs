//! The `entries` table: the transcript of every chat.

use super::model::{Entry, EntryKind, Lane, side_ids};
use super::{Put, Store, logged, next_rev, now_ms, write_kv};
use crate::LockExt;
use anyhow::{Context as _, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::HashSet;
use std::fmt::Write as _;

pub(super) fn row_entry(r: &rusqlite::Row) -> rusqlite::Result<Entry> {
    let data: String = r.get(6)?;
    let mut data = serde_json::from_str(&data).unwrap_or(Value::Null);
    crate::chat::files::stamp_previews(&mut data);
    Ok(Entry {
        seq: r.get(0)?,
        id: r.get(1)?,
        bot_id: r.get(2)?,
        rev: r.get(3)?,
        kind: r.get(4)?,
        turn: r.get(5)?,
        data,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

/// When a message was brought back to a message box (`recallQueued`), as the index `entries_recalled` reads it: an
/// index expression runs on every write, so a row whose data isn't JSON gets NULL here instead of failing the write.
pub(super) const RECALLED: &str = "(CASE WHEN json_valid(data) THEN json_extract(data, '$.recalled') END)";
pub(super) const ENTRY_COLS: &str = "seq, id, bot_id, rev, kind, turn, data, created_at, updated_at";
/// A bot still winding down after its deletion can't leave lines behind (`?2` is the chat).
const LIVE_CHAT: &str = "WHERE NOT EXISTS (SELECT 1 FROM bots WHERE id = ?2 AND deleted = 1)";
/// Leaves out a message the user took back before it went out (`unqueue`): no bot, model or list reads it.
pub(super) const NOT_REMOVED: &str = "json_extract(data, '$.removed') IS NOT 1";
/// Leaves out a `/side` question (`chat::side`): an aside no bot, session, memory or room reads.
const NOT_SIDE: &str = "json_extract(data, '$.side') IS NOT 1";
/// An approval or choice card still waiting: what a thread's cards are to its bot and apps, and what a restart expires.
pub(super) const OPEN_CARD: &str = "(kind = 'permission' AND json_extract(data, '$.status') = 'pending')
  OR (kind = 'notice' AND json_extract(data, '$.decision') = 1 AND json_extract(data, '$.status') = 'pending')";
/// Every card waiting on the user: [`OPEN_CARD`] plus a sign-in, password or connector request, unless a rewind took
/// it. The one answer to "is something waiting on the user": dots, the icon's count, Needs you and a task's card all
/// read it. [`Entry::waits_on_user`] is the same rule for an entry in hand.
///
/// The index `entries_waiting` holds only these rows; a query reads it when this is a condition of its own, not part
/// of an `OR`. Like [`RECALLED`], it runs on every write, so a row whose data isn't JSON doesn't match instead of
/// failing.
pub(super) const WAITING_CARD: &str = "(kind IN ('permission', 'notice') AND CASE WHEN json_valid(data) THEN
  ((json_extract(data, '$.status') = 'pending' AND (kind = 'permission' OR json_extract(data, '$.decision') = 1))
    OR (kind = 'notice' AND json_extract(data, '$.connectionRequest.status') = 'pending'))
  AND json_extract(data, '$.removed') IS NOT 1 END)";
/// A finished agent message a chat's badge counts until it is read ([`CONTENT_REV`]). The index `entries_unread` holds
/// only these rows, as `entries_waiting` does [`WAITING_CARD`]'s.
pub(super) const UNREAD_MESSAGE: &str = "(kind = 'agent' AND CASE WHEN json_valid(data) THEN
  json_extract(data, '$.final') = 1 AND json_extract(data, '$.call') IS NULL
  AND json_extract(data, '$.reactions') IS NULL END)";
/// The rev a message last said something new at: newer than its bot's `read_rev`, it is unread.
pub(super) const CONTENT_REV: &str =
    "(CASE WHEN json_valid(data) THEN COALESCE(json_extract(data, '$.contentRev'), rev) END)";

const PLAN_START_CHOICE: &str = "json_type(data, '$.planStartChoice') IS 'object'";
const ONLY_APPLIED_PLAN_START_CHOICES: &str = "(json_type(data, '$.planStartChoice') IS NOT 'object'
  OR json_extract(data, '$.planStartChoice.outcome') IS 'applied')";
const PLAN_FEEDBACK: &str = "json_type(data, '$.planFeedback') IS 'object'";
const FEEDBACK_ATTEMPT: &str = "(json_extract(data, '$.planFeedbackSending') IS 1
  OR json_extract(data, '$.steering') IS 1)";

#[derive(Clone, Copy)]
pub(crate) enum PlanFeedbackHandoff {
    Writing,
    /// The live relay still owns the turn, including feedback that a nonce retry or restart would not offer again.
    FallbackWriting,
    Sent,
    Failed,
}

impl Entry {
    pub(crate) fn is_plan_start_choice(&self) -> bool {
        self.kind == EntryKind::User.as_str() && self.data["planStartChoice"].is_object()
    }

    pub(crate) fn pending_plan_start_choice(&self) -> bool {
        self.is_plan_start_choice() && self.data["planStartChoice"]["outcome"] == "pending"
    }

    pub(crate) fn queued_applied_plan_start_choice(&self) -> bool {
        self.is_plan_start_choice()
            && self.data["planStartChoice"]["outcome"] == "applied"
            && self.data["status"] == "queued"
            && self.data["removed"] != true
    }

    pub(crate) fn is_plan_feedback(&self) -> bool {
        self.kind == EntryKind::User.as_str() && self.data["planFeedback"].is_object()
    }

    pub(crate) fn pending_plan_feedback(&self) -> Option<(&str, &str)> {
        if !self.is_plan_feedback()
            || self.data["status"] != "queued"
            || self.data["removed"] == true
            || self.data["planFeedbackSending"] == true
            || self.data["steering"] == true
        {
            return None;
        }
        let scope = &self.data["planFeedback"];
        Some((scope["botId"].as_str()?, scope["taskId"].as_str()?))
    }

    fn allows_plan_feedback_handoff(&self, state: PlanFeedbackHandoff) -> bool {
        match state {
            PlanFeedbackHandoff::Writing => self.pending_plan_feedback().is_some(),
            PlanFeedbackHandoff::FallbackWriting => {
                self.is_plan_feedback()
                    && self.data["removed"] != true
                    && self.data["steering"] != true
                    && matches!(self.data["status"].as_str(), Some("queued" | "sent" | "failed"))
            }
            PlanFeedbackHandoff::Sent | PlanFeedbackHandoff::Failed => self.data["planFeedbackSending"] == true,
        }
    }
}

/// Why a request that was running when the host stopped has no reply.
pub const INTERRUPTED: &str = "Interrupted by host restart. Partial work may have happened; check before retrying.";

/// What `expire_pending` closed out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expired {
    /// Every card and send it closed.
    pub closed: usize,
    /// The choice cards among them.
    pub decisions: usize,
}

impl Entry {
    /// Whether this is a card still waiting on the user ([`WAITING_CARD`]).
    pub fn waits_on_user(&self) -> bool {
        let pending = |status: &Value| status == "pending";
        self.data["removed"] != true
            && match self.kind.as_str() {
                "permission" => pending(&self.data["status"]),
                "notice" => {
                    (self.data["decision"] == true && pending(&self.data["status"]))
                        || pending(&self.data["connectionRequest"]["status"])
                }
                _ => false,
            }
    }
}

fn insert_entry(c: &Connection, lane: &Lane, kind: EntryKind, turn: i64, data: &Value) -> Result<Entry> {
    let rev = next_rev(c)?;
    let now = now_ms();
    let id = uuid::Uuid::new_v4().to_string();
    let added = c.execute(
        &format!(
            "INSERT INTO entries(id, bot_id, rev, kind, turn, data, created_at, updated_at)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7 {LIVE_CHAT}"
        ),
        params![id, lane.chat, rev, kind.as_str(), turn, data.to_string(), now],
    )?;
    ensure!(added == 1, "the chat was deleted");
    Ok(Entry {
        id,
        seq: c.last_insert_rowid(),
        bot_id: lane.chat.clone(),
        rev,
        kind: kind.as_str().to_owned(),
        turn,
        data: data.clone(),
        created_at: now,
        updated_at: now,
    })
}

fn entry_by_nonce(c: &Connection, bot_id: &str, nonce: &str) -> rusqlite::Result<Option<Entry>> {
    c.query_row(
        &format!(
            "SELECT {ENTRY_COLS} FROM entries
             WHERE bot_id = ?1 AND kind = 'user' AND json_extract(data, '$.clientNonce') = ?2
             ORDER BY seq DESC LIMIT 1"
        ),
        params![bot_id, nonce],
        row_entry,
    )
    .optional()
}

fn insert_user_entry(
    c: &Connection,
    lane: &Lane,
    turn: i64,
    data: &Value,
    received_since: Option<i64>,
) -> Result<(Entry, bool)> {
    if let Some(nonce) = data["clientNonce"].as_str().filter(|nonce| !nonce.is_empty())
        && let Some(entry) = entry_by_nonce(c, &lane.chat, nonce)?
        && received_since.is_none_or(|since| entry.created_at >= since)
    {
        return Ok((entry, false));
    }
    Ok((insert_entry(c, lane, EntryKind::User, turn, data)?, true))
}

fn read_entry(c: &Connection, id: &str) -> rusqlite::Result<Option<Entry>> {
    c.query_row(&format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?1"), [id], row_entry).optional()
}

fn update_entry_turn(c: &Connection, id: &str, turn: Option<i64>, data: &Value) -> Result<Option<Entry>> {
    let rev = next_rev(c)?;
    c.execute(
        "UPDATE entries SET rev = ?2, data = ?3, updated_at = ?4, turn = COALESCE(?5, turn) WHERE id = ?1",
        params![id, rev, data.to_string(), now_ms(), turn],
    )?;
    Ok(read_entry(c, id)?)
}

/// [`Store::waiting_cards`]'s read, which every event of a bot with work runs too (`entries_waiting`).
pub(super) fn waiting_cards_sql() -> String {
    format!("SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND {WAITING_CARD} ORDER BY seq")
}

impl Store {
    pub fn insert_entry(&self, lane: &Lane, kind: EntryKind, turn: i64, data: &Value) -> Result<Entry> {
        insert_entry(&self.db.locked(), lane, kind, turn, data)
    }

    pub fn insert_user_entry(
        &self,
        lane: &Lane,
        turn: i64,
        data: &Value,
        received_since: Option<i64>,
    ) -> Result<(Entry, bool)> {
        insert_user_entry(&self.db.locked(), lane, turn, data, received_since)
    }

    /// Saves new plan feedback with the expired card and cleared work-box pointer; a duplicate updates neither.
    pub(crate) fn insert_plan_feedback(
        &self,
        lane: &Lane,
        turn: i64,
        data: &Value,
        card: &Entry,
        work_box: (&str, &str),
    ) -> Result<(Entry, Option<Entry>)> {
        self.with_immediate(|tx| {
            let (entry, added) = insert_user_entry(tx, lane, turn, data, None)?;
            if !added {
                return Ok((entry, None));
            }
            ensure!(
                read_entry(tx, &card.id)?.is_some_and(|current| current.rev == card.rev),
                "the plan's start card changed; retry the message"
            );
            let closed = update_entry_turn(tx, &card.id, None, &card.data)
                .context("couldn't expire the start card")?
                .context("the plan's start card is gone")?;
            write_kv(tx, work_box.0, work_box.1).context("couldn't clear the start card from the plan")?;
            Ok((entry, Some(closed)))
        })
    }

    /// Deterministic IDs make routine transcript publication retryable after a crash.
    pub fn insert_entry_once(
        &self,
        id: &str,
        lane: &Lane,
        kind: EntryKind,
        turn: i64,
        data: &Value,
    ) -> Result<(Entry, bool)> {
        // Immediate, since it reads before it writes: SQLite refuses a read that turns into a write at once, without
        // waiting, while another connection writes, and the entry would be lost.
        self.with_immediate(|tx| {
            if let Some(entry) =
                tx.query_row(&format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?"), [id], row_entry).optional()?
            {
                return Ok((entry, false));
            }
            let rev = next_rev(tx)?;
            let now = now_ms();
            let added = tx.execute(&format!("INSERT INTO entries(id, bot_id, rev, kind, turn, data, created_at, updated_at) SELECT ?1, ?2, ?3, ?4, ?7, ?5, ?6, ?6 {LIVE_CHAT}"),
                params![id, lane.chat, rev, kind.as_str(), data.to_string(), now, turn])?;
            ensure!(added == 1, "the chat was deleted");
            let entry = tx.query_row(&format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?"), [id], row_entry)?;
            Ok((entry, true))
        })
    }

    pub fn update_entry(&self, id: &str, data: &Value) -> Result<Option<Entry>> {
        self.update_entry_turn(id, None, data)
    }

    /// [`Self::update_entry`] that also moves the entry into `turn` when given (a queued message on its way out).
    pub fn update_entry_turn(&self, id: &str, turn: Option<i64>, data: &Value) -> Result<Option<Entry>> {
        update_entry_turn(&self.db.locked(), id, turn, data)
    }

    /// Updates `entries` (each stamped with the next rev), deletes the `delete` kv rows, saves the `set` ones and writes
    /// the `put` durable rows in one transaction, so a crash keeps all of it or none; the entries as updated.
    pub fn update_entries_kv(
        &self,
        entries: &[(String, Value)],
        delete: &[String],
        set: &[(String, String)],
        put: &[Put],
    ) -> Result<Vec<Entry>> {
        self.update_entries_kv_with_notices(entries, delete, set, put, &[])
    }

    /// Like [`Self::update_entries_kv`], also appending notices at each chat's live turn in the same transaction.
    pub(crate) fn update_entries_kv_with_notices(
        &self,
        entries: &[(String, Value)],
        delete: &[String],
        set: &[(String, String)],
        put: &[Put],
        notices: &[(&str, Value)],
    ) -> Result<Vec<Entry>> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let mut updated = Vec::with_capacity(entries.len() + notices.len());
        for (id, data) in entries {
            let rev = next_rev(&tx)?;
            tx.execute(
                "UPDATE entries SET rev = ?2, data = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, rev, data.to_string(), now_ms()],
            )?;
            updated.extend(
                tx.query_row(&format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?1"), [id], row_entry).optional()?,
            );
        }
        for k in delete {
            tx.execute("DELETE FROM kv WHERE k = ?1", [k])?;
        }
        for (k, v) in set {
            write_kv(&tx, k, v)?;
        }
        for (chat, data) in notices {
            let turn = live_turn(&tx, chat)?;
            updated.push(insert_entry(&tx, &Lane::main(chat), EntryKind::Notice, turn, data)?);
        }
        for row in put {
            row.apply(&tx)?;
        }
        tx.commit()?;
        Ok(updated)
    }

    /// A rewind (`agent::bot::rewind`): takes back every entry of `bot_id`'s chat from `from_seq` on, in one
    /// transaction, each stamped with the next rev and marked `removed` (what every client already hides, and no
    /// bot, model or list reads) and `rewound`. The entries as updated, oldest first. Of those, entries of a turn before
    /// `from_turn` stay: a message queued while the turn before ran is stored before that turn's later steps and
    /// reply. The host's own messages of turn 0 (a sign-in's go-on, `market::requests`) and their replies go.
    pub fn rewind_entries(&self, bot_id: &str, from_seq: i64, from_turn: i64) -> Result<Vec<Entry>> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let ids: Vec<String> = {
            let mut st = tx.prepare(&format!(
                "SELECT id FROM entries WHERE bot_id = ?1 AND {NOT_REMOVED}
                   AND seq >= ?2 AND (turn >= ?3 OR turn = 0) ORDER BY seq"
            ))?;
            st.query_map(params![bot_id, from_seq, from_turn], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let mut updated = Vec::with_capacity(ids.len());
        for id in ids {
            let rev = next_rev(&tx)?;
            tx.execute(
                "UPDATE entries SET rev = ?2, updated_at = ?3,
                   data = json_set(data, '$.removed', json('true'), '$.rewound', json('true')) WHERE id = ?1",
                params![id, rev, now_ms()],
            )?;
            updated.push(tx.query_row(&format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?1"), [&id], row_entry)?);
        }
        tx.commit()?;
        Ok(updated)
    }

    /// Moves an entry back in time, for tests of what happens to old entries.
    #[cfg(test)]
    pub fn backdate_entry(&self, id: &str, created_at: i64) {
        let c = self.db.locked();
        c.execute("UPDATE entries SET created_at = ?2 WHERE id = ?1", params![id, created_at]).expect("backdate");
    }

    pub fn entry(&self, id: &str) -> Option<Entry> {
        logged("entry", read_entry(&self.db.locked(), id)).flatten()
    }

    pub(crate) fn read_entry(&self, id: &str) -> Result<Option<Entry>> {
        Ok(read_entry(&self.db.locked(), id)?)
    }

    /// Whether `bot_id`'s chat holds a card of artifact `artifact` (`chat::artifacts`).
    pub fn has_artifact_card(&self, bot_id: &str, artifact: &str) -> bool {
        let c = self.db.locked();
        let row = c.query_row(
            &format!(
                "SELECT 1 FROM entries WHERE bot_id = ?1 AND json_extract(data, '$.artifact.id') = ?2 AND {NOT_REMOVED} LIMIT 1"
            ),
            params![bot_id, artifact],
            |_| Ok(()),
        );
        logged("artifact card", row.optional()).is_some_and(|found| found.is_some())
    }

    pub fn find_by_nonce(&self, bot_id: &str, nonce: &str) -> Option<Entry> {
        logged("entry by nonce", entry_by_nonce(&self.db.locked(), bot_id, nonce)).flatten()
    }

    /// The messages brought back to a message box (`recallQueued`) before `cutoff`, whose files may be left over.
    pub fn recalled_before(&self, cutoff: i64) -> Vec<Entry> {
        let c = self.db.locked();
        let rows = c
            // The partial index `entries_recalled` holds only these rows, so the hourly sweep reads no other.
            .prepare(&format!("SELECT {ENTRY_COLS} FROM entries WHERE {RECALLED} IS NOT NULL AND {RECALLED} < ?1"))
            .and_then(|mut st| st.query_map([cutoff], row_entry)?.collect::<rusqlite::Result<Vec<_>>>());
        logged("recalled entries", rows).unwrap_or_default()
    }

    /// Whether a message of `bot_id`'s that the chat still shows, or one recalled at `recalled_since` or later, names
    /// upload `upload`.
    pub fn upload_in_use(&self, bot_id: &str, upload: &str, recalled_since: i64) -> bool {
        let c = self.db.locked();
        let row = c.query_row(
            &format!(
                "SELECT 1 FROM entries, json_each(entries.data, '$.attachments') AS a
                 WHERE bot_id = ?1 AND ({NOT_REMOVED} OR json_extract(data, '$.recalled') >= ?3)
                 AND lower(json_extract(a.value, '$.id')) = lower(?2) LIMIT 1"
            ),
            params![bot_id, upload, recalled_since],
            |_| Ok(()),
        );
        // Unsure counts as in use: a file is never deleted on a guess.
        logged("upload in use", row.optional()).is_none_or(|found| found.is_some())
    }

    /// What a voice call carried in `bot_id`'s chat (`chat::calls`), oldest first: its messages and final replies.
    /// The newest `limit` of them.
    pub fn call_entries(&self, bot_id: &str, call: &str, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND json_extract(data, '$.call') = ?2 AND
               (kind = 'user' OR (kind = 'agent' AND json_extract(data, '$.final') = 1))
             ORDER BY seq DESC LIMIT ?3"
        ))?;
        let mut rows: Vec<Entry> =
            st.query_map(params![bot_id, call, limit], row_entry)?.collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok(rows)
    }

    pub fn max_turn(&self, bot_id: &str) -> i64 {
        let c = self.db.locked();
        let n = c.query_row("SELECT COALESCE(MAX(turn), 0) FROM entries WHERE bot_id = ?1", [bot_id], |r| r.get(0));
        logged("max turn", n).unwrap_or(0)
    }

    /// The turn the chat is on: [`Self::max_turn`] without the queued messages, which already hold the turns after
    /// it. What every client takes as the running turn, so an aside (`chat::side`) stamped with it moves nothing.
    pub fn live_turn(&self, bot_id: &str) -> i64 {
        logged("live turn", live_turn(&self.db.locked(), bot_id)).unwrap_or(0)
    }

    /// Whether the agent used a tool in `turn` of `bot_id`'s chat that may have changed something:
    /// reading, searching, fetching and thinking don't count (ACP tool kinds).
    pub fn acted_in_turn(&self, bot_id: &str, turn: i64) -> Result<bool> {
        let c = self.db.locked();
        Ok(c.query_row(
            "SELECT EXISTS(SELECT 1 FROM entries WHERE bot_id = ?1 AND turn = ?2 AND kind = 'tool'
             AND COALESCE(json_extract(data, '$.toolKind'), 'other') NOT IN ('read', 'search', 'fetch', 'think'))",
            params![bot_id, turn],
            |r| r.get(0),
        )?)
    }

    /// Entries changed after `since`, in the chats clients list: a thread's transcript is fetched by itself
    /// (`threadEntries`). A fresh client (`since == 0`) only gets the
    /// newest `cap` entries per bot and pages older ones in with `history`.
    pub fn entries_since(&self, since: i64, cap: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let threads = side_ids("bot_id");
        let sql = if since == 0 {
            format!(
                "SELECT {ENTRY_COLS} FROM (SELECT *, ROW_NUMBER() OVER (PARTITION BY bot_id ORDER BY seq DESC) AS rn FROM entries
                   WHERE NOT {threads})
                 WHERE rn <= ?2 AND rev > ?1 ORDER BY seq"
            )
        } else {
            format!("SELECT {ENTRY_COLS} FROM entries WHERE rev > ?1 AND ?2 > 0 AND NOT {threads} ORDER BY seq")
        };
        let mut st = c.prepare(&sql)?;
        Ok(st.query_map(params![since, cap], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Older entries of a chat, without the messages taken back: a client hears of those through `entries_since`.
    pub fn history(&self, bot_id: &str, before_seq: i64, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND seq < ?2 AND {NOT_REMOVED}
             ORDER BY seq DESC LIMIT ?3"
        ))?;
        let mut rows: Vec<Entry> =
            st.query_map(params![bot_id, before_seq, limit], row_entry)?.collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// When `bot_id`'s chat last gained or changed an entry, however far back the changed one is. None: it has none.
    pub fn last_change(&self, bot_id: &str) -> Result<Option<i64>> {
        Ok(self
            .db
            .locked()
            .query_row("SELECT MAX(updated_at) FROM entries WHERE bot_id = ?1", [bot_id], |r| r.get(0))?)
    }

    /// The chat's last `limit` messages with text, the user's and the bot's (narration too), oldest first: what a
    /// `/side` question is answered from (`chat::side`), without steps or earlier asides.
    pub fn recent_talk(&self, bot_id: &str, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND kind IN ('user', 'agent') AND {NOT_REMOVED}
               AND {NOT_SIDE} AND {ONLY_APPLIED_PLAN_START_CHOICES} AND TRIM(COALESCE(json_extract(data, '$.text'), '')) <> ''
             ORDER BY seq DESC LIMIT ?2"
        ))?;
        let mut rows: Vec<Entry> = st.query_map(params![bot_id, limit], row_entry)?.collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// A chat's messages with files (shared by a bot, attached by the user), newest first: its Library.
    // ponytail: scans the chat's entries without an index; add one if a long chat's Library gets slow.
    pub fn file_messages(&self, bot_id: &str, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND {NOT_REMOVED}
               AND (json_array_length(data, '$.files') > 0 OR json_array_length(data, '$.attachments') > 0)
             ORDER BY seq DESC LIMIT ?2"
        ))?;
        Ok(st.query_map(params![bot_id, limit], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// The user's own messages in `bot_id`'s chat that still wait for their turn (not what the host wrote there, but
    /// what a thread's chat passed on to it, `relay`, or its conflict notice, `overlap`), oldest first.
    pub fn queued_messages(&self, bot_id: &str) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND kind = 'user'
               AND json_extract(data, '$.status') = 'queued'
               AND (COALESCE(json_extract(data, '$.from'), '') != 'host' OR json_extract(data, '$.relay') = 1
                    OR json_extract(data, '$.overlap') = 1)
             ORDER BY seq"
        ))?;
        Ok(st.query_map([bot_id], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn pending_plan_feedback(&self) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE kind = 'user' AND {PLAN_FEEDBACK}
             AND json_extract(data, '$.status') = 'queued' AND {NOT_REMOVED} AND NOT {FEEDBACK_ATTEMPT}
             ORDER BY seq"
        ))?;
        Ok(st.query_map([], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn mark_plan_feedback_handoff(
        &self,
        ids: &[String],
        state: PlanFeedbackHandoff,
        inflight: Option<&Put>,
    ) -> Result<Vec<Entry>> {
        self.with_immediate(|tx| {
            let mut updated = Vec::with_capacity(ids.len());
            for id in ids {
                let mut entry = read_entry(tx, id)?.context("plan feedback is gone")?;
                ensure!(entry.allows_plan_feedback_handoff(state), "plan feedback changed before handoff");
                let writing = matches!(state, PlanFeedbackHandoff::Writing | PlanFeedbackHandoff::FallbackWriting);
                entry.data["planFeedbackSending"] = writing.into();
                entry.data["status"] =
                    if matches!(state, PlanFeedbackHandoff::Sent) || entry.data["status"] == "sent" {
                        "sent"
                    } else if writing {
                        "queued"
                    } else {
                        "failed"
                    }
                    .into();
                updated.push(update_entry_turn(tx, id, None, &entry.data)?.context("plan feedback is gone")?);
            }
            if let Some(row) = inflight {
                row.apply(tx)?;
            }
            Ok(updated)
        })
    }

    /// Cards still waiting for the user to sign in to agent `backend`, oldest first; not one a rewind took back.
    pub fn pending_sign_ins(&self, backend: &str) -> Result<Vec<Entry>> {
        self.waiting_where(
            "json_extract(data, '$.connectionRequest.kind') = 'agent'
               AND json_extract(data, '$.connectionRequest.status') = 'pending'
               AND json_extract(data, '$.connectionRequest.backend') = ?1",
            [backend],
        )
    }

    /// The pending folder trust cards of agent `backend` (`market::folder_trust`), in any chat.
    pub fn pending_folder_trusts(&self, backend: &str) -> Result<Vec<Entry>> {
        self.waiting_where(
            "json_extract(data, '$.connectionRequest.kind') = 'folderTrust'
               AND json_extract(data, '$.connectionRequest.status') = 'pending'
               AND json_extract(data, '$.connectionRequest.backend') = ?1",
            [backend],
        )
    }

    /// Bot `bot`'s pending agent sign-in cards, whatever agent each waits on, in any chat (a room's included), but
    /// not its background threads' (marked as the thread's task) nor one a rewind took. Read as each turn ends.
    pub fn pending_sign_ins_of(&self, bot: &str) -> Result<Vec<Entry>> {
        self.waiting_where(
            "json_extract(data, '$.connectionRequest.kind') = 'agent'
               AND json_extract(data, '$.connectionRequest.status') = 'pending'
               AND json_extract(data, '$.connectionRequest.botId') = ?1
               AND json_extract(data, '$.thread.id') IS NULL",
            [bot],
        )
    }

    /// The cards waiting on the user ([`WAITING_CARD`]) that also meet `condition`, oldest first. Read through the
    /// index, which SQLite must use or fail: a pass over every entry under the store's lock takes minutes once the
    /// disk is busy, and everything else waits (#1117).
    fn waiting_where(&self, condition: &str, params: impl rusqlite::Params) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries INDEXED BY entries_waiting
             WHERE {WAITING_CARD} AND {condition} ORDER BY seq"
        ))?;
        Ok(st.query_map(params, row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// The cards in `chat` that wait on the user, oldest first.
    pub fn waiting_cards(&self, chat: &str) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&waiting_cards_sql())?;
        Ok(st.query_map([chat], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Password, login and connector requests still waiting since before `cutoff`. An agent's sign-in card isn't one:
    /// it waits until the agent is signed in (`market::agent_sign_in`). Nor is one a rewind took back.
    pub fn requests_waiting_since_before(&self, cutoff: i64) -> Result<Vec<Entry>> {
        self.waiting_where(
            "created_at < ?1 AND json_extract(data, '$.connectionRequest.status') = 'pending'
               AND json_extract(data, '$.connectionRequest.kind') NOT IN ('agent', 'folderTrust')",
            [cutoff],
        )
    }

    /// The approval and choice cards thread `thread` put in `bot_id`'s chat that still wait on the user, oldest
    /// first.
    pub fn open_cards(&self, bot_id: &str, thread: &str) -> Result<Vec<Entry>> {
        self.waiting_where(
            &format!("bot_id = ?1 AND ({OPEN_CARD}) AND json_extract(data, '$.thread.id') = ?2"),
            [bot_id, thread],
        )
    }

    /// Chat-visible messages (the user's, final replies) in `bot_id`'s chat that
    /// contain every term (case-insensitive for ASCII), newest first, from `from` (a `seq`) back.
    // ponytail: substring scan, no index (CJK needs no tokenizer this way): 0.6 s over 180k messages of one bot.
    // An FTS5 trigram table once a bot's search passes a second.
    pub fn search_messages(&self, bot_id: &str, terms: &[String], from: Option<i64>, limit: i64) -> Result<Vec<Entry>> {
        let mut sql = format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND seq <= ?3 AND {NOT_REMOVED} AND {NOT_SIDE} AND {ONLY_APPLIED_PLAN_START_CHOICES} AND
               (kind = 'user' OR (kind = 'agent' AND json_extract(data, '$.final') = 1))"
        );
        for i in 0..terms.len() {
            let _ = write!(sql, " AND instr(lower(json_extract(data, '$.text')), ?{}) > 0", i + 4);
        }
        sql.push_str(" ORDER BY seq DESC LIMIT ?2");
        let mut args: Vec<rusqlite::types::Value> =
            vec![bot_id.to_owned().into(), limit.into(), from.unwrap_or(i64::MAX).into()];
        args.extend(terms.iter().map(|t| t.to_lowercase().into()));
        let c = self.db.locked();
        let mut st = c.prepare(&sql)?;
        Ok(st.query_map(rusqlite::params_from_iter(args), row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Messages in `bot_id`'s chat after `after_seq`, oldest first: the
    /// user's, final replies and voice calls' transcripts; and in the `groups` it is in, the user's messages, calls'
    /// transcripts and its own replies (every chat shares one `seq`). Dreaming reads these.
    pub fn conversation_since(
        &self,
        bot_id: &str,
        groups: &[String],
        after_seq: i64,
        limit: i64,
    ) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE seq > ?2 AND {NOT_REMOVED} AND {NOT_SIDE} AND {ONLY_APPLIED_PLAN_START_CHOICES} AND
               ((bot_id = ?1 AND (kind = 'user' OR (kind = 'agent' AND json_extract(data, '$.final') = 1)
                  OR (kind = 'notice' AND json_extract(data, '$.transcript') IS NOT NULL)))
                OR (bot_id IN (SELECT value FROM json_each(?4)) AND (kind = 'user'
                  OR (kind = 'notice' AND json_extract(data, '$.transcript') IS NOT NULL)
                  OR (kind = 'agent' AND json_extract(data, '$.final') = 1 AND json_extract(data, '$.author') = ?1))))
             ORDER BY seq LIMIT ?3"
        ))?;
        let groups = serde_json::to_string(groups)?;
        Ok(st.query_map(params![bot_id, after_seq, limit, groups], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// The newest entry of a bot's chat.
    pub fn last_seq(&self, bot_id: &str) -> i64 {
        let c = self.db.locked();
        logged(
            "last seq",
            c.query_row("SELECT COALESCE(MAX(seq), 0) FROM entries WHERE bot_id = ?1", [bot_id], |r| r.get(0)),
        )
        .unwrap_or(0)
    }

    /// Chat-visible messages (the user's, final replies) in `lane` after `after_seq`, oldest first.
    pub fn messages_after(&self, lane: &Lane, after_seq: i64, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND seq > ?2 AND {NOT_REMOVED} AND {NOT_SIDE} AND {ONLY_APPLIED_PLAN_START_CHOICES} AND
               (kind = 'user' OR (kind = 'agent' AND json_extract(data, '$.final') = 1))
             ORDER BY seq DESC LIMIT ?3"
        ))?;
        let mut rows: Vec<Entry> =
            st.query_map(params![lane.chat, after_seq, limit], row_entry)?.collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// The newest `limit` tool calls of the work done in `lane` after `after_seq`, newest first: what a handoff's
    /// ledger reads. Not the bot's own bookkeeping (a message sent, a memory kept), nor turn `except_turn`'s calls.
    pub fn tools_after(&self, lane: &Lane, after_seq: i64, except_turn: Option<i64>, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND seq > ?2 AND {NOT_REMOVED} AND kind = 'tool'
               AND (?3 IS NULL OR turn != ?3) AND json_extract(data, '$.bookkeeping') IS NOT 1
             ORDER BY seq DESC LIMIT ?4"
        ))?;
        let rows = st.query_map(params![lane.chat, after_seq, except_turn, limit], row_entry)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The newest `kind` entry in `lane` after `after_seq`.
    pub fn last_of_kind(&self, lane: &Lane, kind: EntryKind, after_seq: i64) -> Option<Entry> {
        let c = self.db.locked();
        let row = c.query_row(
            &format!(
                "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND kind = ?2 AND seq > ?3 AND {NOT_REMOVED}
                 ORDER BY seq DESC LIMIT 1"
            ),
            params![lane.chat, kind.as_str(), after_seq],
            row_entry,
        );
        logged("last entry of kind", row.optional()).flatten()
    }

    /// The `seq` of `bot`'s last reply in `lane` (0 if it hasn't spoken there); its lines about a task it started
    /// from a group (`chat::group::work`) are the host's, not replies, and leave its read position.
    pub fn last_spoke(&self, lane: &Lane, bot: &str) -> i64 {
        let c = self.db.locked();
        let n = c.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM entries WHERE bot_id = ?1 AND kind = 'agent'
               AND json_extract(data, '$.final') = 1 AND json_extract(data, '$.author') = ?2
               AND json_extract(data, '$.groupTask') IS NULL",
            params![lane.chat, bot],
            |r| r.get(0),
        );
        logged("last spoke", n).unwrap_or(0)
    }

    /// `bot_id`'s newest finished agent reply, however many steps came after it.
    pub fn last_reply(&self, bot_id: &str) -> Option<Entry> {
        let c = self.db.locked();
        let row = c.query_row(
            &format!(
                "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND kind = 'agent'
                   AND json_extract(data, '$.final') = 1 AND {NOT_REMOVED} ORDER BY seq DESC LIMIT 1"
            ),
            [bot_id],
            row_entry,
        );
        logged("last reply", row.optional()).flatten()
    }

    /// The requests between bots still open (their message in the conversation), oldest first, which
    /// `chat::team::restart` settles at start.
    pub fn open_requests(&self) -> Result<Vec<Entry>> {
        self.requests_where("json_extract(data, '$.request.status') IN ('queued', 'sent')")
    }

    /// Requests whose outcome their asker's turn never took (`relaying`), oldest first.
    pub fn unrelayed_replies(&self) -> Result<Vec<Entry>> {
        self.requests_where("json_extract(data, '$.request.relaying') = 1")
    }

    /// The rows of threads' questions to their bot's chat (`chat::work::ask_chat`) the last host left open.
    pub fn open_asks(&self) -> Result<Vec<Entry>> {
        self.entries_where(
            "notice",
            "json_extract(data, '$.conversation.lead') = 'asked' \
             AND json_extract(data, '$.conversation.status') IN ('queued', 'sent')",
        )
    }

    fn requests_where(&self, condition: &str) -> Result<Vec<Entry>> {
        self.entries_where("agent", condition)
    }

    // ponytail: scans entries without an index, once per host start.
    fn entries_where(&self, kind: &str, condition: &str) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st =
            c.prepare(&format!("SELECT {ENTRY_COLS} FROM entries WHERE kind = '{kind}' AND {condition} ORDER BY seq"))?;
        Ok(st.query_map([], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn unrestored_plan_start_choices(&self) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE kind = 'user' AND {PLAN_START_CHOICE}
              AND (json_extract(data, '$.planStartChoice.outcome') = 'pending' OR json_extract(data, '$.status') = 'queued')
              ORDER BY seq"
        ))?;
        Ok(st.query_map([], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn applied_plan_start_choice(&self, thread: &str, bot: &str, task: &str, version: i64) -> Result<bool> {
        Ok(self.db.locked().query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM entries WHERE bot_id = ?1 AND kind = 'user' AND {NOT_REMOVED}
                 AND json_extract(data, '$.planStartChoice.botId') = ?2
                 AND json_extract(data, '$.planStartChoice.taskId') = ?3
                 AND json_extract(data, '$.planStartChoice.version') = ?4
                 AND json_extract(data, '$.planStartChoice.outcome') = 'applied'
                 AND json_extract(data, '$.planStartChoice.choice') <> ?5)"
            ),
            params![thread, bot, task, version, crate::chat::work::plan::start::NOT_YET],
            |row| row.get(0),
        )?)
    }

    /// Ordinary queued messages, oldest first; decisions and plan feedback recover separately.
    pub fn queued_at_start(&self) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE kind = 'user' AND json_extract(data, '$.status') = 'queued'
               AND {NOT_REMOVED} AND NOT {PLAN_FEEDBACK} AND NOT {PLAN_START_CHOICE}
              ORDER BY seq"
        ))?;
        Ok(st.query_map([], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// The user's messages still queued in a bot's chat, up to the entry `seq`.
    pub fn queued_until(&self, bot_id: &str, seq: i64) -> Vec<Entry> {
        let c = self.db.locked();
        let read = || -> rusqlite::Result<Vec<Entry>> {
            let mut st = c.prepare_cached(&format!(
                "SELECT {ENTRY_COLS} FROM entries
                  WHERE bot_id = ?1 AND seq <= ?2 AND kind = 'user' AND json_extract(data, '$.status') = 'queued'
                    AND {NOT_REMOVED}
                  ORDER BY seq"
            ))?;
            st.query_map(params![bot_id, seq], row_entry)?.collect()
        };
        logged("queued messages", read()).unwrap_or_default()
    }

    /// [`Self::expire_pending_but`] with no extra cards to keep open.
    #[cfg(test)]
    pub fn expire_pending(&self) -> Result<Expired> {
        self.expire_pending_but(&HashSet::new())
    }

    /// Codync's own actions' cards still waiting, each with its action's id (`crate::actions::restore`).
    pub fn open_action_cards(&self) -> Result<Vec<(String, String)>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT id, json_extract(data, '$.action') FROM entries
              WHERE ({OPEN_CARD}) AND json_extract(data, '$.action') IS NOT NULL"
        ))?;
        Ok(st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Approval and choice cards left `pending` by a crash or restart that no one can answer any more close; returns
    /// how many. These stay open: Codync's own actions' (rows of theirs, `crate::actions::restore`), `request_decision`'s
    /// (its answer is the bot's next message, `Actor::reopen_card`), a plan's start (the host answers it alone) and the
    /// `kept` cards (of adopted agents or deferred typed plan choices). Uncertain plan sends are settled here;
    /// ordinary queued messages and requests between bots recover separately.
    pub fn expire_pending_but(&self, kept: &HashSet<String>) -> Result<Expired> {
        let ids: Vec<String> = {
            let c = self.db.locked();
            // Codync's own actions' cards are rows of theirs, which outlive the host (`crate::actions::restore`).
            let mut st = c.prepare(&format!(
                "SELECT id FROM entries WHERE (({OPEN_CARD}) AND json_extract(data, '$.action') IS NULL)
                  OR (kind = 'user' AND {PLAN_FEEDBACK} AND {FEEDBACK_ATTEMPT}
                      AND json_extract(data, '$.status') IN ('queued', 'sent'))
                  OR (kind = 'notice' AND json_extract(data, '$.delegationId') IS NOT NULL
                      AND json_extract(data, '$.status') IN ('queued', 'sent'))"
            ))?;
            st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let (mut closed, mut decisions) = (0, 0);
        // The chats whose badge counted a card that closes here (`Store::badge`).
        let mut badged = std::collections::BTreeSet::new();
        for id in ids.iter().filter(|id| !kept.contains(*id)) {
            let entry = self.entry(id);
            if entry.as_ref().is_some_and(crate::chat::decision::outlives_host) {
                continue;
            }
            closed += 1;
            if let Some(mut e) = entry {
                if e.waits_on_user() {
                    badged.insert(e.bot_id.clone());
                }
                let status = if crate::chat::decision::is_card(&e) {
                    crate::chat::decision::mark_expired(&mut e.data, crate::chat::decision::Expiry::Restart.text());
                    self.update_entry(id, &e.data)?;
                    decisions += 1;
                    continue;
                } else if e.kind == EntryKind::Notice.as_str() {
                    let heading = e.data["heading"].as_str().unwrap_or("Bot request");
                    e.data["text"] = format!("{heading}\n{INTERRUPTED}").into();
                    e.data["style"] = "error".into();
                    "failed"
                } else if e.kind == EntryKind::User.as_str() {
                    let already_sent = e.data["planFeedbackSending"] == true && e.data["status"] == "sent";
                    e.data["steering"] = false.into();
                    e.data["planFeedbackSending"] = false.into();
                    if already_sent { "sent" } else { "failed" }
                } else {
                    "expired"
                };
                e.data["status"] = status.into();
                self.update_entry(id, &e.data)?;
            }
        }
        for chat in badged {
            // A thread's card counts on its bot: resync that one.
            let owner = self.bot(&chat)?.and_then(|row| row.config.thread_of);
            self.touch_bot(owner.as_deref().unwrap_or(&chat))?;
        }
        Ok(Expired { closed, decisions })
    }
}

fn live_turn(c: &Connection, bot_id: &str) -> rusqlite::Result<i64> {
    c.query_row(
        &format!(
            "SELECT COALESCE(MAX(turn), 0) FROM entries
             WHERE bot_id = ?1 AND json_extract(data, '$.status') IS NOT 'queued' AND {NOT_REMOVED}"
        ),
        [bot_id],
        |r| r.get(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::temp_store;
    use serde_json::json;

    /// What an agent said as another process writes the database waits for it, rather than being lost.
    #[test]
    fn an_entry_added_once_waits_for_another_connections_write() {
        let dir = std::env::temp_dir().join(format!("codync-store-busy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("codync.db");
        let s = Store::open(&path).unwrap();
        let other = Connection::open(&path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE; INSERT INTO kv(k, v) VALUES ('other', '1')").unwrap();
        let (entry, added) = std::thread::scope(|scope| {
            let data = json!({"text": "21 "});
            let adding =
                scope.spawn(move || (s.insert_entry_once("line-21", &Lane::main("b"), EntryKind::Agent, 1, &data), s));
            std::thread::sleep(std::time::Duration::from_millis(300));
            other.execute_batch("COMMIT").unwrap();
            adding.join().unwrap().0.expect("the entry is kept")
        });
        assert!(added);
        assert_eq!(entry.data["text"], "21 ");
        // Windows deletes no file that is still open.
        drop(other);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn restart_does_not_replay_an_interrupted_plan_feedback_fallback() {
        use PlanFeedbackHandoff::{Failed, FallbackWriting, Sent, Writing};

        let store = temp_store();
        let feedback = || {
            store
                .insert_entry(
                    &Lane::main("thread"),
                    EntryKind::User,
                    1,
                    &json!({"status": "queued", "planFeedback": {"botId": "owner", "taskId": "plan"}}),
                )
                .unwrap()
                .id
        };
        let (undelivered, delivered, waiting) = (feedback(), feedback(), feedback());
        let handoff = |id: &String, state| store.mark_plan_feedback_handoff(std::slice::from_ref(id), state, None);
        handoff(&undelivered, Writing).unwrap();
        handoff(&undelivered, Failed).unwrap();
        assert!(handoff(&undelivered, Writing).is_err(), "a new send cannot retry a failed write");
        handoff(&delivered, Writing).unwrap();
        handoff(&delivered, Sent).unwrap();
        handoff(&delivered, FallbackWriting).unwrap();
        assert_eq!(handoff(&delivered, Failed).unwrap()[0].data["status"], "sent", "the first receipt still counts");
        handoff(&delivered, FallbackWriting).unwrap();
        handoff(&undelivered, FallbackWriting).unwrap();

        store.expire_pending().unwrap();
        assert_eq!(store.entry(&undelivered).unwrap().data["status"], "failed");
        assert_eq!(store.entry(&delivered).unwrap().data["status"], "sent");
        let pending = store.pending_plan_feedback().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, waiting);
        assert!(store.queued_at_start().unwrap().is_empty(), "saved plan feedback only uses its own recovery path");
    }

    #[test]
    fn a_rewind_takes_back_what_came_after_the_message_but_the_turn_before() {
        let s = temp_store();
        let main = Lane::main("b");
        let add = |kind, turn, text: &str| s.insert_entry(&main, kind, turn, &json!({"text": text})).unwrap().id;
        let texts = |v: Vec<Entry>| -> Vec<String> {
            v.into_iter().map(|e| e.data["text"].as_str().unwrap().to_owned()).collect()
        };
        add(EntryKind::User, 1, "one");
        // Queued while turn 1 ran, so stored before that turn's reply, which stays.
        let queued = s.entry(&add(EntryKind::User, 2, "queued")).unwrap();
        add(EntryKind::Agent, 1, "one's answer");
        add(EntryKind::Agent, 2, "queued's answer");
        add(EntryKind::User, 0, "go on after the sign-in");
        add(EntryKind::Agent, 0, "went on");
        let gone = texts(s.rewind_entries("b", queued.seq, queued.turn).unwrap());
        assert_eq!(gone, ["queued", "queued's answer", "go on after the sign-in", "went on"]);

        // A choice pressed late on an older turn's card: what came before it stays, whatever its turn.
        add(EntryKind::User, 3, "three");
        let choice = s.entry(&add(EntryKind::User, 1, "picked A")).unwrap();
        add(EntryKind::Agent, 3, "three's answer");
        assert_eq!(texts(s.rewind_entries("b", choice.seq, choice.turn).unwrap()), ["picked A", "three's answer"]);
        // A turn-0 point takes back everything after it.
        add(EntryKind::User, 4, "four");
        let zero = s.entry(&add(EntryKind::User, 0, "answer on a go-on")).unwrap();
        add(EntryKind::Agent, 4, "four's answer");
        assert_eq!(texts(s.rewind_entries("b", zero.seq, zero.turn).unwrap()), ["answer on a go-on", "four's answer"]);
    }

    #[test]
    fn a_chats_last_change_is_seen_on_an_old_entry_too() {
        let s = temp_store();
        assert_eq!(s.last_change("b").unwrap(), None);
        let add = |text: &str| s.insert_entry(&Lane::main("b"), EntryKind::Tool, 1, &json!({"title": text})).unwrap();
        let long = add("a long call");
        for i in 0..60 {
            add(&format!("call {i}"));
        }
        let before = s.last_change("b").unwrap().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        s.update_entry(&long.id, &json!({"title": "a long call", "output": "more"})).unwrap();
        assert!(s.last_change("b").unwrap().unwrap() > before);
    }

    #[test]
    fn history_search_matches_every_term_in_chat_messages() {
        let s = temp_store();
        let main = Lane::main("b1");
        s.insert_entry(&main, EntryKind::User, 1, &json!({"text": "我們用 Swift 6 寫 Codync"})).unwrap();
        s.insert_entry(&main, EntryKind::Agent, 1, &json!({"text": "swift narration", "final": false})).unwrap();
        s.insert_entry(&main, EntryKind::Agent, 1, &json!({"text": "Swift 6 strict mode is on", "final": true}))
            .unwrap();
        s.insert_entry(&Lane::main("b2"), EntryKind::User, 1, &json!({"text": "Swift 6 elsewhere"})).unwrap();
        let texts = |terms: &[&str]| -> Vec<String> {
            let terms: Vec<String> = terms.iter().map(|t| (*t).to_owned()).collect();
            s.search_messages("b1", &terms, None, 10)
                .unwrap()
                .into_iter()
                .map(|e| e.data["text"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(texts(&["SWIFT", "6"]), ["Swift 6 strict mode is on", "我們用 Swift 6 寫 Codync"]);
        assert_eq!(texts(&["codync", "寫"]), ["我們用 Swift 6 寫 Codync"]);
        assert_eq!(texts(&["narration"]).len(), 0);
    }

    #[test]
    fn history_search_reads_back_from_a_message() {
        let s = temp_store();
        let main = Lane::main("b1");
        let seqs: Vec<i64> = (1..=4)
            .map(|i| s.insert_entry(&main, EntryKind::User, 1, &json!({"text": format!("note {i}")})).unwrap().seq)
            .collect();
        let texts = |terms: &[String], from| -> Vec<String> {
            let rows = s.search_messages("b1", terms, from, 2).unwrap();
            rows.into_iter().map(|e| e.data["text"].as_str().unwrap().to_owned()).collect()
        };
        assert_eq!(texts(&[], Some(seqs[2])), ["note 3", "note 2"], "starts at the message itself");
        assert_eq!(texts(&["1".to_owned()], Some(seqs[2])), ["note 1"]);
        assert_eq!(texts(&[], None), ["note 4", "note 3"]);
    }

    /// Dreaming reads the groups a bot is in as the user's words and its own replies, not its teammates'.
    #[test]
    fn dreaming_reads_the_users_words_and_its_own_replies_in_its_groups() {
        let s = temp_store();
        let (main, room, other) = (Lane::main("b1"), Lane::main("g"), Lane::main("g2"));
        let said = |lane: &Lane, kind, data: Value| s.insert_entry(lane, kind, 1, &data).unwrap().id;
        let own = said(&main, EntryKind::User, json!({"text": "hi"}));
        let asked = said(&room, EntryKind::User, json!({"text": "plan the launch"}));
        let answered = said(&room, EntryKind::Agent, json!({"text": "on it", "final": true, "author": "b1"}));
        said(&room, EntryKind::Agent, json!({"text": "me too", "final": true, "author": "b2"}));
        said(&room, EntryKind::Agent, json!({"text": "thinking", "author": "b1"}));
        said(&other, EntryKind::User, json!({"text": "not its room"}));
        let ids = |rows: Vec<Entry>| rows.into_iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(s.conversation_since("b1", &["g".to_owned()], 0, 10).unwrap()), [own.clone(), asked, answered]);
        assert_eq!(ids(s.conversation_since("b1", &[], 0, 10).unwrap()), [own]);
    }

    #[test]
    fn a_message_taken_back_reaches_no_reader() {
        let s = temp_store();
        let main = Lane::main("b1");
        let file = json!([{"name": "a.png", "size": 1}]);
        let kept = s.insert_entry(&main, EntryKind::User, 1, &json!({"text": "ship it", "attachments": file})).unwrap();
        let gone = json!({"text": "ship the prod table", "attachments": file, "status": "cancelled", "removed": true});
        s.insert_entry(&main, EntryKind::User, 2, &gone).unwrap();
        let ids = |rows: Vec<Entry>| rows.into_iter().map(|e| e.id).collect::<Vec<_>>();
        let kept = [kept.id];
        assert_eq!(ids(s.messages_after(&main, 0, 10).unwrap()), kept, "recaps, calls and rooms");
        assert_eq!(ids(s.conversation_since("b1", &[], 0, 10).unwrap()), kept, "dreaming");
        assert_eq!(ids(s.search_messages("b1", &["ship".to_owned()], None, 10).unwrap()), kept, "memory search");
        assert_eq!(ids(s.file_messages("b1", 10).unwrap()), kept, "the Library");
        assert_eq!(ids(s.recent_talk("b1", 10).unwrap()), kept, "a side question's snapshot");
        assert_eq!(ids(s.history("b1", i64::MAX, 10).unwrap()), kept, "paging, handoffs and calls");
        assert_eq!(s.last_message("b1").unwrap().text, "ship it", "the roster");
    }

    #[test]
    fn a_side_question_reaches_no_reader_of_the_conversation() {
        let s = temp_store();
        let main = Lane::main("b1");
        let kept = s.insert_entry(&main, EntryKind::User, 1, &json!({"text": "ship it"})).unwrap();
        s.insert_entry(&main, EntryKind::User, 2, &json!({"text": "/side ship what?", "side": true})).unwrap();
        let ids = |rows: Vec<Entry>| rows.into_iter().map(|e| e.id).collect::<Vec<_>>();
        let kept = [kept.id];
        assert_eq!(ids(s.messages_after(&main, 0, 10).unwrap()), kept, "sessions, calls and rooms");
        assert_eq!(ids(s.conversation_since("b1", &[], 0, 10).unwrap()), kept, "dreaming");
        assert_eq!(ids(s.search_messages("b1", &["ship".to_owned()], None, 10).unwrap()), kept, "memory search");
        assert_eq!(ids(s.recent_talk("b1", 10).unwrap()), kept, "the next side question's snapshot");
    }

    #[test]
    fn a_ledger_reads_the_work_of_the_turns_before_the_running_one() {
        let s = temp_store();
        let main = Lane::main("b1");
        let tool = |turn, data: Value| s.insert_entry(&main, EntryKind::Tool, turn, &data).unwrap();
        let edit = tool(1, json!({"title": "Edit a.rs"}));
        tool(1, json!({"title": "Edit MEMORY.md", "bookkeeping": true}));
        let test = tool(2, json!({"title": "cargo test", "bookkeeping": false}));
        s.insert_entry(&main, EntryKind::User, 3, &json!({"text": "Now the docs"})).unwrap();
        tool(3, json!({"title": "Edit b.rs"}));
        let ids = |rows: Vec<Entry>| rows.into_iter().map(|e| e.id).collect::<Vec<_>>();
        let read = |after, except, limit| ids(s.tools_after(&main, after, except, limit).unwrap());
        let (edit_id, test_id) = (edit.id.as_str(), test.id.as_str());
        assert_eq!(read(0, Some(3), 10), [test_id, edit_id], "newest first, no bookkeeping");
        assert_eq!(read(0, Some(3), 1), [test_id], "the running turn's calls take no place in the limit");
        assert_eq!(read(edit.seq, Some(3), 10), [test_id]);
        assert_eq!(read(0, None, 10).len(), 3, "between turns nothing is left out");
    }

    #[test]
    fn restart_expires_pending_cards_but_keeps_queued_messages_for_the_next_host() {
        let s = temp_store();
        s.insert_entry(&Lane::main("b1"), EntryKind::Permission, 1, &serde_json::json!({"status": "pending"})).unwrap();
        let first =
            s.insert_entry(&Lane::main("b1"), EntryKind::User, 2, &serde_json::json!({"status": "queued"})).unwrap();
        let second =
            s.insert_entry(&Lane::main("b2"), EntryKind::User, 1, &serde_json::json!({"status": "queued"})).unwrap();
        s.insert_entry(&Lane::main("b1"), EntryKind::User, 1, &serde_json::json!({"status": "sent"})).unwrap();
        assert_eq!(s.expire_pending().unwrap().closed, 1);
        assert_eq!(s.entry(&first.id).unwrap().data["status"], "queued");
        let queued: Vec<String> = s.queued_at_start().unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(queued, [first.id, second.id], "oldest first");
        assert_eq!(s.expire_pending().unwrap().closed, 0, "idempotent");
    }

    /// What no one can answer after a restart closes; what still can stays open: `request_decision`'s card, a plan's
    /// start, and a kept agent's card its request comes back to.
    #[test]
    fn restart_keeps_the_cards_someone_can_still_answer() {
        let s = temp_store();
        let lane = Lane::main("b");
        let card = |extra: Value| {
            let mut data = json!({"decision": true, "choices": ["A", "B"], "status": "pending"});
            data.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            s.insert_entry(&lane, EntryKind::Notice, 1, &data).unwrap().id
        };
        let tool = card(json!({"asker": "tool"}));
        let plan = card(json!({"planStart": {"version": 1}}));
        let agent = card(json!({"asker": "agent"}));
        let kept_question = card(json!({"asker": "agent"}));
        let kept = s.insert_entry(&lane, EntryKind::Permission, 1, &json!({"status": "pending"})).unwrap().id;
        let keep = HashSet::from([kept.clone(), kept_question.clone()]);
        assert_eq!(s.expire_pending_but(&keep).unwrap(), Expired { closed: 1, decisions: 1 });
        let status = |id: &str| s.entry(id).unwrap().data["status"].clone();
        for open in [&tool, &plan, &kept, &kept_question] {
            assert_eq!(status(open), "pending", "{open}");
        }
        assert_eq!(status(&agent), "expired", "an agent's question no kept agent asks again");
    }

    /// A queued message written again below a *New session* divider leaves a removed copy behind: only the copy the
    /// chat shows goes to the bot at the next start, or the bot would get the message twice.
    #[test]
    fn a_removed_copy_of_a_queued_message_isnt_handed_on_at_start() {
        let s = temp_store();
        let lane = Lane::main("b1");
        let gone = serde_json::json!({"status": "queued", "removed": true});
        s.insert_entry(&lane, EntryKind::User, 2, &gone).unwrap();
        let moved = s.insert_entry(&lane, EntryKind::User, 2, &serde_json::json!({"status": "queued"})).unwrap();
        let queued: Vec<String> = s.queued_at_start().unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(queued, [moved.id]);
    }

    #[test]
    fn a_recalled_messages_file_is_in_use_only_while_a_shown_message_names_it() {
        let s = temp_store();
        let main = Lane::main("b");
        let file = "0B1C2D3E-0000-4000-8000-000000000000";
        let gone = json!({"text": "x", "removed": true, "recalled": 5, "attachments": [{"id": file, "name": "a.png"}]});
        let recalled = s.insert_entry(&main, EntryKind::User, 1, &gone).unwrap();
        assert_eq!(s.recalled_before(6).into_iter().map(|e| e.id).collect::<Vec<_>>(), [recalled.id]);
        assert!(s.recalled_before(5).is_empty(), "not before it was recalled");
        assert!(!s.upload_in_use("b", file, 6), "only the message recalled before names it");
        assert!(s.upload_in_use("b", file, 5), "a message recalled since keeps it");
        let again =
            json!({"text": "y", "status": "queued", "attachments": [{"id": file.to_lowercase(), "name": "a.png"}]});
        s.insert_entry(&main, EntryKind::User, 2, &again).unwrap();
        assert!(s.upload_in_use("b", file, 6), "the message sent again keeps it, whatever the id's case");
        assert!(!s.upload_in_use("other", file, 6), "another chat's messages don't");
    }

    #[test]
    fn restart_expires_choice_notices_but_keeps_answered_choices() {
        let s = temp_store();
        let card = |status| serde_json::json!({"decision":true,"text":"Choose?\n1. A\n2. B","choices":["A","B"],"status":status});
        let pending = s.insert_entry(&Lane::main("b"), EntryKind::Notice, 1, &card("pending")).unwrap();
        let answered = s.insert_entry(&Lane::main("b"), EntryKind::Notice, 1, &card("answered")).unwrap();
        assert_eq!(s.expire_pending().unwrap(), Expired { closed: 1, decisions: 1 }, "counted for analytics");
        assert_eq!(s.entry(&pending.id).unwrap().data["status"], "expired");
        assert!(s.entry(&pending.id).unwrap().data["text"].as_str().unwrap().contains("host restarted"));
        assert_eq!(s.entry(&answered.id).unwrap().data["status"], "answered");
        assert_eq!(s.expire_pending().unwrap().closed, 0);
    }
}

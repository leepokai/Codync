//! The `bots` table: roster rows, sessions, read marks and unread counts.

use super::entries::{CONTENT_REV, NOT_REMOVED, UNREAD_MESSAGE, WAITING_CARD};
use super::model::{BotConfig, BotRow, EntryKind, LastMessage, message_text, side_ids};
use super::{Store, logged, next_rev};
use crate::LockExt;
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

/// The kv key prefix of a bot's deletion count ([`Store::deletions`]).
const DELETIONS: &str = "botDeletions.";

/// The stored deletion count of `id`: 0 when none is stored, an error when the value isn't the canonical text of a
/// non-negative number (what [`Store::delete_bot`] writes).
fn read_deletions(c: &Connection, id: &str) -> Result<i64> {
    let stored: Option<String> =
        c.query_row("SELECT v FROM kv WHERE k = ?", [format!("{DELETIONS}{id}")], |r| r.get(0)).optional()?;
    let Some(stored) = stored else { return Ok(0) };
    match stored.parse::<i64>() {
        Ok(count) if count >= 0 && count.to_string() == stored => Ok(count),
        _ => bail!("the deletion count of a bot is damaged"),
    }
}

/// Raw `bots` row before the config JSON is parsed.
type RawBot = (String, String, i64, bool, Option<String>, i64);

fn row_bot(r: &rusqlite::Row) -> rusqlite::Result<RawBot> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0, r.get(4)?, r.get(5)?))
}

/// A stored config that no longer parses is skipped (and logged) rather than failing every listing.
fn parse_bot((id, cfg, rev, deleted, session_id, read_rev): RawBot) -> Option<BotRow> {
    match serde_json::from_str(&cfg) {
        Ok(config) => Some(BotRow { config, rev, deleted, session_id, read_rev }),
        Err(error) => {
            tracing::warn!(bot = %id, error = format!("{error:#}"), "skipping unreadable bot config");
            None
        }
    }
}

const BOT_COLS: &str = "id, config, rev, deleted, session_id, read_rev";
const SAVE_BOT: &str = "INSERT INTO bots(id, rev, config) VALUES(?1, ?2, ?3)
     ON CONFLICT(id) DO UPDATE SET rev = ?2, config = ?3 WHERE deleted = 0";

/// A chat's badge (`Store::badge`): what it counts, and how many of those are cards waiting on the user, which
/// turn it amber.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Badge {
    pub unread: i64,
    pub waiting: i64,
}

impl Badge {
    /// The messages in it the user hasn't read: what `Hub::mark_read` clears.
    pub fn unseen(self) -> i64 {
        self.unread - self.waiting
    }
}

/// The bot a thread bot works for, as the index `bots_thread_of` holds it; null for any other bot.
pub(super) const THREAD_OF: &str = "(CASE WHEN json_valid(config) THEN json_extract(config, '$.threadOf') END)";

/// [`Store::thread_bots_of`]'s read.
fn thread_bots_of_sql() -> String {
    format!(
        "SELECT {BOT_COLS} FROM bots WHERE {THREAD_OF} = ?1 AND {} AND deleted = 0 AND id NOT GLOB 'thread-workflow-*'",
        side_ids("id")
    )
}

/// [`Store::badge`]'s read: the unread messages, and the waiting cards. Every event that carries a bot runs it under
/// the hub's emit lock, so it reads only the rows it counts (the indexes `entries_unread` and `entries_waiting`),
/// however long the chat is (#1117). `CROSS JOIN` keeps SQLite on the bot's own threads first, then their cards: the
/// other way round it would read every bot's waiting cards.
fn badge_sql() -> String {
    format!(
        "SELECT (SELECT COUNT(*) FROM entries WHERE bot_id = ?1 AND {UNREAD_MESSAGE} AND {CONTENT_REV} > ?2),
                (SELECT COUNT(*) FROM entries WHERE bot_id = ?1 AND {WAITING_CARD})
                + (SELECT COUNT(*) FROM bots CROSS JOIN entries ON entries.bot_id = bots.id
                   WHERE {THREAD_OF} = ?1 AND deleted = 0 AND {WAITING_CARD}
                     AND json_extract(config, '$.plan') = 1)"
    )
}

/// Drops what bot `id` kept in the key-value table: its sessions' instructions and summaries, its place in its chains,
/// its notes on itself.
pub(super) fn drop_kept(c: &Connection, id: &str) -> Result<()> {
    // Its dreaming bookmark, notices' revisions and the record of its moved memory.
    c.execute("DELETE FROM kv WHERE k GLOB ?1", [format!("memory.*{id}*")])?;
    // Its routine runs' sessions (see `run_session_key`).
    c.execute("DELETE FROM kv WHERE k GLOB ?1", [format!("lane.session.{id}@*")])?;
    // Its fallback chain's place and each agent's parked session (`agent::bot::fallback::park`).
    c.execute(
        "DELETE FROM kv WHERE k GLOB ?1 OR k GLOB ?2",
        [format!("fallback.*.{id}"), format!("fallback.*.{id}.*")],
    )?;
    // ponytail: snapshots of replaced sessions stay until the bot goes; prune by session if kv grows.
    // With the servers each session opened with and what it knows of its connectors (`opened_servers`,
    // `market::told`).
    c.execute(
        "DELETE FROM kv WHERE k GLOB ?1 OR k GLOB ?2 OR k GLOB ?3 OR k GLOB ?4",
        [
            format!("context.{id}.*"),
            format!("context.epoch.{id}.*"),
            format!("context.servers.{id}.*"),
            format!("connectors.*.{id}.*"),
        ],
    )?;
    // Its conversations as compaction tracks them, their summaries, its window, its agent's own size, its
    // sessions' cache TTLs and the rebase its next turn follows (`agent::bot::compaction`, `cache_ttl`, `rebase`).
    c.execute(
        "DELETE FROM kv WHERE k GLOB ?1 OR k GLOB ?2 OR k = ?3 OR k = ?4 OR k GLOB ?5 OR k = ?6",
        [
            format!("compaction.{id}.*"),
            format!("compaction.summary.{id}.*"),
            format!("context.window.{id}"),
            format!("compaction.own.{id}"),
            format!("cache.{id}.*"),
            format!("rebase.after.{id}"),
        ],
    )?;
    // A thread's context use (`chat::work::context_use`).
    c.execute("DELETE FROM kv WHERE k = ?1", [format!("thread.context.{id}")])?;
    // The versions of its folder its turns started from (`agent::versions::at_key`).
    c.execute("DELETE FROM kv WHERE k GLOB ?1", [format!("version.{id}.*")])?;
    // What held its agent at its last turn (`agent::bot::session`, `tell_held`), and what holds the work that left
    // running (`agent::bot::inflight`).
    c.execute("DELETE FROM kv WHERE k IN (?1, ?2)", [format!("sandbox-held:{id}"), format!("background.hold.{id}")])?;
    // Its artifacts' details (`chat::artifacts`).
    c.execute("DELETE FROM kv WHERE k GLOB ?1", [format!("artifact.{id}.*")])?;
    // Its fork's session (`agent::bot::fork`).
    for kept in ["conversation.fork", "conversation.fork_note_due"] {
        c.execute("DELETE FROM kv WHERE k = ?1", [format!("{kept}.{id}")])?;
    }
    Ok(())
}

impl Store {
    /// The roster's rows: bots and groups, deleted ones included. Thread bots aren't among them (`thread_bots`).
    pub fn bots(&self) -> Result<Vec<BotRow>> {
        self.bots_where(&format!("NOT {}", side_ids("id")))
    }

    /// The thread bots (`chat::work`), deleted ones left out.
    pub fn thread_bots(&self) -> Result<Vec<BotRow>> {
        self.bots_where(&format!("{} AND deleted = 0 AND id NOT GLOB 'thread-workflow-*'", side_ids("id")))
    }

    /// `bot`'s own among [`Self::thread_bots`]: the index `bots_thread_of` finds them without reading every other
    /// bot's, which each event of a bot with work would do (#1117).
    pub fn thread_bots_of(&self, bot: &str) -> Result<Vec<BotRow>> {
        self.bots_read(&thread_bots_of_sql(), [bot])
    }

    fn bots_where(&self, condition: &str) -> Result<Vec<BotRow>> {
        self.bots_read(&format!("SELECT {BOT_COLS} FROM bots WHERE {condition}"), [])
    }

    fn bots_read(&self, sql: &str, args: impl rusqlite::Params) -> Result<Vec<BotRow>> {
        let c = self.db.locked();
        let mut st = c.prepare(sql)?;
        let rows = st.query_map(args, row_bot)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().filter_map(parse_bot).collect())
    }

    pub fn bot(&self, id: &str) -> Result<Option<BotRow>> {
        let c = self.db.locked();
        let row = c.query_row(&format!("SELECT {BOT_COLS} FROM bots WHERE id = ?1"), [id], row_bot).optional()?;
        Ok(row.and_then(parse_bot))
    }

    pub fn save_bot(&self, cfg: &BotConfig) -> Result<i64> {
        let c = self.db.locked();
        let rev = next_rev(&c)?;
        c.execute(SAVE_BOT, params![cfg.id, rev, serde_json::to_string(cfg)?])?;
        Ok(rev)
    }

    /// Saves several bots in one transaction, each with its own rev: all of them or, on an error, none.
    pub fn save_bots(&self, cfgs: &[BotConfig]) -> Result<()> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        for cfg in cfgs {
            let rev = next_rev(&tx)?;
            tx.execute(SAVE_BOT, params![cfg.id, rev, serde_json::to_string(cfg)?])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn touch_bot(&self, id: &str) -> Result<i64> {
        let c = self.db.locked();
        let rev = next_rev(&c)?;
        c.execute("UPDATE bots SET rev = ?2 WHERE id = ?1", params![id, rev])?;
        Ok(rev)
    }

    /// Removes the row of bot `id`, deleted already, for good: a bot that comes back under the same id (a group reply
    /// thread, `chat::group::chats`) is saved anew.
    pub fn purge_bot(&self, id: &str) -> Result<()> {
        self.db.locked().execute("DELETE FROM bots WHERE id = ?1 AND deleted = 1", [id])?;
        Ok(())
    }

    /// How many times bot `id` was deleted: a bot that comes back under the same id (a group reply thread) is a new
    /// identity, and what was issued to the old one (scoped agent tokens) names the old count. Unlike the rest of a
    /// deleted bot's state it is kept, so a count never goes back to an earlier value. No count yet is 0; a stored
    /// count that isn't a plain non-negative number is an error, never 0, so a damaged value can't repeat an earlier
    /// count and revive a token issued under it.
    pub fn deletions(&self, id: &str) -> Result<i64> {
        read_deletions(&self.db.locked(), id)
    }

    /// Marks bot `id` deleted and drops what it kept, in one transaction: all of it or, on an error, none, so a
    /// failed delete leaves the bot live (`Hub::delete_bot` stops its actor only after this).
    pub fn delete_bot(&self, id: &str) -> Result<i64> {
        let mut db = self.db.locked();
        let c = db.transaction()?;
        // Only while scoped mode is on is there a token to keep dead: a turn-on starts a new epoch, so with the mode
        // off nothing is counted and the default mode's delete reads and writes nothing more than before.
        let scoped =
            c.query_row("SELECT v FROM kv WHERE k = 'scopedAgents'", [], |r| r.get::<_, String>(0)).optional()?
                == Some("1".to_owned());
        // Read first: a damaged count fails the delete before anything changes, and is never reset.
        let deleted = if scoped {
            Some(read_deletions(&c, id)?.checked_add(1).context("the deletion count overflowed")?)
        } else {
            None
        };
        let rev = next_rev(&c)?;
        c.execute("UPDATE bots SET rev = ?2, deleted = 1, session_id = NULL WHERE id = ?1", params![id, rev])?;
        if let Some(deleted) = deleted {
            c.execute(
                "INSERT INTO kv(k, v) VALUES(?1, ?2) ON CONFLICT(k) DO UPDATE SET v = ?2",
                params![format!("{DELETIONS}{id}"), deleted.to_string()],
            )?;
        }
        c.execute("DELETE FROM entries WHERE bot_id = ?1", [id])?;
        // A plan thread's plans (`chat::plan`).
        c.execute("DELETE FROM plans WHERE thread = ?1", [id])?;
        codync_mem::store::drop_bot(&c, id)?;
        drop_kept(&c, id)?;
        c.commit()?;
        Ok(rev)
    }

    pub fn set_session(&self, id: &str, session: Option<&str>) -> Result<()> {
        let c = self.db.locked();
        c.execute("UPDATE bots SET session_id = ?2 WHERE id = ?1", params![id, session])?;
        Ok(())
    }

    /// The chat read: bumps the bot's `read_rev`.
    pub fn mark_read(&self, id: &str) -> Result<i64> {
        let c = self.db.locked();
        let rev = next_rev(&c)?;
        c.execute("UPDATE bots SET read_rev = ?2, rev = ?2 WHERE id = ?1", params![id, rev])?;
        Ok(rev)
    }

    /// The badge: final agent messages newer than what the user has read, plus every card still waiting on them
    /// ([`WAITING_CARD`]; opening the chat doesn't answer it, so it counts until answered), its plan threads' own cards
    /// included. A reacted-to message doesn't count
    /// again when it changes: the user reacted, so they have seen it. A bot's reaction isn't a change either
    /// (`contentRev`, see `Hub::bot_react`). Nor is a reply on a voice call: the user heard it.
    pub fn badge(&self, id: &str, read_rev: i64) -> Badge {
        let c = self.db.locked();
        let badge = c.query_row(&badge_sql(), params![id, read_rev], |r| {
            let waiting = r.get(1)?;
            Ok(Badge { unread: r.get::<_, i64>(0)? + waiting, waiting })
        });
        logged("unread", badge).unwrap_or_default()
    }

    /// What the app icon's badge sums, in one pass: `unread` across the roster the phones show (no deleted or hidden
    /// bots), for apps from before dots; `waiting`, the cards waiting on the user there and in the threads without a
    /// bot (their hidden box), which is all the icon counts now.
    pub fn totals(&self) -> Badge {
        let rows = self.bots().unwrap_or_else(|error| {
            tracing::warn!(error = format!("{error:#}"), "couldn't list bots for the app icon's totals");
            Vec::new()
        });
        let mut totals = Badge::default();
        for b in rows.iter().filter(|b| !b.deleted && (!b.config.hidden || b.config.plain)) {
            let badge = self.badge(&b.config.id, b.read_rev);
            // Two bots' conversation isn't in the roster: what's said there isn't unread, a card there still waits.
            if !b.config.hidden && b.config.conversation.is_none() {
                totals.unread += badge.unread;
            }
            totals.waiting += badge.waiting;
        }
        totals
    }

    /// Newest chat-visible line for the roster preview, with its author
    /// (`None` for the user; a group reply names the bot that wrote it). A voice call's messages show only behind
    /// its line, so they aren't it.
    pub fn last_message(&self, id: &str) -> Option<LastMessage> {
        let c = self.db.locked();
        let row = c.query_row(
            &format!(
                "SELECT kind, data, updated_at FROM entries WHERE bot_id = ?1 AND
                   (kind = 'user' OR (kind = 'agent' AND json_extract(data, '$.final') = 1)
                     OR json_extract(data, '$.conversation.brought') = 1) AND
                   json_extract(data, '$.call') IS NULL AND {NOT_REMOVED}
                 ORDER BY seq DESC LIMIT 1"
            ),
            [id],
            |r| {
                let kind: String = r.get(0)?;
                let data: String = r.get(1)?;
                let at: i64 = r.get(2)?;
                let data = serde_json::from_str::<Value>(&data).unwrap_or_default();
                // A files-only message previews as its file names.
                let text = message_text(&data);
                let author =
                    (kind != EntryKind::User.as_str()).then(|| data["author"].as_str().unwrap_or(id).to_owned());
                Ok(LastMessage { text, at, author })
            },
        );
        logged("last message", row.optional()).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::model::{BotKind, Entry, EntryKind, Lane};
    use crate::store::tests::temp_store;

    #[test]
    fn a_delete_that_fails_changes_nothing() {
        let s = temp_store();
        let cfg: BotConfig =
            serde_json::from_value(serde_json::json!({"id": "b1", "name": "b1", "backend": "claude", "cwd": "/tmp"}))
                .unwrap();
        s.save_bot(&cfg).unwrap();
        s.insert_entry(&Lane::main("b1"), EntryKind::Agent, 3, &serde_json::json!({"text": "hi", "final": true}))
            .unwrap();
        s.kv_set("fallback.on.b1", "codex").unwrap();
        // Its entries can't go (a busy DB, say), after the row was already marked deleted.
        s.db.locked()
            .execute_batch("CREATE TRIGGER refuse BEFORE DELETE ON entries BEGIN SELECT RAISE(ABORT, 'busy'); END")
            .unwrap();
        let rev = s.current_rev();
        assert!(s.delete_bot("b1").is_err());
        assert!(!s.bot("b1").unwrap().unwrap().deleted, "the bot stays live");
        assert_eq!(s.kv_get("fallback.on.b1").as_deref(), Some("codex"), "and keeps what it had");
        assert_eq!(s.current_rev(), rev, "no rev was taken");
    }

    /// The SQLite steps `read` takes: the work of its queries, the same on a busy computer.
    fn steps(s: &Store, read: impl FnOnce(&Store)) -> u64 {
        use rusqlite::ffi::sqlite3_progress_handler;
        use std::ffi::{c_int, c_void};
        unsafe extern "C" fn count(steps: *mut c_void) -> c_int {
            // SAFETY: the counter below, which outlives the handler.
            unsafe { *steps.cast::<u64>() += 1 };
            0
        }
        let mut taken = 0_u64;
        let counter = (&raw mut taken).cast::<c_void>();
        // SAFETY: the store's open connection; the handler is taken off again before `taken` goes.
        unsafe { sqlite3_progress_handler(s.db.locked().handle(), 1, Some(count), counter) };
        read(s);
        // SAFETY: as above; no handler.
        unsafe { sqlite3_progress_handler(s.db.locked().handle(), 0, None, std::ptr::null_mut()) };
        taken
    }

    fn thread(id: &str, of: &str) -> BotConfig {
        serde_json::from_value(serde_json::json!({"id": id, "name": id, "backend": "claude", "cwd": "/tmp",
            "threadOf": of, "plan": true}))
        .unwrap()
    }

    /// Issue #1117: every bot event reads these under the emit lock. Reading the whole chat or every bot's threads for
    /// it, some tens of ms in a long chat, stalled the host once many bots worked at once.
    #[test]
    fn what_every_bot_event_reads_never_grows_with_the_chat_or_the_other_bots() {
        let s = temp_store();
        let card = serde_json::json!({"status": "pending"});
        let add = |bot: &str, kind, data: &Value| drop(s.insert_entry(&Lane::main(bot), kind, 1, data).unwrap());
        s.save_bots(&[thread("thread-b1", "b1"), thread("thread-b2", "b2")]).unwrap();
        add("b1", EntryKind::Permission, &card);
        add("thread-b1", EntryKind::Permission, &card);
        let work = || {
            let read_rev = s.current_rev();
            assert_eq!(s.badge("b1", read_rev), Badge { unread: 2, waiting: 2 });
            [
                steps(&s, |s| _ = s.badge("b1", read_rev)),
                steps(&s, |s| drop(s.waiting_cards("b1").unwrap())),
                steps(&s, |s| drop(crate::chat::work::of(s, "b1"))),
            ]
        };
        let before = work();
        assert!(before.iter().all(|steps| *steps > 0), "{before:?}");
        for n in 0..100 {
            add("b1", EntryKind::Agent, &serde_json::json!({"text": "read", "final": true}));
            let other = format!("thread-{n}");
            s.save_bots(&[thread(&other, "b2")]).unwrap();
            add(&other, EntryKind::Permission, &card);
        }
        assert_eq!(work(), before, "badge, waiting cards, threads");
    }

    /// Issue #1117: one of these read every entry, under the lock all else waits for, and took a host on a busy disk
    /// down for minutes. The sign-in cards of a bot are read as each of its turns ends.
    #[test]
    fn what_waits_on_the_user_is_found_without_reading_the_chats() {
        let s = temp_store();
        let add = |kind, data: Value| s.insert_entry(&Lane::main("b1"), kind, 1, &data).unwrap().id;
        let request = |kind: &str| {
            serde_json::json!({"connectionRequest":
                {"kind": kind, "status": "pending", "backend": "claude", "botId": "b1"}})
        };
        let sign_in = add(EntryKind::Notice, request("agent"));
        let secret = add(EntryKind::Notice, request("secret"));
        let open = add(EntryKind::Permission, serde_json::json!({"status": "pending", "thread": {"id": "t"}}));
        for kind in ["agent", "secret"] {
            let mut rewound = request(kind);
            rewound["removed"] = true.into();
            add(EntryKind::Notice, rewound);
        }
        let ids = |found: Result<Vec<Entry>>| found.unwrap().into_iter().map(|e| e.id).collect::<Vec<_>>();
        let work = || {
            assert_eq!(ids(s.pending_sign_ins("claude")), [sign_in.as_str()]);
            assert_eq!(ids(s.pending_sign_ins_of("b1")), [sign_in.as_str()]);
            assert_eq!(ids(s.requests_waiting_since_before(i64::MAX)), [secret.as_str()]);
            assert_eq!(ids(s.open_cards("b1", "t")), [open.as_str()]);
            [
                steps(&s, |s| drop(s.pending_sign_ins("claude").unwrap())),
                steps(&s, |s| drop(s.pending_sign_ins_of("b1").unwrap())),
                steps(&s, |s| drop(s.requests_waiting_since_before(i64::MAX).unwrap())),
                steps(&s, |s| drop(s.open_cards("b1", "t").unwrap())),
            ]
        };
        let before = work();
        for _ in 0..100 {
            add(EntryKind::Agent, serde_json::json!({"text": "read", "final": true}));
            add(EntryKind::Notice, serde_json::json!({"text": "done"}));
        }
        assert_eq!(work(), before, "sign-ins, a bot's sign-ins, requests, a thread's cards");
    }

    #[test]
    fn a_bots_threads_are_its_own_live_ones() {
        let s = temp_store();
        s.save_bots(&[thread("thread-1", "b1"), thread("thread-2", "b2"), thread("thread-3", "b1")]).unwrap();
        s.delete_bot("thread-3").unwrap();
        let ids: Vec<String> = crate::chat::work::of(&s, "b1").into_iter().map(|bot| bot.id).collect();
        assert_eq!(ids, ["thread-1"]);
    }

    #[test]
    fn rev_sync_and_unread() {
        let s = temp_store();
        let cfg = BotConfig {
            id: "b1".into(),
            kind: BotKind::Agent,
            members: vec![],
            conversation: None,
            owned_by: None,
            remote_members: vec![],
            name: "Rev".into(),
            description: String::new(),
            avatar_color: "blue".into(),
            avatar_shape: "blob".into(),
            backend: "claude".into(),
            command: None,
            login_profile: None,
            cwd: "/tmp".into(),
            mode: None,
            model: None,
            model_options: std::collections::BTreeMap::new(),
            fast_mode: false,
            fallbacks: vec![],
            thread_agent: None,
            thread_fallbacks: Vec::new(),
            thread_mode: None,
            thread_fast_mode: None,
            thread_compaction: None,
            self_fallbacks: true,
            pinned: false,
            lead: false,
            position: 0,
            hidden: false,
            plain: false,
            plan: false,
            workflow: None,
            section: None,
            notify: None,
            notification_level: None,
            projects: vec![],
            project_settings: None,
            sandbox: crate::sandbox::Sandbox::default(),
            shared_folders: std::collections::BTreeMap::new(),
            connectors: vec![],
            skills: vec![],
            computer: false,
            browser: false,
            manage_team: false,
            agent_messaging: false,
            harness_mcp: true,
            offered_to_network: true,
            reachable_by_assistants: true,
            created_by: None,
            shared_memory: None,
            harness_memory: false,
            codync_memory: true,
            remember_person: true,
            dream_agent: None,
            dream_model_rule: crate::store::DreamModelRule::Cheapest,
            dream_models: std::collections::BTreeMap::new(),
            dream_idle_minutes: None,
            dream_batch: None,
            compaction: codync_mem::compaction::Threshold::Early,
            idle_compaction: true,
            idle_compaction_after: None,
            idle_compaction_size: None,
            cache_warming: false,
            auto_name: false,
            thread_of: None,
            max_threads: None,
            worktree_mode: crate::store::WorktreeMode::SideBySide,
            slow_near_limit: false,
            slow_near_limit_percent: 75,
            pause_near_limit: false,
            pause_near_limit_percent: 90,
            limits: crate::store::Limits::default(),
            created_at: 0,
        };
        // Several at once: each with its own rev, in order.
        let other = BotConfig { id: "b0".into(), ..cfg.clone() };
        let before = s.current_rev();
        s.save_bots(&[other.clone(), other]).unwrap();
        assert_eq!(s.current_rev(), before + 2);
        assert_eq!(s.bot("b0").unwrap().map(|r| r.rev), Some(before + 2));
        s.save_bot(&cfg).unwrap();
        let u = s.insert_entry(&Lane::main("b1"), EntryKind::User, 1, &serde_json::json!({"text": "hi"})).unwrap();
        let a = s
            .insert_entry(&Lane::main("b1"), EntryKind::Agent, 1, &serde_json::json!({"text": "yo", "final": false}))
            .unwrap();
        assert!(a.rev > u.rev);
        assert_eq!(s.badge("b1", 0).unread, 0, "narration is not unread");
        let a2 = s.update_entry(&a.id, &serde_json::json!({"text": "yo!", "final": true})).unwrap().unwrap();
        assert_eq!(s.badge("b1", 0).unread, 1);
        assert_eq!(s.totals().unread, 1);
        s.save_bot(&BotConfig { hidden: true, ..cfg.clone() }).unwrap();
        assert_eq!(s.totals().unread, 0, "a hidden bot isn't on the phone's roster");
        s.save_bot(&cfg).unwrap();
        assert_eq!(s.entries_since(a2.rev - 1, 500).unwrap().len(), 1);
        assert_eq!(s.entries_since(0, 1).unwrap().len(), 1, "fresh sync is capped per bot");
        assert_eq!(s.last_message("b1").unwrap().text, "yo!");
        let r = s.mark_read("b1").unwrap();
        assert_eq!(s.badge("b1", r).unread, 0);
        assert_eq!(s.history("b1", a.seq, 10).unwrap().len(), 1);
        assert_eq!(s.bot("b1").unwrap().unwrap().config.mode, None);
        assert!(s.bot("missing").unwrap().is_none());
        // A voice call's messages show only behind its line: neither preview nor unread.
        let said = serde_json::json!({"text": "said on a call", "call": "c"});
        s.insert_entry(&Lane::main("b1"), EntryKind::User, 2, &said).unwrap();
        let heard = serde_json::json!({"text": "heard on it", "final": true, "call": "c"});
        s.insert_entry(&Lane::main("b1"), EntryKind::Agent, 2, &heard).unwrap();
        assert_eq!((s.badge("b1", r).unread, s.last_message("b1").unwrap().text.as_str()), (0, "yo!"));

        // A waiting approval card counts until answered, even once its chat was read (#366).
        let pending = serde_json::json!({"status": "pending"});
        let card = s.insert_entry(&Lane::main("b1"), EntryKind::Permission, 3, &pending).unwrap();
        let waiting = Badge { unread: 1, waiting: 1 };
        assert_eq!((s.badge("b1", r), waiting.unseen()), (waiting, 0), "nothing to read, still waiting");
        assert_eq!(s.totals().unread, 1, "a waiting card counts on the app icon too");
        let r = s.mark_read("b1").unwrap();
        assert_eq!(s.badge("b1", r), waiting, "read, still waiting");
        s.update_entry(&card.id, &serde_json::json!({"status": "answered"})).unwrap();
        assert_eq!(s.badge("b1", r), Badge::default(), "answered");
        // A restart expires a waiting card and resyncs its bot, so clients catching up see the badge drop.
        s.insert_entry(&Lane::main("b1"), EntryKind::Permission, 3, &pending).unwrap();
        let rev = s.bot("b1").unwrap().unwrap().rev;
        s.expire_pending().unwrap();
        assert!(s.bot("b1").unwrap().unwrap().rev > rev, "resynced");
        assert_eq!(s.badge("b1", r), Badge::default(), "expired");
        // A plan thread's card waits on its bot, since the card is in the thread's own chat; a restart that expires
        // it resyncs the bot. A work thread's cards are in the bot's chat already.
        let plan = BotConfig { id: "p1".into(), thread_of: Some("b1".into()), plan: true, ..cfg.clone() };
        s.save_bots(&[plan.clone(), BotConfig { id: "t1".into(), plan: false, ..plan }]).unwrap();
        let choice = serde_json::json!({"decision": true, "status": "pending"});
        s.insert_entry(&Lane::main("p1"), EntryKind::Notice, 1, &choice).unwrap();
        s.insert_entry(&Lane::main("t1"), EntryKind::Notice, 1, &choice).unwrap();
        assert_eq!(s.badge("b1", r).waiting, 1, "the plan thread's card, not the work thread's");
        let rev = s.bot("b1").unwrap().unwrap().rev;
        s.expire_pending().unwrap();
        assert!(s.bot("b1").unwrap().unwrap().rev > rev, "the bot is resynced for its thread's card");
        assert_eq!(s.badge("b1", r), Badge::default(), "expired");

        let reply = serde_json::json!({"text": "done", "final": true});
        // A deleted bot stays deleted, and its winding-down actor leaves no lines behind.
        s.kv_set("fallback.session.b1.codex", "s1").unwrap();
        s.kv_set("fallback.on.b1", "codex").unwrap();
        s.kv_set("fallback.on.b10", "codex").unwrap();
        let compaction = [
            "compaction.b1.s1",
            "compaction.summary.b1.s1",
            "context.window.b1",
            "compaction.own.b1",
            "cache.b1.s1",
            "rebase.after.b1",
            "sandbox-held:b1",
        ];
        for k in compaction {
            s.kv_set(k, "1").unwrap();
        }
        s.kv_set("context.window.b10", "1").unwrap();
        s.kv_set("cache.b10.s1", "1").unwrap();
        s.insert_entry(&Lane::main("b1"), EntryKind::Agent, 3, &reply).unwrap();
        assert_eq!(s.totals().unread, 1);
        s.delete_bot("b1").unwrap();
        assert_eq!(s.totals().unread, 0, "a deleted bot isn't on the phone's roster");
        assert_eq!((s.kv_get("fallback.session.b1.codex"), s.kv_get("fallback.on.b1")), (None, None));
        assert!(compaction.iter().all(|k| s.kv_get(k).is_none()), "its compaction records");
        assert!(s.kv_get("context.window.b10").is_some(), "another bot's window");
        assert!(s.kv_get("cache.b10.s1").is_some(), "another bot's cache TTL");
        assert!(s.kv_get("fallback.on.b10").is_some(), "another bot's");
        assert!(s.insert_entry(&Lane::main("b1"), EntryKind::Notice, 3, &reply).is_err());
        s.save_bot(&cfg).unwrap();
        assert!(s.bot("b1").unwrap().unwrap().deleted);
    }
}

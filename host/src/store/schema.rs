//! Opening the database: tables, pragmas and schema migrations.

mod into_groups;
mod into_homes;
mod into_records;
mod into_rounds;
mod into_updates;

use super::Store;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Transaction};
use std::path::Path;
use std::sync::Mutex;

/// Current schema version (kv `schema`). `hello` carries it: a migration may rewrite or delete rows in place, so
/// a client whose copy was synced under another schema fetches the conversation again.
pub const SCHEMA: i64 = 28;

/// The last step [`migrate`] takes an older database to. [`rounds`] comes after it, in the write that takes over the
/// older host's records.
const IN_PLACE: i64 = 21;

/// 3: authorized devices (keys, not push tickets) with their push and Live Activity
/// tickets. The old ticket-only `devices` table is dropped; phones re-register on connect.
/// 4: threads (`entries.thread_id`); instruction snapshots are kept per session, so the
/// per-bot ones go.
/// 5: threads merge into their chats (quote replies took their place, see [`migrate_5`]).
/// 6: the dividers that announced a fresh agent session go; the chat no longer shows session resets.
/// 7: each device records the account it was let in for (`devices.account`), so a computer that changes
/// accounts drops the old account's devices.
/// 8: a phone that paired with no account is told apart from a device paired before 2.36.0 (`devices.no_account`).
/// 9: what a thread put in its bot's chat names its thread and its task by their new names (see [`rename_threads`]).
/// 10: workflows (a graph, its runs and its webhook secrets) live in their own tables.
/// 11: a workflow is also a script. Runs remember which executor started them.
/// 12: a workflow a bot creates records that bot. User-created workflows have no owner.
/// 13: a saved version records whether it was a graph or a script.
/// 14: a bot's `threadWorktrees` (a bool) becomes `worktreeMode` (see [`worktree_modes`]).
/// 15: Slow down near usage limit goes off for every bot (see [`slow_near_limit_off`]).
/// 16: a bot's Approvals (`permission`) give way to its agent's mode alone (see [`approvals_to_modes`]).
/// 17: a bot saved without `maxThreads` keeps the 3 it had before no ceiling became the default (see [`pin_threads`]).
/// 18: no rows change; shared files are read with a `preview` (`chat::files::stamp_previews`), so clients fetch again.
/// 19: a conversation that holds words with a level of their own keeps it as its floor (see [`floor_conversations`]).
/// 20: a bot's guessed cache lifetime (`cache.life.<bot>`) goes; each session keeps its own TTL (`cache.<bot>.<session>`).
/// 21: a mode that is one of pi's thinking levels goes, and so do pi's kept model lists (see [`thinking_levels_out`]).
///
/// 22 to 26: see [`rounds`].
fn migrate(c: &Connection) -> Result<()> {
    let version = version(c)?;
    if version >= IN_PLACE {
        return Ok(());
    }
    if version < 3 {
        migrate_3(c)?;
    }
    if version < 4 {
        migrate_4(c)?;
    }
    if version < 5 {
        migrate_5(c)?;
    }
    if version < 6 {
        migrate_6(c)?;
    }
    if version < 7 {
        migrate_7(c)?;
    }
    // A database built on the workflow branch used 8–12 for workflow tables, never added `no_account` and never
    // renamed tasks to threads. Each step below checks for itself, so repeating one is cheap and safe.
    ensure_no_account(c)?;
    rename_threads(c, version)?;
    if version < 10 {
        migrate_10(c)?;
    }
    if version < 11 {
        migrate_11(c)?;
    }
    if version < 12 {
        migrate_12(c)?;
    }
    if version < 13 {
        migrate_13(c)?;
    }
    if version < 14 {
        worktree_modes(c)?;
    }
    if version < 15 {
        slow_near_limit_off(c)?;
    }
    if version < 16 {
        approvals_to_modes(c)?;
    }
    if version < 17 {
        pin_threads(c)?;
    }
    if version < 19 {
        floor_conversations(c)?;
    }
    if version < 20 {
        c.execute("DELETE FROM kv WHERE k GLOB 'cache.life.*'", [])?;
    }
    if version < 21 {
        thinking_levels_out(c)?;
    }
    // A new database has nothing the later steps would move.
    let reached = if version == 0 { SCHEMA } else { IN_PLACE };
    c.execute("INSERT INTO kv(k, v) VALUES('schema', ?1) ON CONFLICT(k) DO UPDATE SET v = ?1", [reached.to_string()])?;
    Ok(())
}

/// Picks the rows of `entries` a step looks at. A bot's tool calls and thoughts are most of a large database and never
/// say who asked, answered or handed out what; `kind` is read without the long `data` beside it. Goes first in a
/// `WHERE`, so what follows reads `data` of the few rows left.
const SAID: &str = "kind NOT IN ('tool', 'thought')";

/// 0 in a new database.
pub(super) fn version(c: &Connection) -> Result<i64> {
    let row = "SELECT CAST(v AS INTEGER) FROM kv WHERE k = 'schema'";
    Ok(c.query_row(row, [], |r| r.get(0)).optional()?.unwrap_or_default())
}

/// Brings the database to this version's shape, but for [`rounds`]. An older one only by the host that serves it
/// ([`Store::take_over`]).
pub(super) fn bring_up(c: &Connection) -> Result<()> {
    migrate(c)?;
    c.execute_batch(crate::workflows::script_journal::TABLES)?;
    drop_room_threads(c)?;
    ensure_ticket_level(c)?;
    codync_mem::schema::migrate(c)?;
    index_chats(c)
}

/// Every index of `entries`, and the bots' one. Building one reads every chat, minutes on a slow disk, so an older
/// host's database gets those it lacks here, never in [`Store::open`].
fn index_chats(c: &Connection) -> Result<()> {
    let (recalled, waiting) = (super::entries::RECALLED, super::entries::WAITING_CARD);
    let (unread, content_rev) = (super::entries::UNREAD_MESSAGE, super::entries::CONTENT_REV);
    let thread_of = super::bots::THREAD_OF;
    // The last three serve what every bot event reads (`Store::badge`, `waiting_cards`, `thread_bots_of`): without
    // them each event reads the whole chat and every bot's threads (#1117).
    c.execute_batch(&format!(
        "CREATE INDEX IF NOT EXISTS entries_rev ON entries(rev);
         CREATE INDEX IF NOT EXISTS entries_bot ON entries(bot_id, seq);
         CREATE INDEX IF NOT EXISTS entries_turn ON entries(bot_id, turn);
         CREATE INDEX IF NOT EXISTS entries_recalled ON entries({recalled}) WHERE {recalled} IS NOT NULL;
         CREATE INDEX IF NOT EXISTS entries_waiting ON entries(bot_id, seq) WHERE {waiting};
         DROP INDEX IF EXISTS entries_unread;
         CREATE INDEX IF NOT EXISTS entries_news ON entries(bot_id, {content_rev}) WHERE {unread};
         CREATE INDEX IF NOT EXISTS bots_thread_of ON bots({thread_of}) WHERE {thread_of} IS NOT NULL;"
    ))?;
    Ok(())
}

/// 22: the pages of two sides run in rounds, one page for each pair (see [`into_rounds`]). Answers the pages whose files
/// are with another one now. 23: what a round leaves behind is its record (see [`into_records`]). 24: a task takes
/// new words (see [`into_updates`]). 25: a thread is a home as a bot's chat is (see [`into_homes`]). 26: groups run in
/// rounds too (see [`into_groups`]).
pub(super) fn rounds(tx: &Transaction<'_>) -> Result<Vec<String>> {
    let moved = if version(tx)? < 22 { into_rounds::migrate(tx)? } else { Vec::new() };
    if version(tx)? < 24 {
        into_updates::questions(tx)?;
    }
    if version(tx)? < 25 {
        into_homes::questions(tx)?;
    }
    if version(tx)? < 23 {
        into_records::migrate(tx)?;
    }
    if version(tx)? < 24 {
        into_updates::migrate(tx)?;
    }
    if version(tx)? < 25 {
        into_homes::migrate(tx)?;
    }
    if version(tx)? < 26 {
        into_groups::migrate(tx)?;
    }
    // Only rows without a file index can be retried. A deleted file never comes back from SQLite.
    crate::workflows::migrate_files(tx)?;
    crate::workflows::migrate_scripts(tx, version(tx)? < 28)?;
    if version(tx)? < 28 {
        tx.execute("UPDATE kv SET v='28' WHERE k='schema'", [])?;
    }
    Ok(moved)
}

fn migrate_3(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         DROP TABLE IF EXISTS devices;
         CREATE TABLE devices(
            key TEXT PRIMARY KEY, name TEXT NOT NULL, platform TEXT NOT NULL,
            source TEXT NOT NULL, grant_id TEXT, scopes TEXT NOT NULL,
            lease_until INTEGER, created_at INTEGER NOT NULL, last_seen_at INTEGER);
         CREATE TABLE IF NOT EXISTS push_tickets(
            ticket TEXT PRIMARY KEY, device_key TEXT NOT NULL, push_key TEXT, ctx TEXT, name TEXT,
            created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS activity_tickets(
            ticket TEXT PRIMARY KEY, bot_id TEXT NOT NULL, device_key TEXT NOT NULL, created_at INTEGER NOT NULL);
         INSERT INTO kv(k, v) VALUES('schema', '3') ON CONFLICT(k) DO UPDATE SET v = '3';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_4(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         ALTER TABLE entries ADD COLUMN thread_id TEXT;
         CREATE INDEX IF NOT EXISTS entries_thread ON entries(bot_id, thread_id, seq);
         DELETE FROM kv WHERE k GLOB 'context.*';
         INSERT INTO kv(k, v) VALUES('schema', '4') ON CONFLICT(k) DO UPDATE SET v = '4';
         COMMIT;",
    )?;
    Ok(())
}

/// Thread replies join their chat in time order. Each thread's first user reply quotes the message the thread was
/// on; a routine run's own reply stays in its trace, since its result is already in the chat, and the result shows
/// the run's trace. Thread sessions and read marks go (a routine run's session stays for its recovery). Rows whose
/// chat changes get new revs so synced clients pick them up, and keep their old one as `contentRev`. Thread trace
/// (thoughts, tool calls) keeps its rev: only the dropped column changed, and resending every run's trace would
/// flood each client's first catch-up.
fn migrate_5(c: &Connection) -> Result<()> {
    let tx = c.unchecked_transaction()?;
    let changed: Vec<String> = tx
        .prepare(
            "SELECT id FROM entries
             WHERE (thread_id IS NOT NULL AND (kind IN ('user', 'permission', 'notice')
                                               OR (kind = 'agent' AND json_extract(data, '$.final') = 1)))
               OR json_extract(data, '$.thread') IS NOT NULL OR id GLOB 'routine-result-*' ORDER BY seq",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    tx.execute_batch(
        // Without it each subquery below scans the whole table, for every row it is asked about.
        "CREATE INDEX migrate5_thread ON entries(thread_id, turn, kind);
         UPDATE entries SET data = json_set(data, '$.final', json('false'))
           WHERE thread_id GLOB 'routine-*' AND kind = 'agent' AND json_extract(data, '$.final') = 1
             AND NOT EXISTS (SELECT 1 FROM entries u WHERE u.thread_id = entries.thread_id AND u.turn = entries.turn
                               AND u.kind = 'user');
         UPDATE entries SET turn = COALESCE((SELECT MIN(t.turn) FROM entries t
                                             WHERE t.thread_id = 'routine-' || substr(entries.id, 16) AND t.turn > 0), turn)
           WHERE id GLOB 'routine-result-*';
         UPDATE entries SET data = json_set(data, '$.replyTo', json((SELECT json_object(
               'id', r.id,
               'author', CASE WHEN r.kind = 'user' THEN 'user' ELSE COALESCE(json_extract(r.data, '$.author'), r.bot_id) END,
               -- `replies::quote`'s text: the message's, or its files' names.
               'text', substr(COALESCE(NULLIF(json_extract(r.data, '$.text'), ''),
                                       (SELECT group_concat(json_extract(a.value, '$.name'), ', ')
                                          FROM json_each(r.data, '$.attachments') a), ''), 1, 500))
             FROM entries r WHERE r.id = entries.thread_id)))
           WHERE kind = 'user' AND EXISTS (SELECT 1 FROM entries r WHERE r.id = entries.thread_id)
             AND seq = (SELECT MIN(f.seq) FROM entries f WHERE f.thread_id = entries.thread_id AND f.kind = 'user');
         UPDATE entries SET data = json_remove(data, '$.thread') WHERE json_extract(data, '$.thread') IS NOT NULL;
         DROP INDEX migrate5_thread;
         DROP INDEX IF EXISTS entries_thread;
         ALTER TABLE entries DROP COLUMN thread_id;
         DELETE FROM kv WHERE k GLOB 'read.*' OR (k GLOB 'lane.*' AND NOT k GLOB 'lane.session.*/routine-*');
         INSERT INTO kv(k, v) VALUES('schema', '5') ON CONFLICT(k) DO UPDATE SET v = '5';",
    )?;
    for id in changed {
        let rev = super::next_rev(&tx)?;
        // A message the user read stays read (`contentRev`, as for a bot's reaction).
        tx.execute(
            "UPDATE entries SET rev = ?2, data = CASE WHEN json_extract(data, '$.contentRev') IS NULL
               THEN json_set(data, '$.contentRev', rev) ELSE data END WHERE id = ?1",
            rusqlite::params![id, rev],
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn migrate_6(c: &Connection) -> Result<()> {
    c.execute_batch(
        "BEGIN;
         DELETE FROM entries WHERE kind = 'notice' AND json_extract(data, '$.style') = 'divider';
         INSERT INTO kv(k, v) VALUES('schema', '6') ON CONFLICT(k) DO UPDATE SET v = '6';
         COMMIT;",
    )?;
    Ok(())
}

fn migrate_7(c: &Connection) -> Result<()> {
    let has: bool =
        c.query_row("SELECT count(*) > 0 FROM pragma_table_info('devices') WHERE name = 'account'", [], |r| r.get(0))?;
    if !has {
        c.execute_batch("ALTER TABLE devices ADD COLUMN account TEXT;")?;
    }
    c.execute_batch("INSERT INTO kv(k, v) VALUES('schema', '7') ON CONFLICT(k) DO UPDATE SET v = '7';")?;
    Ok(())
}

/// A bot's room thread in a group (`thread-room-`) became its group chat there (`chat::group::chats`), under a new id: the old rows go, with
/// their transcripts (the room's words are in the group's own) and turn counts. Each start checks, so it is cheap once
/// none are left.
fn drop_room_threads(c: &Connection) -> Result<()> {
    let old = "thread-room-";
    c.execute(&format!("DELETE FROM entries WHERE bot_id GLOB '{old}*'"), [])?;
    c.execute(&format!("DELETE FROM bots WHERE id GLOB '{old}*'"), [])?;
    c.execute(&format!("DELETE FROM kv WHERE k GLOB 'room.turns.{old}*' OR k GLOB 'group.work.notes.*'"), [])?;
    Ok(())
}

/// `push_tickets.level`: the notification level each phone registered (null: everything).
fn ensure_ticket_level(c: &Connection) -> Result<()> {
    let has: bool =
        c.query_row("SELECT count(*) > 0 FROM pragma_table_info('push_tickets') WHERE name = 'level'", [], |r| {
            r.get(0)
        })?;
    if !has {
        c.execute_batch("ALTER TABLE push_tickets ADD COLUMN level TEXT;")?;
    }
    Ok(())
}

fn ensure_no_account(c: &Connection) -> Result<()> {
    let has: bool =
        c.query_row("SELECT count(*) > 0 FROM pragma_table_info('devices') WHERE name = 'no_account'", [], |r| {
            r.get(0)
        })?;
    if !has {
        c.execute_batch("ALTER TABLE devices ADD COLUMN no_account INTEGER NOT NULL DEFAULT 0;")?;
    }
    Ok(())
}

/// The entries a thread put in its bot's chat (cards, files, artifacts) were marked `data.task = {id, title}` (the
/// session) and `data.item` (the piece of work). They become `data.thread` and `data.task`, as new ones are written,
/// so the host and every client read one shape. Revs stay: the schema number in `hello` makes a client fetch again.
/// A bot's stored config is renamed the same way (`taskOf`, `maxAgents`, `taskWorktrees` become `threadOf`,
/// `maxThreads`, `threadWorktrees`), so nothing reads the old names afterwards, `updateBot` included.
/// After step 9 only the workflow branch's databases can still hold one, and none in what a bot's steps are.
fn rename_threads(c: &Connection, version: i64) -> Result<()> {
    let rows = if version < 9 { "true" } else { SAID };
    c.execute_batch(&format!(
        "BEGIN;
         UPDATE entries SET data = json_remove(
             json_set(data, '$.thread', json_extract(data, '$.task'), '$.task', json_extract(data, '$.item')), '$.item')
           WHERE {rows} AND json_valid(data) AND json_type(data, '$.task') = 'object';
         UPDATE bots SET config = json_remove(json_set(config, '$.threadOf', json_extract(config, '$.taskOf')), '$.taskOf')
           WHERE json_valid(config) AND json_type(config, '$.taskOf') = 'text';
         UPDATE bots SET config = json_remove(json_set(config, '$.maxThreads', json_extract(config, '$.maxAgents')), '$.maxAgents')
           WHERE json_valid(config) AND json_type(config, '$.maxAgents') = 'integer';
         UPDATE bots SET config = json_remove(json_set(config, '$.threadWorktrees',
             json(CASE json_type(config, '$.taskWorktrees') WHEN 'false' THEN 'false' ELSE 'true' END)), '$.taskWorktrees')
           WHERE json_valid(config) AND json_type(config, '$.taskWorktrees') IN ('true', 'false');
         COMMIT;"
    ))?;
    Ok(())
}

/// A stored bot with no `maxThreads` at all read as 3 until no ceiling became the default; it is written down as 3 so
/// its limit doesn't change. A stored `null` (Unlimited) and any number stay as they are.
fn pin_threads(c: &Connection) -> Result<()> {
    c.execute_batch(
        "UPDATE bots SET config = json_set(config, '$.maxThreads', 3)
           WHERE json_valid(config) AND json_type(config, '$.maxThreads') IS NULL;",
    )?;
    Ok(())
}

/// The level of what two bots said was kept beside it: on the request (`data.request.level`), and for what a reply
/// brought in from elsewhere in a row of its own (`conversation.ceiling.<conversation>.<source>`). The strictest of them
/// is the conversation's floor here, which step 22 puts on each of its messages. What the peer itself may do isn't taken
/// over: the access rules say that at every turn.
fn floor_conversations(c: &Connection) -> Result<()> {
    use crate::access::{Level, stricter};
    use codync_network::Access;
    let rows = |sql: &str, id: &str| -> Result<Vec<(String, String)>> {
        Ok(c.prepare(sql)?.query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    };
    let talks = rows(
        "SELECT id, COALESCE(json_extract(config, '$.conversation.peer.id'), '') FROM bots
           WHERE json_valid(config) AND json_type(config, '$.conversation') = 'object' AND id != ?1",
        "",
    )?;
    for (id, peer) in talks {
        // One it has already stays: this only makes it stricter.
        let mut kept = rows(
            "SELECT 'floor', json_extract(config, '$.conversation.floor') FROM bots
               WHERE id = ?1 AND json_type(config, '$.conversation.floor') = 'text'
             UNION ALL
             SELECT 'request', json_extract(data, '$.request.level') FROM entries
               WHERE bot_id = ?1 AND json_valid(data) AND json_type(data, '$.request.level') = 'text'",
            &id,
        )?;
        let prefix = format!("conversation.ceiling.{id}.");
        let brought = rows("SELECT k, v FROM kv WHERE substr(k, 1, length(?1)) = ?1", &prefix)?;
        kept.extend(brought.into_iter().filter(|(k, _)| k[prefix.len()..] != peer || peer.is_empty()));
        // A word this host doesn't know is Ask.
        let levels = kept.iter().map(|(_, word)| Level::parse(word).map_or(Access::Ask, Level::ceiling));
        let floor = levels.fold(Access::Allow, stricter);
        if floor.is_ceiling() {
            c.execute(
                "UPDATE bots SET config = json_set(config, '$.conversation.floor', ?1) WHERE id = ?2",
                [Level::of(floor).word(), &id],
            )?;
        }
    }
    Ok(())
}

/// A stored bot's `threadWorktrees` becomes `worktreeMode`: off stays off, on is side by side. Older apps still send
/// and read the bool (`hub::patch`, `hub::sync`), never the store.
fn worktree_modes(c: &Connection) -> Result<()> {
    c.execute_batch(
        "UPDATE bots SET config = json_remove(json_set(config, '$.worktreeMode',
             CASE json_type(config, '$.threadWorktrees') WHEN 'false' THEN 'off' ELSE 'sideBySide' END), '$.threadWorktrees')
           WHERE json_valid(config) AND json_type(config, '$.threadWorktrees') IN ('true', 'false');",
    )?;
    Ok(())
}

/// Slow down near usage limit (`slowNearLimit`) was on by default and is now off. The store wrote the default into every
/// bot's config, so a stored `true` can't tell the default from a choice: every bot goes off, and from here a stored
/// `true` is the user's own.
fn slow_near_limit_off(c: &Connection) -> Result<()> {
    c.execute_batch(
        "UPDATE bots SET config = json_set(config, '$.slowNearLimit', json('false'))
           WHERE json_valid(config) AND json_type(config, '$.slowNearLimit') = 'true';",
    )?;
    Ok(())
}

/// Codync's own Approvals setting (`permission`: `ask` or `auto`) is gone: the agent's mode alone says how a bot is
/// approved. A bot (or parked thread bot) or a thread's own setup (in its bot's box `work.<bot>`, the archive, or
/// what the last thread without a bot started on) that approved automatically in the agent's default mode takes
/// `approveAll`, which approves the same way ([`codync_agent::modes::APPROVE`]); any other keeps its mode, which now
/// decides (Ask with Bypass permissions now works as Bypass permissions).
fn approvals_to_modes(c: &Connection) -> Result<()> {
    for table in ["bots", "parked_threads"] {
        c.execute(
            &format!(
                "UPDATE {table} SET config = json_remove(
                     CASE WHEN json_extract(config, '$.permission') = 'auto' AND COALESCE(json_type(config, '$.mode'), 'null') = 'null'
                          THEN json_set(config, '$.mode', ?1) ELSE config END, '$.permission')
                   WHERE json_valid(config) AND json_type(config, '$.permission') IS NOT NULL;"
            ),
            [codync_agent::modes::APPROVE],
        )?;
    }
    each_setup(c, approval_to_mode)
}

/// Runs `change` on each thread's own setup: in its bot's box (`work.<bot>`, at `/setup/approval`), what the last thread
/// without a bot started on (`plain.lastThread`, at `/approval`) and the archive's, writing back the ones it changed.
fn each_setup(c: &Connection, change: impl Fn(&mut serde_json::Value, &str) -> bool) -> Result<()> {
    let rows = |sql: &str| -> Result<Vec<(String, String)>> {
        Ok(c.prepare(sql)?.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    };
    for (key, json) in rows("SELECT k, v FROM kv WHERE k LIKE 'work.%'")? {
        // A box that isn't JSON is left as it is: its reader skips it the same way.
        let Ok(serde_json::Value::Array(mut tasks)) = serde_json::from_str(&json) else { continue };
        // Every task's, not only up to the first that changed.
        let changed: Vec<bool> = tasks.iter_mut().map(|task| change(task, "/setup/approval")).collect();
        if changed.contains(&true) {
            c.execute("UPDATE kv SET v = ?1 WHERE k = ?2", [serde_json::Value::Array(tasks).to_string(), key])?;
        }
    }
    for (key, json) in rows("SELECT k, v FROM kv WHERE k = 'plain.lastThread'")? {
        let Ok(mut last) = serde_json::from_str(&json) else { continue };
        if change(&mut last, "/approval") {
            c.execute("UPDATE kv SET v = ?1 WHERE k = ?2", [last.to_string(), key])?;
        }
    }
    for (rowid, json) in rows("SELECT CAST(rowid AS TEXT), data FROM thread_archive")? {
        let Ok(mut task) = serde_json::from_str(&json) else { continue };
        if change(&mut task, "/setup/approval") {
            c.execute(
                "UPDATE thread_archive SET data = ?1 WHERE rowid = CAST(?2 AS INTEGER)",
                [task.to_string(), rowid],
            )?;
        }
    }
    Ok(())
}

/// The setup's approval at `pointer` in `value` without its `permission`, `auto` in the agent's default mode taking
/// `approveAll` (see [`approvals_to_modes`]); whether it had one.
fn approval_to_mode(value: &mut serde_json::Value, pointer: &str) -> bool {
    let Some(approval) = value.pointer_mut(pointer).and_then(serde_json::Value::as_object_mut) else { return false };
    let Some(permission) = approval.remove("permission") else { return false };
    if permission == "auto" && approval.get("mode").is_none_or(serde_json::Value::is_null) {
        approval.insert("mode".into(), codync_agent::modes::APPROVE.into());
    }
    true
}

/// pi-acp lists pi's thinking levels as session modes, and Codync offered them under Permissions, so a bot (for itself
/// or its threads, or a thread's own setup) could save `high` as its mode: no other agent has it nor any to stand in
/// for it, so every turn on another agent failed (#1312). Such a mode goes, leaving the agent's default, which is
/// never freer than what the user picked; pi's kept model lists, which still offer them, go too and are read again.
fn thinking_levels_out(c: &Connection) -> Result<()> {
    let levels = serde_json::to_string(&codync_agent::pi::THINKING_LEVELS)?;
    // A bot's own mode, and the one its threads work in with Thread settings on (`BotConfig::thread_mode`).
    for (table, field) in [("bots", "mode"), ("bots", "threadMode"), ("parked_threads", "mode")] {
        c.execute(
            &format!(
                "UPDATE {table} SET config = json_remove(config, '$.{field}')
                   WHERE json_valid(config) AND json_extract(config, '$.{field}') IN (SELECT value FROM json_each(?1));"
            ),
            [&levels],
        )?;
    }
    c.execute("DELETE FROM kv WHERE k GLOB 'models.pi/*'", [])?;
    each_setup(c, |value, pointer| {
        let Some(mode) = value.pointer_mut(&format!("{pointer}/mode")) else { return false };
        if !mode.as_str().is_some_and(|m| codync_agent::pi::THINKING_LEVELS.contains(&m)) {
            return false;
        }
        *mode = serde_json::Value::Null;
        true
    })
}

fn migrate_10(c: &Connection) -> Result<()> {
    if table_exists(c, "workflows")? {
        return Ok(());
    }
    c.execute_batch(include_str!("schema_7.sql"))?;
    Ok(())
}

fn migrate_11(c: &Connection) -> Result<()> {
    if column_exists(c, "source")? {
        return Ok(());
    }
    c.execute_batch(include_str!("schema_8.sql"))?;
    Ok(())
}

fn migrate_12(c: &Connection) -> Result<()> {
    if column_exists(c, "owner_bot_id")? {
        return Ok(());
    }
    c.execute_batch(include_str!("schema_9.sql"))?;
    Ok(())
}

fn migrate_13(c: &Connection) -> Result<()> {
    if version_column(c, "source")? {
        return Ok(());
    }
    c.execute_batch(include_str!("schema_10.sql"))?;
    Ok(())
}

fn table_exists(c: &Connection, name: &str) -> Result<bool> {
    Ok(c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1", [name], |row| {
        row.get::<_, i64>(0)
    })? > 0)
}

fn column_exists(c: &Connection, column: &str) -> Result<bool> {
    table_column(c, "workflows", column)
}

fn version_column(c: &Connection, column: &str) -> Result<bool> {
    table_column(c, "workflow_versions", column)
}

fn table_column(c: &Connection, table: &str, column: &str) -> Result<bool> {
    let sql = if table == "workflows" {
        "SELECT name FROM pragma_table_info('workflows')"
    } else {
        "SELECT name FROM pragma_table_info('workflow_versions')"
    };
    let mut statement = c.prepare(sql)?;
    let names = statement.query_map([], |row| row.get::<_, String>(0))?;
    for name in names {
        if name? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let c = Connection::open(path)?;
        c.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA secure_delete=ON;
             CREATE TABLE IF NOT EXISTS kv(k TEXT PRIMARY KEY, v TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS bots(
                id TEXT PRIMARY KEY, rev INTEGER NOT NULL, deleted INTEGER NOT NULL DEFAULT 0,
                config TEXT NOT NULL, session_id TEXT, read_rev INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE IF NOT EXISTS entries(
                seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT UNIQUE NOT NULL, bot_id TEXT NOT NULL,
                rev INTEGER NOT NULL, kind TEXT NOT NULL, turn INTEGER NOT NULL, data TEXT NOT NULL,
                created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);",
        )?;
        c.execute_batch(
            "CREATE TABLE IF NOT EXISTS workflow_executions(
            step_id TEXT PRIMARY KEY REFERENCES workflow_steps(id) ON DELETE CASCADE,
            agents TEXT NOT NULL);",
        )?;
        c.execute_batch(crate::workflows::native::TABLES)?;
        if !c.prepare("SELECT 1 FROM pragma_table_info('native_workflow_runs') WHERE name='branch'")?.exists([])? {
            c.execute_batch("ALTER TABLE native_workflow_runs ADD COLUMN branch TEXT;")?;
        }
        c.execute_batch(crate::workflows::definitions::TABLES)?;
        c.execute_batch(crate::workflows::definitions::location::TABLES)?;
        c.execute_batch(super::archive::TABLES)?;
        c.execute_batch(super::plans::TABLES)?;
        c.execute_batch(super::remote_activity::TABLES)?;
        c.execute_batch(super::actions::TABLES)?;
        c.execute_batch(super::durable::TABLES)?;
        c.execute_batch(super::rounds::TABLES)?;
        c.execute_batch(super::rounds::records::TABLES)?;
        c.execute_batch(super::step_texts::TABLES)?;
        // An older one waits for the host that will serve it: `codync-host install` or `reset-token` may open it here
        // while the host before goes on writing it.
        if version(&c)? == 0 {
            bring_up(&c)?;
        }
        let secret_key = if path == Path::new(":memory:") {
            let mut key = vec![0; 32];
            getrandom::fill(&mut key).map_err(|_| anyhow::anyhow!("random key unavailable"))?;
            Some(zeroize::Zeroizing::new(key))
        } else {
            None
        };
        Ok(Self {
            icon_lock: tokio::sync::Mutex::new(()),
            db: Mutex::new(c),
            connector_lock: Mutex::new(()),
            secret_key: Mutex::new(secret_key),
            vault_unlock: std::sync::Arc::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LockExt;
    use crate::store::WorktreeMode;

    fn temp_db() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("t.db")
    }

    /// The host that serves it starts.
    fn started(path: &Path) -> Store {
        let s = Store::open(path).unwrap();
        s.take_over().unwrap();
        s
    }

    /// Opening it is quick however large it is, and leaves the older host, which may still serve, its own indexes.
    #[test]
    fn an_older_hosts_database_gets_its_new_indexes_from_the_host_that_serves_it() {
        let path = temp_db();
        let s = started(&path);
        s.db.locked()
            .execute_batch(
                "DROP INDEX entries_news;
                 DROP INDEX entries_turn;
                 CREATE INDEX entries_unread ON entries(bot_id, rev) WHERE kind = 'agent';
                 UPDATE kv SET v = '18' WHERE k = 'schema';",
            )
            .unwrap();
        drop(s);
        let indexes = |s: &Store| {
            let sql = "SELECT group_concat(name, ' ' ORDER BY name) FROM sqlite_master
                       WHERE type = 'index' AND tbl_name = 'entries' AND sql IS NOT NULL";
            s.db.locked().query_row(sql, [], |r| r.get::<_, String>(0)).unwrap()
        };
        let s = Store::open(&path).unwrap();
        assert_eq!(indexes(&s), "entries_bot entries_recalled entries_rev entries_unread entries_waiting");
        s.take_over().unwrap();
        assert_eq!(indexes(&s), "entries_bot entries_news entries_recalled entries_rev entries_turn entries_waiting");
        // Windows deletes no file that is still open.
        drop(s);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    /// Words a host before 2.65.0 kept a level for hold every message of their conversation; the peer's own rule, read
    /// live now, and a conversation that has none leave it free.
    #[test]
    fn a_conversations_kept_levels_hold_what_was_said_there() {
        let path = temp_db();
        let s = started(&path);
        {
            let c = s.db.locked();
            let say = |id: &str, bot: &str, data: &str| {
                c.execute(
                    "INSERT INTO entries(id, bot_id, rev, kind, turn, data, created_at, updated_at)
                       VALUES (?1, ?2, 1, 'agent', 1, ?3, 1, 1)",
                    [id, bot, data],
                )
                .unwrap();
            };
            let add = |id: &str, talk: &str| {
                let config = format!(r#"{{"id":"{id}","name":"t","members":["{id}-1"],"conversation":{talk}}}"#);
                c.execute("INSERT INTO bots(id, rev, config) VALUES (?1, 1, ?2)", [id, &config]).unwrap();
                say(&format!("said-{id}"), id, r#"{"text":"y","final":true}"#);
            };
            for id in ["free", "asked", "mixed", "brought", "odd"] {
                add(id, "{}");
            }
            add("ruled", r#"{"peer":{"id":"rev@laptop","name":"rev"}}"#);
            for (id, bot, level) in [
                ("1", "free", "null"),
                ("2", "asked", r#""auto""#),
                ("3", "mixed", r#""ask""#),
                ("4", "mixed", r#""auto""#),
                ("5", "odd", r#""later""#),
            ] {
                say(id, bot, &format!(r#"{{"text":"x","request":{{"id":"r","level":{level}}}}}"#));
            }
            c.execute_batch(
                "INSERT INTO kv(k, v) VALUES ('conversation.ceiling.brought.asked', 'deny'),
                   ('conversation.ceiling.ruled.rev@laptop', 'ask');
                 UPDATE kv SET v = '18' WHERE k = 'schema';",
            )
            .unwrap();
        }
        drop(s);
        let s = started(&path);
        let held = |id: &str| s.entry(&format!("said-{id}")).unwrap().data["level"].as_str().map(str::to_owned);
        let levels = ["free", "asked", "mixed", "brought", "odd", "ruled"].map(held);
        let words = [None, Some("auto"), Some("ask"), Some("ask"), Some("ask"), None];
        assert_eq!(levels, words.map(|w| w.map(str::to_owned)));
        // Windows deletes no file that is still open.
        drop(s);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    /// Most of a large database is what tools put out, and reading all of it for each step took an update past the time
    /// its updater waits.
    #[test]
    fn what_a_bots_tools_put_out_is_left_as_it_is() {
        let path = temp_db();
        let s = started(&path);
        let asked = r#"{"text":"x","final":true,"request":{"id":"r","from":"a","to":"b","status":"completed"}}"#;
        for kind in ["agent", "tool", "thought"] {
            let row = "INSERT INTO entries(id, bot_id, rev, kind, turn, data, created_at, updated_at)
                         VALUES (?1, 'a', 1, ?1, 1, ?2, 1, 1)";
            s.db.locked().execute(row, [kind, asked]).unwrap();
        }
        s.kv_set("schema", "18").unwrap();
        assert_eq!(s.older().unwrap(), Some(18));
        drop(s);
        let s = started(&path);
        assert_eq!(s.older().unwrap(), None);
        let data = |id: &str| s.entry(id).unwrap().data;
        assert_eq!(data("agent")["request"]["to"], serde_json::json!([{"id": "b", "state": "answered"}]));
        let before: serde_json::Value = serde_json::from_str(asked).unwrap();
        assert_eq!([data("tool"), data("thought")], [before.clone(), before]);
        drop(s);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    /// A step that runs again leaves a floor as strict as it was.
    #[test]
    fn a_conversations_floor_only_gets_stricter() {
        let s = Store::open(Path::new(":memory:")).unwrap();
        for (floor, kept, then) in [("ask", "auto", "ask"), ("auto", "ask", "ask"), ("auto", "allow", "auto")] {
            let config = format!(r#"{{"id":"t","name":"t","conversation":{{"floor":"{floor}"}}}}"#);
            let c = s.db.locked();
            c.execute("INSERT OR REPLACE INTO bots(id, rev, config) VALUES ('t', 1, ?1)", [&config]).unwrap();
            c.execute("INSERT OR REPLACE INTO kv(k, v) VALUES ('conversation.ceiling.t.x', ?1)", [kept]).unwrap();
            for _ in 0..2 {
                floor_conversations(&c).unwrap();
                let sql = "SELECT json_extract(config, '$.conversation.floor') FROM bots WHERE id = 't'";
                assert_eq!(c.query_row(sql, [], |row| row.get::<_, String>(0)).unwrap(), then, "{floor}, {kept}");
            }
        }
    }

    #[test]
    fn migrations_replace_the_old_ticket_table() {
        let db = temp_db();
        {
            let c = Connection::open(&db).unwrap();
            c.execute_batch(
                "CREATE TABLE kv(k TEXT PRIMARY KEY, v TEXT NOT NULL);
                 CREATE TABLE devices(ticket TEXT PRIMARY KEY, name TEXT, created_at INTEGER NOT NULL);
                 INSERT INTO devices VALUES('old', 'iPhone', 1);",
            )
            .unwrap();
        }
        let s = started(&db);
        assert!(s.devices().unwrap().is_empty());
        assert_eq!(s.kv_get("schema"), Some(SCHEMA.to_string()));
        drop(s);
        let s = started(&db);
        assert!(s.devices().unwrap().is_empty(), "reopening keeps the new table");
    }

    #[test]
    fn the_guessed_cache_lifetime_goes_and_each_sessions_ttl_stays() {
        let db = temp_db();
        {
            let s = Store::open(&db).unwrap();
            s.kv_set("cache.life.b", "oneHour").unwrap();
            s.kv_set("cache.b.s1", "{}").unwrap();
            s.kv_set("schema", "18").unwrap();
        }
        let s = started(&db);
        assert_eq!(s.kv_get("cache.life.b"), None);
        assert_eq!(s.kv_get("cache.b.s1").as_deref(), Some("{}"));
    }

    #[test]
    fn only_the_old_room_rows_go_at_start() {
        let db = temp_db();
        {
            let c = Connection::open(&db).unwrap();
            Store::open(&db).unwrap();
            for id in ["thread-room-g.b", "thread-1", "groupchat-g.b", "b"] {
                c.execute("INSERT INTO bots(id, rev, config) VALUES(?1, 1, '{}')", [id]).unwrap();
                c.execute(
                    "INSERT INTO entries(id, bot_id, rev, kind, turn, data, created_at, updated_at)
                     VALUES(?1, ?2, 1, 'agent', 0, '{}', 0, 0)",
                    [format!("e-{id}"), id.to_owned()],
                )
                .unwrap();
            }
            c.execute_batch(
                "INSERT INTO kv(k, v) VALUES('room.turns.thread-room-g.b', '3'), ('group.work.notes.g', 'x'),
                   ('group.chat.turns.groupchat-g.b', '2');",
            )
            .unwrap();
        }
        let s = started(&db);
        let c = s.db.locked();
        let ids = |sql: &str| -> Vec<String> {
            let mut q = c.prepare(sql).unwrap();
            q.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
        };
        assert_eq!(ids("SELECT id FROM bots ORDER BY id"), ["b", "groupchat-g.b", "thread-1"]);
        assert_eq!(ids("SELECT bot_id FROM entries ORDER BY bot_id"), ["b", "groupchat-g.b", "thread-1"]);
        let kv = ids("SELECT k FROM kv WHERE k GLOB '*turns*' OR k GLOB 'group.*' ORDER BY k");
        assert_eq!(kv, ["group.chat.turns.groupchat-g.b"]);
    }

    #[test]
    fn session_reset_dividers_leave_the_chat() {
        let db = temp_db();
        {
            let c = Connection::open(&db).unwrap();
            Store::open(&db).unwrap();
            c.execute_batch(
                "UPDATE kv SET v = '5' WHERE k = 'schema';
                 INSERT INTO entries(id, bot_id, rev, kind, turn, data, created_at, updated_at) VALUES
                   ('reset', 'b', 1, 'notice', 0, '{\"text\":\"New session\",\"style\":\"divider\"}', 0, 0),
                   ('info', 'b', 2, 'notice', 0, '{\"text\":\"Routine · News\"}', 0, 0);",
            )
            .unwrap();
        }
        let s = started(&db);
        let chat: Vec<String> = s.history("b", i64::MAX, 10).unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(chat, ["info"]);
        assert_eq!(s.kv_get("schema"), Some(SCHEMA.to_string()));
    }

    #[test]
    fn stored_bots_and_what_a_thread_put_in_the_chat_are_renamed_from_task_and_item() {
        let db = temp_db();
        {
            let c = Connection::open(&db).unwrap();
            Store::open(&db).unwrap();
            c.execute_batch(
                "UPDATE kv SET v = '8' WHERE k = 'schema';
                 INSERT INTO entries(id, bot_id, rev, kind, turn, data, created_at, updated_at) VALUES
                   ('card', 'b', 1, 'permission', 1, '{\"status\":\"pending\",\"author\":\"b\",\"task\":{\"id\":\"task-1\",\"title\":\"Fix login\"},\"item\":\"i1\"}', 0, 0),
                   ('file', 'b', 2, 'agent', 1, '{\"files\":[],\"task\":{\"id\":\"task-1\",\"title\":\"Fix login\"},\"item\":null}', 0, 0),
                   ('own', 'b', 3, 'agent', 1, '{\"text\":\"hi\",\"final\":true}', 0, 0),
                   ('cut', 'b', 4, 'agent', 1, '{\"task\":{\"id\":', 0, 0);
                 INSERT INTO bots(id, rev, config) VALUES
                   ('b', 1, '{\"id\":\"b\",\"name\":\"B\",\"backend\":\"claude\",\"maxAgents\":2,\"taskWorktrees\":true}'),
                   ('task-1', 2, '{\"id\":\"task-1\",\"name\":\"B\",\"backend\":\"claude\",\"taskOf\":\"b\",\"maxAgents\":5,\"taskWorktrees\":false}');",
            )
            .unwrap();
        }
        // `cut` isn't JSON: the store still opens, and the row stays as it was.
        let s = started(&db);
        let cut: String =
            s.db.locked().query_row("SELECT data FROM entries WHERE id = 'cut'", [], |r| r.get(0)).unwrap();
        assert_eq!(cut, "{\"task\":{\"id\":");
        let thread = s.bot("task-1").unwrap().expect("the thread bot").config;
        assert_eq!(
            (thread.thread_of.as_deref(), thread.max_threads, thread.worktree_mode),
            (Some("b"), Some(5), WorktreeMode::Off)
        );
        assert!(s.thread_bots().unwrap().iter().any(|row| row.config.id == "task-1"), "known by the id it had");
        s.db.locked()
            .execute_batch("INSERT INTO bots(id, rev, config) VALUES ('bare', 3, '{\"id\":\"bare\",\"name\":\"B\",\"backend\":\"claude\"}'), ('free', 4, '{\"id\":\"free\",\"name\":\"F\",\"backend\":\"claude\",\"maxThreads\":null}'); UPDATE kv SET v = '16' WHERE k = 'schema';")
            .unwrap();
        drop(s);
        let s = started(&db);
        assert_eq!(s.bot("bare").unwrap().expect("bot").config.max_threads, Some(3), "pinned");
        assert_eq!(s.bot("free").unwrap().expect("bot").config.max_threads, None, "unlimited stays");
        let own = s.bot("b").unwrap().expect("the bot").config;
        assert_eq!((own.thread_of, own.max_threads, own.worktree_mode), (None, Some(2), WorktreeMode::SideBySide));
        let stored: String =
            s.db.locked().query_row("SELECT config FROM bots WHERE id = 'task-1'", [], |r| r.get(0)).unwrap();
        assert!(
            !stored.contains("taskOf")
                && !stored.contains("maxAgents")
                && !stored.contains("taskWorktrees")
                && !stored.contains("threadWorktrees"),
            "{stored}"
        );
        let card = s.entry("card").unwrap();
        assert_eq!(card.data["thread"], serde_json::json!({"id": "task-1", "title": "Fix login"}));
        assert_eq!(card.data["task"], "i1");
        assert!(card.data.get("item").is_none() && card.rev == 1, "{:?}", card.data);
        let file = s.entry("file").unwrap().data;
        assert!(file["thread"]["id"] == "task-1" && file["task"].is_null() && file.get("item").is_none(), "{file}");
        assert_eq!(s.entry("own").unwrap().data, serde_json::json!({"text": "hi", "final": true}));
        assert_eq!(s.kv_get("schema"), Some(SCHEMA.to_string()));
    }

    #[test]
    fn slow_near_limit_goes_off_for_bots_that_had_the_old_default() {
        let db = temp_db();
        {
            let c = Connection::open(&db).unwrap();
            Store::open(&db).unwrap();
            c.execute_batch(
                "UPDATE kv SET v = '14' WHERE k = 'schema';
                 INSERT INTO bots(id, rev, config) VALUES
                   ('on', 1, '{\"id\":\"on\",\"name\":\"A\",\"backend\":\"claude\",\"slowNearLimit\":true}'),
                   ('off', 2, '{\"id\":\"off\",\"name\":\"B\",\"backend\":\"claude\",\"slowNearLimit\":false}'),
                   ('old', 3, '{\"id\":\"old\",\"name\":\"C\",\"backend\":\"claude\"}');",
            )
            .unwrap();
        }
        let s = started(&db);
        for id in ["on", "off", "old"] {
            assert!(!s.bot(id).unwrap().expect("the bot").config.slow_near_limit, "{id}");
        }
        // Turned on after the migration, it stays on when the store opens again.
        let mut on = s.bot("on").unwrap().expect("the bot").config;
        on.slow_near_limit = true;
        s.save_bot(&on).unwrap();
        drop(s);
        let s = started(&db);
        assert!(s.bot("on").unwrap().expect("the bot").config.slow_near_limit);
        assert_eq!(s.kv_get("schema"), Some(SCHEMA.to_string()));
    }

    #[test]
    fn a_pi_thinking_level_saved_as_a_mode_goes() {
        let db = temp_db();
        {
            let c = Connection::open(&db).unwrap();
            Store::open(&db).unwrap();
            c.execute_batch(
                "UPDATE kv SET v = '20' WHERE k = 'schema';
                 INSERT INTO bots(id, rev, config) VALUES
                   ('high', 1, '{\"id\":\"high\",\"name\":\"A\",\"backend\":\"claude\",\"mode\":\"high\"}'),
                   ('bypass', 2, '{\"id\":\"bypass\",\"name\":\"B\",\"backend\":\"pi\",\"mode\":\"bypassPermissions\"}'),
                   ('threads', 3, '{\"id\":\"threads\",\"name\":\"C\",\"backend\":\"claude\",\"mode\":\"plan\",\"threadMode\":\"low\"}');
                 INSERT INTO kv(k, v) VALUES
                   ('work.high', '[{\"id\":\"t1\",\"setup\":{\"approval\":{\"mode\":\"xhigh\"}}},
                                  {\"id\":\"t2\",\"setup\":{\"approval\":{\"mode\":\"plan\"}}}]'),
                   ('models.pi/', '{\"at\":1,\"list\":{\"models\":[]}}'),
                   ('models.claude/', '{\"at\":1,\"list\":{\"models\":[]}}');
                 INSERT INTO parked_threads(id, bot, config) VALUES
                   ('th', 'high', '{\"id\":\"th\",\"name\":\"T\",\"backend\":\"pi\",\"mode\":\"max\"}');",
            )
            .unwrap();
        }
        let s = started(&db);
        let mode = |id: &str| s.bot(id).unwrap().expect("the bot").config.mode;
        assert_eq!(mode("high"), None, "another agent runs it in its default, not \"doesn't have high\"");
        assert_eq!(mode("bypass").as_deref(), Some("bypassPermissions"));
        let threads = s.bot("threads").unwrap().expect("the bot").config;
        assert_eq!((threads.mode.as_deref(), threads.thread_mode), (Some("plan"), None), "its threads' mode too");
        let tasks: serde_json::Value = serde_json::from_str(&s.kv_get("work.high").unwrap()).unwrap();
        assert_eq!(tasks[0]["setup"]["approval"]["mode"], serde_json::Value::Null);
        assert_eq!(tasks[1]["setup"]["approval"]["mode"], "plan");
        assert_eq!((s.kv_get("models.pi/"), s.kv_get("models.claude/").is_some()), (None, true));
        let parked: String = s.db.locked().query_row("SELECT config FROM parked_threads", [], |r| r.get(0)).unwrap();
        assert!(!parked.contains("max"), "{parked}");
    }

    #[test]
    fn approvals_give_way_to_the_agents_mode() {
        let db = temp_db();
        {
            let c = Connection::open(&db).unwrap();
            Store::open(&db).unwrap();
            c.execute_batch(
                "UPDATE kv SET v = '15' WHERE k = 'schema';
                 INSERT INTO bots(id, rev, config) VALUES
                   ('auto', 1, '{\"id\":\"auto\",\"name\":\"A\",\"backend\":\"claude\",\"permission\":\"auto\"}'),
                   ('autoPlan', 2, '{\"id\":\"autoPlan\",\"name\":\"B\",\"backend\":\"claude\",\"permission\":\"auto\",\"mode\":\"plan\"}'),
                   ('askBypass', 3, '{\"id\":\"askBypass\",\"name\":\"C\",\"backend\":\"claude\",\"permission\":\"ask\",\"mode\":\"bypassPermissions\"}'),
                   ('ask', 4, '{\"id\":\"ask\",\"name\":\"D\",\"backend\":\"claude\",\"permission\":\"ask\"}');
                 INSERT INTO kv(k, v) VALUES
                   ('work.auto', '[{\"id\":\"t1\",\"setup\":{\"approval\":{\"permission\":\"auto\",\"mode\":null}}},
                                  {\"id\":\"t2\",\"setup\":{\"approval\":{\"permission\":\"ask\",\"mode\":\"plan\"}}},
                                  {\"id\":\"t3\",\"setup\":{}}]'),
                   ('work.cut', '[{'),
                   ('plain.lastThread', '{\"backend\":\"codex\",\"approval\":{\"permission\":\"auto\",\"mode\":null}}');
                 INSERT INTO parked_threads(id, bot, config) VALUES
                   ('th', 'auto', '{\"id\":\"th\",\"name\":\"T\",\"backend\":\"claude\",\"permission\":\"auto\"}');
                 INSERT INTO thread_archive(bot, task, ended_at, data) VALUES
                   ('auto', 'old', 1, '{\"id\":\"old\",\"setup\":{\"approval\":{\"permission\":\"auto\"}}}');",
            )
            .unwrap();
        }
        let s = started(&db);
        let mode = |id: &str| s.bot(id).unwrap().expect("the bot").config.mode;
        assert_eq!(mode("auto").as_deref(), Some(codync_agent::modes::APPROVE), "approved everything: still does");
        assert_eq!(mode("autoPlan").as_deref(), Some("plan"), "a mode it picked decides");
        assert_eq!(mode("askBypass").as_deref(), Some("bypassPermissions"));
        assert_eq!(mode("ask"), None);
        let raw: String =
            s.db.locked().query_row("SELECT config FROM bots WHERE id = 'auto'", [], |r| r.get(0)).unwrap();
        assert!(!raw.contains("permission"), "{raw}");
        let tasks: serde_json::Value = serde_json::from_str(&s.kv_get("work.auto").unwrap()).unwrap();
        assert_eq!(tasks[0]["setup"]["approval"], serde_json::json!({"mode": codync_agent::modes::APPROVE}));
        assert_eq!(tasks[1]["setup"]["approval"], serde_json::json!({"mode": "plan"}));
        assert_eq!(tasks[2]["setup"], serde_json::json!({}));
        assert_eq!(s.kv_get("work.cut").as_deref(), Some("[{"), "not JSON: left as it was");
        let last: serde_json::Value = serde_json::from_str(&s.kv_get("plain.lastThread").unwrap()).unwrap();
        assert_eq!(last["approval"], serde_json::json!({"mode": codync_agent::modes::APPROVE}));
        let c = s.db.locked();
        let parked: String = c.query_row("SELECT config FROM parked_threads", [], |r| r.get(0)).unwrap();
        let archived: String = c.query_row("SELECT data FROM thread_archive", [], |r| r.get(0)).unwrap();
        drop(c);
        let parked: serde_json::Value = serde_json::from_str(&parked).unwrap();
        assert_eq!((parked["mode"].as_str(), parked.get("permission")), (Some(codync_agent::modes::APPROVE), None));
        let archived: serde_json::Value = serde_json::from_str(&archived).unwrap();
        assert_eq!(archived["setup"]["approval"], serde_json::json!({"mode": codync_agent::modes::APPROVE}));
        assert_eq!(s.kv_get("schema"), Some(SCHEMA.to_string()));
    }

    #[test]
    fn threads_merge_into_their_chat() {
        let db = temp_db();
        {
            let c = Connection::open(&db).unwrap();
            Store::open(&db).unwrap();
            c.execute_batch(
                "UPDATE kv SET v = '4' WHERE k = 'schema';
                 ALTER TABLE entries ADD COLUMN thread_id TEXT;
                 INSERT INTO kv(k, v) VALUES('rev', '10'), ('read.root', '9'), ('lane.session.b@b/root', 's1'),
                   ('lane.session.b@b/routine-r1', 's2');
                 INSERT INTO entries(id, bot_id, thread_id, rev, kind, turn, data, created_at, updated_at) VALUES
                   ('root', 'b', NULL, 1, 'agent', 1, '{\"text\":\"Plan ready\",\"final\":true,\"author\":\"b\",\"thread\":{\"count\":2}}', 0, 0),
                   ('q', 'b', 'root', 2, 'user', 2, '{\"text\":\"why?\"}', 0, 0),
                   ('a', 'b', 'root', 3, 'agent', 2, '{\"text\":\"because\",\"final\":true}', 0, 0),
                   ('routine-r1', 'b', NULL, 4, 'notice', 0, '{\"text\":\"Routine · News\"}', 0, 0),
                   ('run', 'b', 'routine-r1', 5, 'agent', 3, '{\"text\":\"Today…\",\"final\":true}', 0, 0),
                   ('routine-result-r1', 'b', NULL, 6, 'agent', 0, '{\"text\":\"Today…\",\"final\":true}', 0, 0),
                   ('tool', 'b', 'routine-r1', 7, 'tool', 3, '{\"title\":\"Read\"}', 0, 0),
                   ('shot', 'b', NULL, 8, 'user', 4, '{\"text\":\"\",\"attachments\":[{\"name\":\"a.png\"}],\"thread\":{\"count\":1}}', 0, 0),
                   ('see', 'b', 'shot', 9, 'user', 5, '{\"text\":\"see?\"}', 0, 0);",
            )
            .unwrap();
        }
        let s = started(&db);
        let chat: Vec<String> = s.history("b", i64::MAX, 10).unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(
            chat,
            ["root", "q", "a", "routine-r1", "run", "routine-result-r1", "tool", "shot", "see"],
            "one chat, in time order"
        );
        let quote = s.entry("q").unwrap().data["replyTo"].clone();
        assert_eq!(quote, serde_json::json!({"id": "root", "author": "b", "text": "Plan ready"}));
        assert!(s.entry("root").unwrap().data.get("thread").is_none());
        assert_eq!(s.entry("run").unwrap().data["final"], false, "the run's reply was already copied into the chat");
        assert_eq!(s.entry("routine-result-r1").unwrap().turn, 3, "the result shows the run's trace");
        assert_eq!(s.entry("see").unwrap().data["replyTo"]["text"], "a.png", "a files-only message quotes its files");
        assert!(s.entry("q").unwrap().rev > 10, "synced clients get the changes");
        assert_eq!(s.entry("tool").unwrap().rev, 7, "thread trace isn't sent again");
        assert_eq!(s.badge("b", 10).unread, 0, "a read chat stays read");
        assert_eq!(s.kv_get("read.root"), None);
        assert_eq!(s.kv_get("lane.session.b@b/root"), None);
        assert_eq!(s.kv_get("lane.session.b@b/routine-r1").as_deref(), Some("s2"), "a run's session stays");
    }
}

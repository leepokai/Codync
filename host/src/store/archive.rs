//! Older threads (`chat::work::archive`): ended tasks out of their bots' boxes, and the thread bots no task in a box
//! names any more, parked out of `bots` so the lists of threads every pass reads stay short.

use super::{BotConfig, Store, next_rev, write_kv};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeSet;
use std::fmt;

/// The tables, made with the others (`Store::open`): nothing older changes, so the schema stays.
pub(super) const TABLES: &str = "CREATE TABLE IF NOT EXISTS thread_archive(
        bot TEXT NOT NULL, task TEXT NOT NULL, thread TEXT, ended_at INTEGER NOT NULL, data TEXT NOT NULL,
        PRIMARY KEY(bot, task));
     CREATE INDEX IF NOT EXISTS thread_archive_ended ON thread_archive(ended_at);
     CREATE INDEX IF NOT EXISTS thread_archive_thread ON thread_archive(thread);
     CREATE TABLE IF NOT EXISTS parked_threads(
        id TEXT PRIMARY KEY, bot TEXT NOT NULL, config TEXT NOT NULL, session_id TEXT,
        read_rev INTEGER NOT NULL DEFAULT 0);
     CREATE INDEX IF NOT EXISTS parked_threads_bot ON parked_threads(bot);
     CREATE TABLE IF NOT EXISTS expired_thread_deletions(thread TEXT PRIMARY KEY NOT NULL);";

/// One archived task: its bot and the task as JSON.
pub struct Archived {
    pub bot: String,
    pub data: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnparkError {
    Storage,
    Decode,
}

impl UnparkError {
    pub(crate) fn category(self) -> &'static str {
        match self {
            Self::Storage => "storage",
            Self::Decode => "decode",
        }
    }
}

impl fmt::Display for UnparkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "couldn't restore a parked thread ({})", self.category())
    }
}

impl std::error::Error for UnparkError {}

pub(crate) struct ExpiredArchive<T> {
    pub tasks: Vec<T>,
    pub threads: Vec<(String, Result<(), UnparkError>)>,
    pub unreadable_owner: bool,
}

#[derive(serde::Deserialize)]
struct ArchivedTaskThread {
    #[serde(alias = "task")]
    thread: Option<String>,
}

impl ArchivedTaskThread {
    fn from_json(data: &str) -> Option<String> {
        serde_json::from_str::<Self>(data).ok()?.thread
    }
}

/// Leaves out the tasks whose thread is gone (a host from before the archive deleted it a week after it ended): they
/// can't be opened any more, only recalled.
const THREAD_KEPT: &str = "(thread IS NULL OR thread IN (SELECT id FROM parked_threads)
     OR thread IN (SELECT id FROM bots WHERE deleted = 0))";

fn archived(row: &rusqlite::Row<'_>) -> rusqlite::Result<Archived> {
    Ok(Archived { bot: row.get(0)?, data: row.get(1)? })
}

fn archived_task(c: &Connection, bot: &str, task: &str) -> Result<Option<String>> {
    Ok(c.query_row("SELECT data FROM thread_archive WHERE bot = ?1 AND task = ?2", [bot, task], |r| r.get(0))
        .optional()?)
}

fn unpark(tx: &Connection, id: &str) -> Result<Option<BotConfig>, UnparkError> {
    let parked: Option<(String, Option<String>, i64)> = tx
        .query_row("DELETE FROM parked_threads WHERE id = ?1 RETURNING config, session_id, read_rev", [id], |r| {
            #[cfg(test)]
            if let Some(detail) = unpark_failure(id, UnparkError::Storage) {
                return Err(rusqlite::Error::InvalidParameterName(detail.to_owned()));
            }
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()
        .map_err(|_| UnparkError::Storage)?;
    let Some((config, session, read_rev)) = parked else { return Ok(None) };
    let decoded = serde_json::from_str(&config);
    #[cfg(test)]
    let decoded =
        unpark_failure(id, UnparkError::Decode).map_or(decoded, |detail| Err(serde::de::Error::custom(detail)));
    let cfg = decoded.map_err(|_| UnparkError::Decode)?;
    let rev = next_rev(tx).map_err(|_| UnparkError::Storage)?;
    tx.execute(
        "INSERT OR REPLACE INTO bots(id, rev, config, session_id, read_rev) VALUES(?1, ?2, ?3, ?4, ?5)",
        params![id, rev, config, session, read_rev],
    )
    .map_err(|_| UnparkError::Storage)?;
    Ok(Some(cfg))
}

fn take_expired<T, E>(
    tx: &mut rusqlite::Transaction<'_>,
    before: i64,
    decode: &impl Fn(&str) -> Result<T, E>,
    keep: &impl Fn(&str, &T, &dyn Fn(&str) -> bool) -> bool,
    failed_threads: &mut BTreeSet<String>,
    result: &mut ExpiredArchive<T>,
) -> Result<bool> {
    let mut decoded = Vec::new();
    let mut deferred = false;
    let mut kept_threads = failed_threads.clone();
    let mut retained_threads = BTreeSet::new();
    {
        let mut st = tx.prepare("SELECT rowid, thread, data, bot FROM thread_archive WHERE ended_at < ?1")?;
        let mut rows = st.query([before])?;
        while let Some(row) = rows.next()? {
            let rowid: i64 = row.get(0)?;
            let data = row.get_ref(2)?.as_str();
            let Ok(thread) = row.get_ref(1)?.as_str_or_null() else {
                tracing::warn!(category = "storage", "couldn't read an expired archived task's thread");
                kept_threads.extend(data.ok().and_then(ArchivedTaskThread::from_json));
                continue;
            };
            let thread = thread.map(str::to_owned);
            let task = data.map_err(|_| "storage").and_then(|data| decode(data).map_err(|_| "decode"));
            match task {
                Ok(task) => {
                    let Ok(bot) = row.get::<_, String>(3) else {
                        tracing::warn!(category = "storage", "couldn't read an expired archived task's owner");
                        kept_threads.extend(thread);
                        result.unreadable_owner = true;
                        continue;
                    };
                    let archived = |id: &str| {
                        tx.query_row(
                            "SELECT EXISTS (SELECT 1 FROM thread_archive WHERE bot=?1 AND task=?2)",
                            params![bot, id],
                            |row| row.get(0),
                        )
                        .unwrap_or_else(|error| {
                            tracing::warn!(
                                error = format!("{error:#}"),
                                "couldn't check whether archived work remains"
                            );
                            true
                        })
                    };
                    if keep(&bot, &task, &archived) {
                        deferred = true;
                        retained_threads.extend(thread);
                    } else {
                        decoded.push((rowid, thread, task));
                    }
                }
                Err(category) => {
                    tracing::warn!(category, "couldn't read an expired archived task");
                    kept_threads.extend(thread);
                }
            }
        }
    }
    let candidates = {
        let mut st = tx.prepare(
            "SELECT DISTINCT old.thread FROM thread_archive old
             WHERE old.ended_at < ?1 AND old.thread IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM thread_archive newer WHERE newer.thread = old.thread AND newer.ended_at >= ?1)
               AND NOT EXISTS (SELECT 1 FROM bots WHERE id = old.thread)
             ORDER BY old.thread",
        )?;
        let mut rows = st.query([before])?;
        let mut candidates = BTreeSet::new();
        while let Some(row) = rows.next()? {
            if let Ok(id) = row.get_ref(0)?.as_str() {
                candidates.insert(id.to_owned());
            }
        }
        candidates
    };
    if !candidates.is_empty() {
        let mut st =
            tx.prepare("SELECT rowid, thread FROM thread_archive WHERE ended_at >= ?1 AND thread IS NOT NULL")?;
        let mut data = tx.prepare("SELECT data FROM thread_archive WHERE rowid = ?1")?;
        let mut rows = st.query([before])?;
        while let Some(row) = rows.next()? {
            if row.get_ref(1)?.as_str().is_ok() {
                continue;
            }
            tracing::warn!(category = "storage", "couldn't read a retained archived task's thread");
            let thread = data.query_row([row.get::<_, i64>(0)?], |archived| {
                Ok(archived.get_ref(0)?.as_str().ok().and_then(ArchivedTaskThread::from_json))
            })?;
            kept_threads.extend(thread.filter(|id| candidates.contains(id)));
        }
    }

    for id in candidates {
        if kept_threads.contains(&id) || retained_threads.contains(&id) {
            continue;
        }
        let thread = tx.savepoint()?;
        match unpark(&thread, &id) {
            Ok(_) => {
                thread.execute("INSERT OR IGNORE INTO expired_thread_deletions(thread) VALUES(?1)", [&id])?;
                thread.commit()?;
            }
            Err(error) => {
                thread.finish()?;
                kept_threads.insert(id.clone());
                failed_threads.insert(id.clone());
                result.threads.push((id, Err(error)));
            }
        }
    }
    {
        let mut st = tx.prepare("DELETE FROM thread_archive WHERE rowid = ?1")?;
        for (rowid, thread, task) in decoded {
            if !thread.is_some_and(|id| kept_threads.contains(&id)) {
                st.execute([rowid])?;
                result.tasks.push(task);
            }
        }
    };
    Ok(deferred)
}

impl Store {
    /// Keeps `rows` (`(task, thread, ended_at, data)`) of `bot`'s in the archive, in one transaction.
    pub fn archive_tasks(&self, bot: &str, rows: &[(String, Option<String>, i64, String)]) -> Result<()> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        for (task, thread, ended_at, data) in rows {
            tx.execute(
                "INSERT OR REPLACE INTO thread_archive(bot, task, thread, ended_at, data) VALUES(?1, ?2, ?3, ?4, ?5)",
                params![bot, task, thread, ended_at, data],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Archived tasks whose thread still opens that ended before `before`, of `bot` or of every bot, newest first,
    /// `limit` at most.
    pub fn archived_before(&self, bot: Option<&str>, before: i64, limit: i64) -> Result<Vec<Archived>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT bot, data FROM thread_archive WHERE ended_at < ?1 AND (?2 IS NULL OR bot = ?2) AND {THREAD_KEPT}
             ORDER BY ended_at DESC LIMIT ?3"
        ))?;
        Ok(st.query_map(params![before, bot, limit], archived)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Archived tasks whose thread still opens that ended at `at`, of `bot` or of every bot: a page ends after them all.
    pub fn archived_at(&self, bot: Option<&str>, at: i64) -> Result<Vec<Archived>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT bot, data FROM thread_archive WHERE ended_at = ?1 AND (?2 IS NULL OR bot = ?2) AND {THREAD_KEPT}"
        ))?;
        Ok(st.query_map(params![at, bot], archived)?.collect::<rusqlite::Result<_>>()?)
    }

    /// `bot`'s archived tasks that ended at `since` or later, newest first, `limit` at most.
    pub fn archived_of(&self, bot: &str, since: i64, limit: i64) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT data FROM thread_archive WHERE bot = ?1 AND ended_at >= ?2 ORDER BY ended_at DESC LIMIT ?3",
        )?;
        Ok(st.query_map(params![bot, since, limit], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn archived_task(&self, bot: &str, task: &str) -> Result<Option<String>> {
        archived_task(&self.db.locked(), bot, task)
    }

    /// Restores the archived task in the locked box and returns its thread ID, if any.
    pub(crate) fn restore_archived_task(
        &self,
        bot: &str,
        task: &str,
        box_key: &str,
        restore: impl FnOnce(&Connection, &str) -> Result<(Option<String>, String)>,
    ) -> Result<Option<String>> {
        self.with_immediate(|tx| {
            let Some(data) = archived_task(tx, bot, task)? else { return Ok(None) };
            let (thread, box_data) = restore(tx, &data)?;
            if let Some(thread) = thread.as_deref() {
                unpark(tx, thread)?;
            }
            tx.execute("DELETE FROM thread_archive WHERE bot = ?1 AND task = ?2", [bot, task])?;
            write_kv(tx, box_key, &box_data)?;
            Ok(thread)
        })
    }

    /// Writes `bot`'s archived task `task` anew, only while it is still archived: whether it was.
    pub fn update_archived_task(&self, bot: &str, task: &str, data: &str) -> Result<bool> {
        let c = self.db.locked();
        Ok(c.execute("UPDATE thread_archive SET data = ?3 WHERE bot = ?1 AND task = ?2", [bot, task, data])? > 0)
    }

    /// Takes expired tasks out of the archive after decoding them, keeping threads with unreadable tasks or configs.
    pub(crate) fn drop_archived_before<T, E>(
        &self,
        before: i64,
        decode: impl Fn(&str) -> Result<T, E>,
        keep: impl Fn(&str, &T, &dyn Fn(&str) -> bool) -> bool,
    ) -> Result<ExpiredArchive<T>> {
        let mut c = self.db.locked();
        let mut tx = c.transaction()?;
        let mut result = ExpiredArchive { tasks: Vec::new(), threads: Vec::new(), unreadable_owner: false };
        let mut failed = BTreeSet::new();
        let deferred = take_expired(&mut tx, before, &decode, &keep, &mut failed, &mut result)?;
        if deferred && !result.tasks.is_empty() {
            // A plan can go in the same prune once its last dependent work was successfully removed.
            take_expired(&mut tx, before, &decode, &keep, &mut failed, &mut result)?;
        }
        {
            let mut pending = tx.prepare("SELECT thread FROM expired_thread_deletions ORDER BY thread")?;
            for id in pending.query_map([], |row| row.get::<_, String>(0))? {
                result.threads.push((id?, Ok(())));
            }
        }
        tx.commit()?;
        Ok(result)
    }

    pub(crate) fn finish_expired_thread(&self, id: &str) -> Result<()> {
        self.db.locked().execute("DELETE FROM expired_thread_deletions WHERE thread = ?1", [id])?;
        Ok(())
    }

    /// Takes all of `bot`'s tasks out of the archive.
    pub fn drop_archived_of(&self, bot: &str) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut st = c.prepare("DELETE FROM thread_archive WHERE bot = ?1 RETURNING data")?;
        Ok(st.query_map([bot], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// `bot`'s archived tasks `thread` worked, newest first.
    pub fn archived_by_thread(&self, bot: &str, thread: &str) -> Result<Vec<String>> {
        Ok(Self::archived_by_thread_in(&self.db.locked(), bot, thread)?.0)
    }

    pub(crate) fn archived_by_thread_in(c: &Connection, bot: &str, thread: &str) -> Result<(Vec<String>, bool)> {
        let mut st =
            c.prepare("SELECT data FROM thread_archive WHERE thread = ?1 AND bot = ?2 ORDER BY ended_at DESC")?;
        let mut rows = st.query([thread, bot])?;
        let mut tasks = Vec::new();
        let mut skipped = false;
        while let Some(row) = rows.next()? {
            if let Ok(data) = row.get(0) {
                tasks.push(data);
            } else {
                tracing::warn!(category = "storage", "couldn't read an archived task's settings");
                skipped = true;
            }
        }
        Ok((tasks, skipped))
    }

    /// Moves thread bot `cfg` out of `bots` with its session, its transcript and everything else of it left as it
    /// is. No client ever listed a thread bot, so none hears it go.
    pub fn park_thread(&self, cfg: &BotConfig) -> Result<()> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let bot = cfg.thread_of.as_deref().unwrap_or_default();
        tx.execute(
            "INSERT OR REPLACE INTO parked_threads(id, bot, config, session_id, read_rev)
             SELECT id, ?2, config, session_id, read_rev FROM bots WHERE id = ?1",
            params![cfg.id, bot],
        )?;
        tx.execute("DELETE FROM bots WHERE id = ?1", [&cfg.id])?;
        tx.commit()?;
        Ok(())
    }

    /// Parked thread bot `id`.
    pub fn parked_thread(&self, id: &str) -> Result<Option<BotConfig>> {
        let c = self.db.locked();
        let config: Option<String> =
            c.query_row("SELECT config FROM parked_threads WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        Ok(config.map(|config| serde_json::from_str(&config)).transpose()?)
    }

    /// Reads a thread's parent across live and parked rows in one snapshot.
    pub(crate) fn thread_parent(&self, id: &str) -> Result<Option<String>> {
        let config: Option<String> = self
            .db
            .locked()
            .query_row(
                "SELECT config FROM bots WHERE id = ?1
                 UNION ALL SELECT config FROM parked_threads WHERE id = ?1 LIMIT 1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(config) = config else { return Ok(None) };
        let cfg: BotConfig = serde_json::from_str(&config).map_err(|_| anyhow::anyhow!("unreadable bot config"))?;
        Ok(cfg.thread_of)
    }

    /// Puts parked thread bot `id` back in `bots`, as it was: its agent goes on in the same session.
    pub(crate) fn unpark_thread(&self, id: &str) -> Result<Option<BotConfig>, UnparkError> {
        let mut c = self.db.locked();
        let tx = c.transaction().map_err(|_| UnparkError::Storage)?;
        let cfg = unpark(&tx, id)?;
        tx.commit().map_err(|_| UnparkError::Storage)?;
        Ok(cfg)
    }

    /// The ids of `bot`'s parked thread bots.
    pub fn parked_of(&self, bot: &str) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut st = c.prepare("SELECT id FROM parked_threads WHERE bot = ?1")?;
        Ok(st.query_map([bot], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
tokio::task_local! {
    static UNPARK_FAILURES: [(&'static str, UnparkError, &'static str); 2];
}

#[cfg(test)]
fn unpark_failure(id: &str, error: UnparkError) -> Option<&'static str> {
    UNPARK_FAILURES
        .try_with(|failures| {
            failures.iter().find_map(|&(thread, kind, detail)| (thread == id && kind == error).then_some(detail))
        })
        .ok()
        .flatten()
}

#[cfg(test)]
impl Store {
    pub(crate) fn with_unpark_failures<T>(
        read: &'static str,
        decode: &'static str,
        detail: &'static str,
        run: impl FnOnce() -> T,
    ) -> T {
        UNPARK_FAILURES.sync_scope([(read, UnparkError::Storage, detail), (decode, UnparkError::Decode, detail)], run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread(id: &str) -> BotConfig {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": "T", "backend": "claude", "cwd": "/tmp", "threadOf": "b1",
        }))
        .expect("a thread")
    }

    #[test]
    fn an_archived_task_pages_by_when_it_ended_and_comes_back_once() {
        let s = Store::open(std::path::Path::new(":memory:")).expect("store");
        let rows = |ids: &[(&str, i64)]| {
            ids.iter().map(|(id, at)| ((*id).to_owned(), None, *at, format!("\"{id}\""))).collect::<Vec<_>>()
        };
        s.archive_tasks("b1", &rows(&[("t1", 10), ("t2", 20), ("t3", 30)])).expect("kept");
        let page: Vec<String> =
            s.archived_before(Some("b1"), 30, 1).expect("page").into_iter().map(|a| a.data).collect();
        assert_eq!(page, ["\"t2\""], "newest before the cursor first");
        assert_eq!(s.archived_of("b1", 20, 10).expect("recent"), ["\"t3\"", "\"t2\""]);
        assert_eq!(s.archived_task("b1", "t2").expect("read").as_deref(), Some("\"t2\""));
        s.restore_archived_task("b1", "t2", "work.b1", |_, data| Ok((None, data.to_owned()))).expect("restored");
        assert_eq!(s.archived_task("b1", "t2").expect("gone"), None);
        assert_eq!(s.kv_read("work.b1").expect("box read").as_deref(), Some("\"t2\""));
        let dropped = s
            .drop_archived_before(20, |data| serde_json::from_str::<String>(data), |_, _, _| false)
            .expect("dropped")
            .tasks;
        assert_eq!(dropped, ["t1"]);
        assert_eq!(s.drop_archived_of("b1").expect("all"), ["\"t3\""]);
    }

    #[test]
    fn an_unreadable_archived_thread_keeps_its_session_without_blocking_other_expiry() {
        for (unreadable_ended_at, unreadable_column, json_field) in
            [(30, "x'ff'", "thread"), (20, "CAST(x'ff' AS TEXT)", "task"), (10, "x'ff'", "thread")]
        {
            let s = Store::open(std::path::Path::new(":memory:")).expect("store");
            let shared = thread("thread-shared");
            let unrelated = thread("thread-expired");
            for cfg in [&shared, &unrelated] {
                s.save_bot(cfg).expect("saved");
                s.set_session(&cfg.id, Some("s1")).expect("session");
                s.park_thread(cfg).expect("parked");
            }
            let bad_data = serde_json::json!({(json_field): shared.id}).to_string();
            s.archive_tasks(
                "b1",
                &[
                    ("bad".to_owned(), None, unreadable_ended_at, bad_data.clone()),
                    ("shared".to_owned(), Some(shared.id.clone()), 10, "\"shared\"".to_owned()),
                    ("good".to_owned(), Some(unrelated.id.clone()), 10, "\"good\"".to_owned()),
                ],
            )
            .expect("archived");
            s.db.locked()
                .execute(
                    &format!(
                        "UPDATE thread_archive SET thread = {unreadable_column} WHERE bot = 'b1' AND task = 'bad'"
                    ),
                    [],
                )
                .expect("unreadable thread ID");

            let expired = s
                .drop_archived_before(20, |data| serde_json::from_str::<serde_json::Value>(data), |_, _, _| false)
                .expect("expired valid rows");
            assert_eq!(expired.tasks, [serde_json::json!("good")], "unreadable task ended at {unreadable_ended_at}");
            let [(id, result)] = expired.threads.as_slice() else { panic!("expected one expired thread") };
            assert_eq!(id, &unrelated.id);
            assert!(result.is_ok(), "{result:?}");
            assert_eq!(s.archived_task("b1", "bad").expect("read"), Some(bad_data));
            assert_eq!(s.archived_task("b1", "shared").expect("read").as_deref(), Some("\"shared\""));
            assert_eq!(s.archived_task("b1", "good").expect("read"), None);
            assert!(s.unpark_thread(&shared.id).expect("restore parked thread").is_some());
            assert_eq!(s.bot(&shared.id).expect("read").unwrap().session_id.as_deref(), Some("s1"));
        }
    }

    #[test]
    fn an_unreadable_archive_owner_leaves_other_threads_free_to_expire() {
        let s = Store::open(std::path::Path::new(":memory:")).expect("store");
        let kept = thread("thread-kept");
        let expired = thread("thread-expired");
        for cfg in [&kept, &expired] {
            s.save_bot(cfg).expect("saved");
            s.set_session(&cfg.id, Some(&cfg.id)).expect("session");
            s.park_thread(cfg).expect("parked");
        }
        s.archive_tasks(
            "b1",
            &[
                ("bad".into(), Some(kept.id.clone()), 5, "\"bad\"".into()),
                ("shared".into(), Some(kept.id.clone()), 10, "\"shared\"".into()),
                ("good".into(), Some(expired.id.clone()), 10, "\"good\"".into()),
            ],
        )
        .expect("archived");
        s.db.locked()
            .execute("UPDATE thread_archive SET bot = x'ff' WHERE task = 'bad'", [])
            .expect("unreadable owner");

        let result = s
            .drop_archived_before(20, |data| serde_json::from_str::<String>(data), |_, _, _| false)
            .expect("expire readable rows");
        assert!(result.unreadable_owner);
        assert_eq!(result.tasks, ["good"]);
        let [(id, deletion)] = result.threads.as_slice() else { panic!("expected one expired thread") };
        assert_eq!(id, &expired.id);
        assert!(deletion.is_ok(), "{deletion:?}");
        assert_eq!(s.archived_task("b1", "good").expect("read"), None);
        assert!(s.archived_task("b1", "shared").expect("read").is_some());
        let damaged: i64 =
            s.db.locked()
                .query_row("SELECT count(*) FROM thread_archive WHERE task = 'bad'", [], |row| row.get(0))
                .expect("kept damaged row");
        assert_eq!(damaged, 1);
        assert!(s.unpark_thread(&kept.id).expect("unpark").is_some());
        assert_eq!(s.bot(&kept.id).expect("read").expect("kept bot").session_id.as_deref(), Some(kept.id.as_str()));
    }

    #[test]
    fn a_parked_thread_leaves_the_bots_and_comes_back_as_it_was() {
        let s = Store::open(std::path::Path::new(":memory:")).expect("store");
        let cfg = thread(&format!("{}x", crate::store::THREAD_PREFIX));
        s.save_bot(&cfg).expect("saved");
        s.set_session(&cfg.id, Some("s1")).expect("a session");
        s.park_thread(&cfg).expect("parked");
        assert!(s.bot(&cfg.id).expect("read").is_none());
        assert_eq!(s.thread_bots().expect("threads").len(), 0);
        assert_eq!(s.parked_of("b1").expect("parked"), std::slice::from_ref(&cfg.id));
        assert_eq!(s.parked_thread(&cfg.id).expect("read").map(|c| c.id), Some(cfg.id.clone()));
        assert_eq!(s.unpark_thread(&cfg.id).expect("back").map(|c| c.cwd), Some("/tmp".to_owned()));
        let row = s.bot(&cfg.id).expect("read").expect("back");
        assert_eq!((row.deleted, row.session_id.as_deref()), (false, Some("s1")), "it goes on in its session");
        assert_eq!(s.parked_of("b1").expect("none"), Vec::<String>::new());
    }

    #[test]
    fn an_unpark_read_or_decode_failure_rolls_back_and_the_session_can_be_restored() {
        let s = Store::open(std::path::Path::new(":memory:")).expect("store");
        let cases = [("thread-read", UnparkError::Storage), ("thread-decode", UnparkError::Decode)];
        let parked = |id| {
            s.db.locked()
                .query_row("SELECT bot, config, session_id, read_rev FROM parked_threads WHERE id = ?1", [id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?))
                })
                .expect("the original parked row")
        };
        for (id, _) in cases {
            let cfg = thread(id);
            s.save_bot(&cfg).expect("saved");
            s.set_session(id, Some("sample-session")).expect("a session");
            s.mark_read(id).expect("read revision");
            s.park_thread(&cfg).expect("parked");
        }
        let originals = cases.map(|(id, _)| parked(id));
        let rev = s.current_rev();
        Store::with_unpark_failures("thread-read", "thread-decode", "synthetic archive diagnostic", || {
            for ((id, category), original) in cases.iter().zip(&originals) {
                let error = s.unpark_thread(id).expect_err("injected failure");
                assert_eq!(error, *category);
                assert_eq!(error.to_string(), format!("couldn't restore a parked thread ({})", category.category()));
                assert_eq!(&parked(id), original);
                assert!(s.bot(id).expect("read").is_none());
            }
            assert_eq!(s.current_rev(), rev);
        });
        for ((id, _), (_, config, session, read_rev)) in cases.into_iter().zip(originals) {
            let restored = s.unpark_thread(id).expect("retry").expect("the parked thread");
            assert_eq!(serde_json::to_string(&restored).expect("config"), config);
            let row = s.bot(id).expect("read").expect("restored thread bot");
            assert_eq!((row.session_id.as_deref(), row.read_rev), (Some(session.as_str()), read_rev));
        }
    }
}

//! State a new host restores, written as it changes (docs/plans/host-handoff-state.md#the-mechanism): one row per kind
//! and key, with the version of the shape it was written in. A row is read through its kind's upgrade chain; one that
//! won't read is an error the caller reports (`handoff_restore_failed`), never taken as absent.

use super::Store;
use crate::LockExt;
use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// The table, made with the others (`Store::open`).
pub(super) const TABLES: &str = "CREATE TABLE IF NOT EXISTS durable(
        kind TEXT NOT NULL, key TEXT NOT NULL, version INTEGER NOT NULL, value TEXT NOT NULL,
        PRIMARY KEY(kind, key)) WITHOUT ROWID;";

/// A piece of handoff state.
pub(crate) trait Durable: Serialize + DeserializeOwned {
    /// The kind's name, the first half of its rows' key.
    const KIND: &'static str;
    /// Bumped on every change to the stored shape.
    const VERSION: u32;
    /// Upgrades a value stored at version `from` to `from + 1`: one arm per past version, kept while a released host
    /// can still have written it.
    fn upgrade(from: u32, value: Value) -> Result<Value>;
}

/// A row that didn't read: what [`Store::get`] says instead of a value.
#[derive(Debug)]
pub(crate) struct Unreadable {
    pub kind: &'static str,
    pub version: Option<u32>,
    pub reason: Reason,
}

/// Why a row didn't read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reason {
    /// Written by a newer host than this one: left in place, unread.
    Newer,
    /// An upgrade step refused it.
    Upgrade,
    /// It doesn't decode as the kind.
    Decode,
    /// The database couldn't read it.
    Database,
}

impl Reason {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Newer => "newer",
            Self::Upgrade => "upgrade",
            Self::Decode => "decode",
            Self::Database => "database",
        }
    }
}

/// A row to write, or to delete (`value` none), inside another write's transaction ([`Store::update_entries_kv`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Put {
    kind: &'static str,
    key: String,
    version: u32,
    value: Option<String>,
}

impl Put {
    /// `value` under `key` of `D`'s kind; none deletes the row.
    pub(crate) fn of<D: Durable>(key: &str, value: Option<&D>) -> Result<Self> {
        let value = value.map(serde_json::to_string).transpose()?;
        Ok(Self { kind: D::KIND, key: key.to_owned(), version: D::VERSION, value })
    }

    pub(super) fn apply(&self, tx: &Transaction<'_>) -> Result<()> {
        match &self.value {
            Some(value) => tx.execute(
                "INSERT INTO durable(kind, key, version, value) VALUES(?1, ?2, ?3, ?4)
                 ON CONFLICT(kind, key) DO UPDATE SET version = ?3, value = ?4",
                params![self.kind, self.key, self.version, value],
            )?,
            None => tx.execute("DELETE FROM durable WHERE kind = ?1 AND key = ?2", params![self.kind, self.key])?,
        };
        Ok(())
    }
}

impl Store {
    /// `key`'s row of `D`'s kind, upgraded to this host's version; none when there is none.
    pub(crate) fn get<D: Durable>(&self, key: &str) -> Result<Option<D>, Unreadable> {
        let failed = |version, reason| Unreadable { kind: D::KIND, version, reason };
        let row = self
            .db
            .locked()
            .query_row("SELECT version, value FROM durable WHERE kind = ?1 AND key = ?2", params![D::KIND, key], |r| {
                Ok((r.get::<_, u32>(0)?, r.get::<_, String>(1)?))
            })
            .optional()
            .map_err(|_| failed(None, Reason::Database))?;
        let Some((version, text)) = row else { return Ok(None) };
        read::<D>(version, &text).map(Some).map_err(|reason| failed(Some(version), reason))
    }

    /// Whether `key` has a row of `D`'s kind this host takes: one of its version or older, read or not; a newer host's
    /// row stays for that host and counts as none here.
    pub(crate) fn has<D: Durable>(&self, key: &str) -> bool {
        let found = self
            .db
            .locked()
            .query_row(
                "SELECT 1 FROM durable WHERE kind = ?1 AND key = ?2 AND version <= ?3",
                params![D::KIND, key, D::VERSION],
                |_| Ok(()),
            )
            .optional();
        super::logged("durable has", found).flatten().is_some()
    }

    /// The keys of every row of `D`'s kind.
    pub(crate) fn keys<D: Durable>(&self) -> Vec<String> {
        let c = self.db.locked();
        let rows = c
            .prepare("SELECT key FROM durable WHERE kind = ?1")
            .and_then(|mut st| st.query_map([D::KIND], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>());
        super::logged("durable keys", rows).unwrap_or_default()
    }

    /// Saves `value` under `key` (none: deletes the row).
    pub(crate) fn put<D: Durable>(&self, key: &str, value: Option<&D>) -> Result<()> {
        let put = Put::of(key, value)?;
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        put.apply(&tx)?;
        tx.commit()?;
        Ok(())
    }
}

/// A row stored at `version`, read as `D`.
fn read<D: Durable>(version: u32, text: &str) -> Result<D, Reason> {
    if version > D::VERSION {
        return Err(Reason::Newer);
    }
    let mut value: Value = serde_json::from_str(text).map_err(|_| Reason::Decode)?;
    for from in version..D::VERSION {
        value = D::upgrade(from, value).map_err(|_| Reason::Upgrade)?;
    }
    serde_json::from_value(value).map_err(|_| Reason::Decode)
}

impl Store {
    /// The schema an older host left the database in, which [`Self::take_over`] has yet to bring up.
    pub(crate) fn older(&self) -> Result<Option<i64>> {
        let version = super::schema::version(&self.db.locked())?;
        Ok((version < super::schema::SCHEMA).then_some(version))
    }

    /// Takes over what an older host left: the database in its shape ([`super::schema::bring_up`]), its kv records
    /// ([`import_kv`]) and its pages of two sides (`schema::into_rounds`). The serving host runs it as it starts, never
    /// [`Store::open`]: `codync-host install` of a new version opens the database while the older host still serves, and
    /// that host goes on reading and writing it as it knows it until it stops.
    ///
    /// A large database takes a while: whoever waits for this host is told ([`Self::older`], `api::Startup::upgrading`).
    /// A host stopped on the way leaves whole steps behind, which the older one reads and the next one goes on from.
    pub(crate) fn take_over(&self) -> Result<()> {
        super::schema::bring_up(&self.db.locked())?;
        let moved = self.with_immediate(|tx| {
            import_kv(tx)?;
            super::schema::rounds(tx)
        })?;
        crate::workflows::definitions::cleanup(self);
        for page in moved {
            if let Err(error) = std::fs::remove_dir_all(crate::chat::uploads::data_root(&page))
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(page, error = format!("{error:#}"), "couldn't remove the files another page has now");
            }
        }
        Ok(())
    }
}

/// Rows of an older host's kv records become version 0 rows of their kind, which the kind's upgrade arm reads; the kv
/// rows go. Cheap when there are none (a range over the kv key), so it runs at every start.
fn import_kv(c: &rusqlite::Connection) -> Result<()> {
    // `json_quote` keeps a record that is a bare string (the turn mark) as one JSON value.
    for (prefix, kind) in [("agent.kept.", "actor"), ("turn.inflight.", "turn")] {
        let end = format!("{}/", prefix.trim_end_matches('.'));
        c.execute(
            "INSERT OR REPLACE INTO durable(kind, key, version, value)
             SELECT ?3, substr(k, length(?1) + 1), 0, CASE WHEN ?3 = 'turn' THEN json_quote(v) ELSE v END
             FROM kv WHERE k >= ?1 AND k < ?2 AND v <> ''",
            params![prefix, end, kind],
        )?;
        c.execute("DELETE FROM kv WHERE k >= ?1 AND k < ?2", params![prefix, end])?;
    }
    Ok(())
}

/// The upgrade of a kind that has had one version only.
pub(crate) fn no_upgrade(kind: &str, from: u32) -> Result<Value> {
    bail!("no upgrade for {kind} from version {from}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::path::Path;

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct Pair {
        a: u32,
        b: String,
    }

    impl Durable for Pair {
        const KIND: &'static str = "pair";
        const VERSION: u32 = 2;
        fn upgrade(from: u32, value: Value) -> Result<Value> {
            match from {
                // Version 0 was a bare number; version 1 lacked `b`.
                0 => Ok(serde_json::json!({ "a": value })),
                1 => {
                    let mut value = value;
                    value["b"] = "added".into();
                    Ok(value)
                }
                _ => no_upgrade(Self::KIND, from),
            }
        }
    }

    fn store() -> Store {
        Store::open(Path::new(":memory:")).expect("a store")
    }

    fn raw(store: &Store, version: u32, value: &str) {
        store
            .db
            .locked()
            .execute("INSERT OR REPLACE INTO durable VALUES('pair', 'k', ?1, ?2)", params![version, value])
            .expect("a row");
    }

    #[test]
    fn a_row_reads_back_and_goes() {
        let s = store();
        assert!(s.get::<Pair>("k").expect("reads").is_none());
        s.put("k", Some(&Pair { a: 1, b: "x".into() })).expect("saved");
        assert_eq!(s.get::<Pair>("k").expect("reads"), Some(Pair { a: 1, b: "x".into() }));
        assert!(s.has::<Pair>("k"));
        assert_eq!(s.keys::<Pair>(), ["k"]);
        s.put::<Pair>("k", None).expect("deleted");
        assert!(!s.has::<Pair>("k"));
    }

    #[test]
    fn an_older_row_is_upgraded_step_by_step() {
        let s = store();
        raw(&s, 0, "7");
        assert_eq!(s.get::<Pair>("k").expect("reads"), Some(Pair { a: 7, b: "added".into() }));
    }

    #[test]
    fn a_row_that_wont_read_is_an_error_never_absent() {
        let s = store();
        let reason = |s: &Store| s.get::<Pair>("k").expect_err("doesn't read").reason;
        raw(&s, 3, "{}");
        assert_eq!(reason(&s), Reason::Newer);
        assert!(!s.has::<Pair>("k"), "a newer host's row isn't this host's to take");
        assert_eq!(s.keys::<Pair>(), ["k"], "and stays for that host");
        raw(&s, 2, "{\"a\": \"seven\"}");
        assert_eq!(reason(&s), Reason::Decode);
        raw(&s, 2, "not json");
        assert_eq!(reason(&s), Reason::Decode);
    }

    /// `codync-host install` of a new version opens the database while the older host still serves: that host's
    /// running turn keeps its mark until the new host itself starts.
    #[test]
    fn opening_the_database_leaves_a_serving_older_hosts_records_alone() {
        let dir = std::env::temp_dir().join(format!("codync-durable-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let db = dir.join("t.db");
        Store::open(&db).expect("a store").kv_set("turn.inflight.b", "42").expect("a kv row");
        let s = Store::open(&db).expect("opened again");
        assert_eq!(s.kv_get("turn.inflight.b").as_deref(), Some("42"));
        s.take_over().expect("imported as the new host starts");
        assert_eq!(s.kv_get("turn.inflight.b"), None);
        assert_eq!(
            s.db.locked().query_row("SELECT value FROM durable", [], |r| r.get::<_, String>(0)).ok(),
            Some("\"42\"".to_owned())
        );
    }

    #[test]
    fn an_older_hosts_kv_records_become_rows_once() {
        let s = store();
        for (k, v) in [
            ("agent.kept.b", "{\"socket\": \"/s\"}"),
            ("turn.inflight.b", "42 row ask"),
            ("turn.inflight.over", ""),
            ("agent.keptx", "other"),
        ] {
            s.kv_set(k, v).expect("a kv row");
        }
        s.take_over().expect("imported");
        let rows: Vec<(String, String, u32, String)> =
            s.db.locked()
                .prepare("SELECT kind, key, version, value FROM durable ORDER BY kind")
                .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect())
                .expect("rows");
        let want = [
            ("actor".to_owned(), "b".to_owned(), 0, "{\"socket\": \"/s\"}".to_owned()),
            ("turn".to_owned(), "b".to_owned(), 0, "\"42 row ask\"".to_owned()),
        ];
        assert_eq!(rows, want);
        assert_eq!(s.kv_prefix("agent.kept."), Vec::<String>::new());
        assert_eq!(s.kv_prefix("turn.inflight."), Vec::<String>::new(), "an ended turn's empty mark goes too");
        assert_eq!(s.kv_get("agent.keptx").as_deref(), Some("other"));
    }
}

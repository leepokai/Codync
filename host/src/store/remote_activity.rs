//! What bots of other computers did on this one through their grants (`remote_work`): one row per call, kept 30 days,
//! shown to this computer's user from the grant (`remoteActivity`). Never sent anywhere.

use super::Store;
use crate::LockExt;
use anyhow::Result;
use rusqlite::params;
use serde::Serialize;

/// The table, made with the others (`Store::open`).
pub(super) const TABLES: &str = "CREATE TABLE IF NOT EXISTS remote_activity(
        at INTEGER NOT NULL, network TEXT NOT NULL, computer_id TEXT NOT NULL, computer TEXT NOT NULL,
        bot TEXT NOT NULL, op TEXT NOT NULL, target TEXT NOT NULL, outcome TEXT NOT NULL);
     CREATE INDEX IF NOT EXISTS remote_activity_at ON remote_activity(at);";

/// How long a row is kept.
const KEEP_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// The longest `target` (a path or a command) kept.
const MAX_TARGET: usize = 500;

/// One call another computer's bot made here.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteActivity {
    pub at: i64,
    pub network: String,
    pub computer_id: String,
    pub computer: String,
    pub bot: String,
    pub op: String,
    /// The path, the command or the folder it worked on; empty when it named none.
    pub target: String,
    /// `ok`, `failed` or `refused`.
    pub outcome: String,
}

impl Store {
    /// Keeps `row`, and lets rows older than 30 days go.
    pub fn add_remote_activity(&self, row: &RemoteActivity) -> Result<()> {
        let target: String = row.target.chars().take(MAX_TARGET).collect();
        let c = self.db.locked();
        c.execute("DELETE FROM remote_activity WHERE at < ?1", [row.at - KEEP_MS])?;
        c.execute(
            "INSERT INTO remote_activity(at, network, computer_id, computer, bot, op, target, outcome)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![row.at, row.network, row.computer_id, row.computer, row.bot, row.op, target, row.outcome],
        )?;
        Ok(())
    }

    /// The newest `limit` rows, of one computer's bot when `of` names them (`(computer_id, bot)`).
    pub fn remote_activity(&self, of: Option<(&str, &str)>, limit: u32) -> Result<Vec<RemoteActivity>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT at, network, computer_id, computer, bot, op, target, outcome FROM remote_activity
             WHERE ?1 IS NULL OR (computer_id = ?1 AND bot = ?2) ORDER BY at DESC, rowid DESC LIMIT ?3",
        )?;
        let (computer, bot) = of.map_or((None, None), |(c, b)| (Some(c), Some(b)));
        let rows = st.query_map(params![computer, bot, limit], |r| {
            Ok(RemoteActivity {
                at: r.get(0)?,
                network: r.get(1)?,
                computer_id: r.get(2)?,
                computer: r.get(3)?,
                bot: r.get(4)?,
                op: r.get(5)?,
                target: r.get(6)?,
                outcome: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(at: i64, bot: &str) -> RemoteActivity {
        RemoteActivity {
            at,
            network: "n".into(),
            computer_id: "k".into(),
            computer: "laptop".into(),
            bot: bot.into(),
            op: "read".into(),
            target: "/srv/app/x".into(),
            outcome: "ok".into(),
        }
    }

    #[test]
    fn activity_reads_newest_first_per_bot_and_old_rows_go() {
        let s = Store::open(std::path::Path::new(":memory:")).expect("store");
        s.add_remote_activity(&row(1, "lead")).expect("kept");
        s.add_remote_activity(&row(5, "coder")).expect("kept");
        s.add_remote_activity(&row(9, "lead")).expect("kept");
        let lead: Vec<i64> = s.remote_activity(Some(("k", "lead")), 10).expect("read").iter().map(|r| r.at).collect();
        assert_eq!(lead, [9, 1]);
        assert_eq!(s.remote_activity(None, 2).expect("read").len(), 2);
        s.add_remote_activity(&row(KEEP_MS + 6, "lead")).expect("kept");
        let left: Vec<i64> = s.remote_activity(None, 10).expect("read").iter().map(|r| r.at).collect();
        assert_eq!(left, [KEEP_MS + 6, 9], "rows older than 30 days go");
    }
}

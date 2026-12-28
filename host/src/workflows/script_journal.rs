//! Journal only what the step row does not know: the exact call and the order
//! its result became available. The result stays in the step's transaction.
use super::script_child::{WorkerCall, WorkerFresh};
use crate::store::Store;
use anyhow::Result;
use rusqlite::{Transaction, params};
use sha2::{Digest, Sha256};

pub(crate) const TABLES: &str = "
CREATE TABLE IF NOT EXISTS workflow_script_calls(step_id TEXT PRIMARY KEY, digest BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS workflow_script_settled(seq INTEGER PRIMARY KEY, step_id TEXT NOT NULL UNIQUE);
CREATE TRIGGER IF NOT EXISTS workflow_script_settle AFTER UPDATE OF status ON workflow_steps
WHEN NEW.status IN ('done','failed','stopped','skipped') AND OLD.status IN ('running','approval')
 AND EXISTS(SELECT 1 FROM workflow_script_calls WHERE step_id=NEW.id)
BEGIN
 INSERT OR IGNORE INTO workflow_script_settled(step_id) VALUES(NEW.id);
END;
CREATE TRIGGER IF NOT EXISTS workflow_script_cleanup AFTER DELETE ON workflow_steps
BEGIN
 DELETE FROM workflow_script_settled WHERE step_id=OLD.id;
 DELETE FROM workflow_script_calls WHERE step_id=OLD.id;
END;";

pub(super) fn digest(fresh: &WorkerFresh) -> Result<Vec<u8>> {
    Ok(Sha256::digest(serde_json::to_vec(fresh)?).to_vec())
}

pub(super) fn record(tx: &Transaction<'_>, step: &str, fresh: &WorkerFresh, status: &str) -> Result<()> {
    tx.execute("INSERT INTO workflow_script_calls VALUES(?1,?2)", params![step, digest(fresh)?])?;
    if !matches!(status, "running" | "approval") {
        tx.execute("INSERT INTO workflow_script_settled(step_id) VALUES(?1)", [step])?;
    }
    Ok(())
}

pub(super) struct Recorded {
    pub superseded: bool,
    pub call: WorkerCall,
    pub output: bool,
    pub digest: Option<Vec<u8>>,
}

pub(super) fn history(store: &Store, run: &str) -> Result<Vec<Recorded>> {
    store.with_immediate(|tx| {
        // Before journaling, a run only had step times. Preserve its stable order.
        let mut query = tx.prepare(
            "SELECT s.node_id,s.status,s.output,s.error,s.schema_json,c.digest,s.kind
            FROM workflow_steps s LEFT JOIN workflow_script_calls c ON c.step_id=s.id
            LEFT JOIN workflow_script_settled e ON e.step_id=s.id WHERE s.run_id=?1
            ORDER BY e.seq,s.ended_at,s.rowid",
        )?;
        let mut rows = query.query([run])?;
        let mut history = Vec::new();
        while let Some(row) = rows.next()? {
            let node: String = row.get(0)?;
            // A hidden attempt identifies a retry gap. Never reuse its result.
            let (node, superseded) = node.split_once('#').map_or((node.as_str(), false), |(node, _)| (node, true));
            let Some(index) = node.strip_prefix("call-").and_then(|n| n.parse().ok()) else { continue };
            history.push(Recorded {
                superseded,
                call: WorkerCall {
                    index,
                    status: row.get(1)?,
                    output: row.get(2)?,
                    error: row.get(3)?,
                    schema: row.get(4)?,
                },
                digest: row.get(5)?,
                output: row.get::<_, String>(6)? == "output",
            });
        }
        Ok(history)
    })
}

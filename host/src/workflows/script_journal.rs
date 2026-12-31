//! Journal only what the step row does not know: the exact call and the order
//! its result became available. The result stays in the step's transaction.
use super::script_child::{WorkerCall, WorkerFresh};
use crate::LockExt;
use crate::store::Store;
use anyhow::Result;
use rusqlite::{Transaction, params};
use sha2::{Digest, Sha256};

pub(crate) const TABLES: &str = "
CREATE TABLE IF NOT EXISTS workflow_worktrees(step_id TEXT PRIMARY KEY,run_id TEXT NOT NULL,tree TEXT,settled INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS workflow_tree_run ON workflow_worktrees(run_id);
CREATE TRIGGER IF NOT EXISTS workflow_tree_cleanup AFTER DELETE ON workflow_steps
BEGIN DELETE FROM workflow_worktrees WHERE step_id=OLD.id AND (tree IS NULL OR settled=1); END;
CREATE TABLE IF NOT EXISTS workflow_budgets(run_id TEXT PRIMARY KEY,tokens INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS workflow_usage(step_id TEXT PRIMARY KEY,tokens INTEGER NOT NULL,incomplete INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS workflow_usage_baselines(
    step_id TEXT NOT NULL REFERENCES workflow_usage(step_id) ON DELETE CASCADE,
    session TEXT NOT NULL, tokens INTEGER NOT NULL, PRIMARY KEY(step_id,session));
CREATE TRIGGER IF NOT EXISTS workflow_budget_cleanup AFTER DELETE ON workflow_runs
BEGIN DELETE FROM workflow_budgets WHERE run_id=OLD.id; END;
CREATE TRIGGER IF NOT EXISTS workflow_usage_cleanup AFTER DELETE ON workflow_steps
BEGIN DELETE FROM workflow_usage WHERE step_id=OLD.id; END;
CREATE TABLE IF NOT EXISTS workflow_returns(run_id TEXT PRIMARY KEY, home TEXT NOT NULL, title TEXT NOT NULL);
CREATE TRIGGER IF NOT EXISTS workflow_return_cleanup AFTER DELETE ON workflow_runs
BEGIN DELETE FROM workflow_returns WHERE run_id=OLD.id; END;
CREATE TABLE IF NOT EXISTS workflow_run_workers(run_id TEXT PRIMARY KEY,plan TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS workflow_workers(step_id TEXT PRIMARY KEY,request TEXT NOT NULL);
CREATE TRIGGER IF NOT EXISTS workflow_transcript_live BEFORE INSERT ON entries
WHEN NEW.bot_id GLOB 'thread-workflow-log-*' AND NOT EXISTS
 (SELECT 1 FROM workflow_steps WHERE id=substr(NEW.bot_id,length('thread-workflow-log-')+1))
BEGIN SELECT RAISE(IGNORE); END;
CREATE TRIGGER IF NOT EXISTS workflow_transcript_cleanup AFTER DELETE ON workflow_steps
BEGIN DELETE FROM entries WHERE bot_id='thread-workflow-log-' || OLD.id; END;
CREATE TRIGGER IF NOT EXISTS workflow_worker_cleanup AFTER DELETE ON workflow_steps
BEGIN DELETE FROM workflow_workers WHERE step_id=OLD.id; END;
CREATE TRIGGER IF NOT EXISTS workflow_worker_plan_cleanup AFTER DELETE ON workflow_runs
BEGIN DELETE FROM workflow_run_workers WHERE run_id=OLD.id; END;
CREATE TABLE IF NOT EXISTS workflow_timers(
 id TEXT PRIMARY KEY,run_id TEXT NOT NULL REFERENCES workflow_runs(id) ON DELETE CASCADE,
 call INTEGER NOT NULL,due INTEGER NOT NULL,status TEXT NOT NULL,UNIQUE(run_id,call));
CREATE INDEX IF NOT EXISTS workflow_timer_due ON workflow_timers(due) WHERE status='running';
CREATE TRIGGER IF NOT EXISTS workflow_timer_settled AFTER UPDATE OF status ON workflow_timers
WHEN OLD.status='running' AND NEW.status IN ('done','skipped')
BEGIN INSERT INTO workflow_script_settled(step_id) VALUES(NEW.id); END;
CREATE TRIGGER IF NOT EXISTS workflow_timer_cleanup AFTER DELETE ON workflow_timers
BEGIN
 DELETE FROM workflow_script_settled WHERE step_id=OLD.id;
 DELETE FROM workflow_script_calls WHERE step_id=OLD.id;
END;
CREATE TABLE IF NOT EXISTS workflow_json_args(run_id TEXT PRIMARY KEY);
CREATE TRIGGER IF NOT EXISTS workflow_run_cleanup AFTER DELETE ON workflow_runs
BEGIN
 DELETE FROM workflow_json_args WHERE run_id=OLD.id;
 DELETE FROM workflow_timers WHERE run_id=OLD.id;
END;
CREATE TABLE IF NOT EXISTS workflow_optional_calls(step_id TEXT PRIMARY KEY);
CREATE TRIGGER IF NOT EXISTS workflow_optional_cleanup AFTER DELETE ON workflow_steps
BEGIN DELETE FROM workflow_optional_calls WHERE step_id=OLD.id; END;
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
    if fresh.optional {
        tx.execute("INSERT INTO workflow_optional_calls(step_id) VALUES(?1)", [step])?;
    }
    if !matches!(status, "running" | "approval") {
        tx.execute("INSERT INTO workflow_script_settled(step_id) VALUES(?1)", [step])?;
    }
    Ok(())
}

pub(super) struct Recorded {
    pub id: String,
    pub superseded: bool,
    pub call: WorkerCall,
    pub output: bool,
    pub digest: Option<Vec<u8>>,
}

pub(super) fn history(store: &Store, run: &str) -> Result<Vec<Recorded>> {
    store.with_immediate(|tx| {
        // Before journaling, a run only had step times. Preserve its stable order.
        let mut query = tx.prepare(
            "SELECT s.node_id,s.status,s.output,s.error,s.schema_json,c.digest,s.kind,COALESCE(u.tokens,0),s.id
            FROM (
              SELECT id,node_id,status,output,error,schema_json,kind,ended_at,rowid AS position FROM workflow_steps WHERE run_id=?1
              UNION ALL
              SELECT id,'call-'||call,status,NULL,NULL,NULL,'timer',NULL,rowid FROM workflow_timers WHERE run_id=?1
            ) s LEFT JOIN workflow_script_calls c ON c.step_id=s.id
            LEFT JOIN workflow_usage u ON u.step_id=s.id LEFT JOIN workflow_script_settled e ON e.step_id=s.id
            ORDER BY e.seq,s.ended_at,s.position",
        )?;
        let mut rows = query.query([run])?;
        let mut history = Vec::new();
        while let Some(row) = rows.next()? {
            let node: String = row.get(0)?;
            // A hidden attempt identifies a retry gap. Never reuse its result.
            let (node, superseded) = node.split_once('#').map_or((node.as_str(), false), |(node, _)| (node, true));
            let Some(index) = node.strip_prefix("call-").and_then(|n| n.parse().ok()) else { continue };
            history.push(Recorded {
                id: row.get(8)?,
                superseded,
                call: WorkerCall {
                    index,
                    status: row.get(1)?,
                    output: row.get(2)?,
                    error: row.get(3)?,
                    schema: row.get(4)?, tokens: row.get(7)?,
                },
                digest: row.get(5)?,
                output: row.get::<_, String>(6)? == "output",
            });
        }
        Ok(history)
    })
}

/// Use the original creation time even after a restart. Settle due timers in deadline order.
pub(super) fn wake_runs(hub: &crate::hub::Hub) -> Result<()> {
    let now = crate::store::now_ms();
    let mut runs = {
        let _gate = hub.workflows.enter();
        hub.store.with_immediate(|tx| {
            let mut due = tx.prepare(
                "SELECT t.id,t.run_id FROM workflow_timers t
                JOIN workflow_runs r ON r.id=t.run_id
                WHERE t.status='running' AND r.status IN ('running','approval') AND t.due<=?1
                ORDER BY t.due,t.rowid",
            )?;
            let rows = due
                .query_map([now], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut runs = std::collections::BTreeSet::new();
            for (step, run) in rows {
                tx.execute("UPDATE workflow_timers SET status='done' WHERE id=?1", [step])?;
                runs.insert(run);
            }
            Ok(runs)
        })?
    };
    runs.extend(std::mem::take(&mut *hub.workflows.dispatch_failures.locked()));
    for run in runs {
        if let Err(error) = super::script_run::replay(hub, &run) {
            tracing::warn!(error = format!("{error:#}"), "workflow replay");
        }
    }
    Ok(())
}

//! Runs only at serving takeover, before a schedule, webhook or retry can start.
use super::{definitions, script};
use anyhow::Result;
use rusqlite::{Transaction, params};

pub(crate) fn migrate_scripts(tx: &Transaction<'_>, first: bool) -> Result<()> {
    super::worker::migrate_bindings(tx)?;
    if first {
        let now = crate::store::now_ms();
        tx.execute("UPDATE workflow_steps SET status='failed',error='Workflow interrupted by upgrade',ended_at=?1,updated_at=?1 WHERE status IN ('running','approval')",[now])?;
        tx.execute("UPDATE workflow_runs SET status='failed',error='Workflow interrupted by upgrade',ended_at=?1,updated_at=?1 WHERE status IN ('running','approval','stopping')",[now])?;
        snapshots(tx, "workflow_versions")?;
        snapshots(tx, "workflow_runs")?;
        tx.execute("INSERT OR IGNORE INTO workflow_upgrades(workflow_id) SELECT id FROM workflows", [])?;
    }
    let mut query = tx.prepare("SELECT workflow_id FROM workflow_upgrades JOIN workflow_files USING(workflow_id)")?;
    let pending = query.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for id in pending {
        // Keep publication bookkeeping and snapshots atomic even when one file
        // cannot be replaced. The disk journal reconciles against the old digest.
        tx.execute_batch("SAVEPOINT convert_workflow")?;
        let result = upgrade_one(tx, &id);
        if let Err(error) = result {
            tx.execute_batch("ROLLBACK TO convert_workflow")?;
            if error.is::<rusqlite::Error>() {
                return Err(error);
            }
            tx.execute("UPDATE workflows SET enabled=0 WHERE id=?1", [&id])?;
            let reason = error.to_string();
            let reason = if reason.starts_with("line ") { &reason } else { "This script couldn't be read" };
            tx.execute("UPDATE workflow_upgrades SET problem=?2 WHERE workflow_id=?1", params![id, reason])?;
        } else {
            tx.execute("DELETE FROM workflow_upgrades WHERE workflow_id=?1", [&id])?;
        }
        tx.execute_batch("RELEASE convert_workflow")?;
    }
    Ok(())
}

fn upgrade_one(tx: &Transaction<'_>, id: &str) -> Result<()> {
    let mut definition = definitions::read(tx, id)?;
    let converted = script::upgrade::convert(crate::workflows::executor::known_harness, &definition.script)?;
    if converted == definition.script {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO workflow_versions(id,workflow_id,revision,kind,graph_json,script_text,source,created_at)
        SELECT ?2,id,revision,'restore',?3,?4,source,updated_at FROM workflows WHERE id=?1 AND NOT EXISTS
        (SELECT 1 FROM workflow_versions WHERE workflow_id=?1 AND script_text=?4)",
        params![id, super::model::new_id(), serde_json::to_string(&definition.graph)?, definition.script],
    )?;
    definition.script = converted;
    definitions::write(tx, id, &definition)?;
    tx.execute("UPDATE workflows SET revision=revision+1 WHERE id=?1", [id])?;
    Ok(())
}

fn snapshots(tx: &Transaction<'_>, table: &str) -> Result<()> {
    let mut query = tx.prepare(&format!("SELECT id,script_text FROM {table} WHERE script_text<>''"))?;
    let mut write = tx.prepare(&format!("UPDATE {table} SET script_text=?2 WHERE id=?1"))?;
    let rows = query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (id, original) = row?;
        // A version we cannot prove equivalent stays intact. Restore validates it again.
        if let Ok(new) = script::upgrade::convert(crate::workflows::executor::known_harness, &original)
            && new != original
        {
            write.execute(params![id, new])?;
        }
    }
    Ok(())
}

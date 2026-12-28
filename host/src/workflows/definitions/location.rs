//! Only the local user chooses a destination. Neither script metadata nor a project
//! checkout can direct a write to another folder.
use super::{folder, name, publish, recover, sync, verify};
use crate::store::{Store, now_ms};
use anyhow::{Context as _, Result, ensure};
use cap_std::fs::Dir;
use rusqlite::{OptionalExtension as _, Transaction, params};
use serde_json::{Value, json};
use std::path::Path;

pub(crate) const TABLES: &str = "
CREATE TABLE IF NOT EXISTS workflow_projects(workflow_id TEXT PRIMARY KEY, root TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS workflow_transfers(
    workflow_id TEXT PRIMARY KEY, old_root TEXT, new_root TEXT, digest TEXT NOT NULL);";

pub(super) fn project(tx: &Transaction<'_>, id: &str) -> Result<Option<String>> {
    Ok(tx.query_row("SELECT root FROM workflow_projects WHERE workflow_id=?1", [id], |r| r.get(0)).optional()?)
}

fn open(tx: &Transaction<'_>, root: Option<&str>, create: bool) -> Result<Dir> {
    let Some(root) = root else { return folder(tx) };
    let path = Path::new(root);
    ensure!(path.is_absolute() && path.canonicalize()? == path, "project folder has changed");
    let data =
        Path::new(tx.path().context("missing data folder")?).parent().context("missing parent")?.canonicalize()?;
    ensure!(!path.starts_with(data), "project must be outside the data folder");
    Ok(crate::opened::inside(path, Path::new(".codync/workflows"), create)?)
}

pub(super) fn directory(tx: &Transaction<'_>, id: &str) -> Result<Dir> {
    open(tx, project(tx, id)?.as_deref(), false)
}

pub(crate) fn choices(store: &Store) -> Result<Value> {
    let mut projects = std::collections::BTreeSet::new();
    for bot in store.bots()?.into_iter().filter(|b| !b.deleted) {
        for path in bot.config.projects {
            if let Ok(real) = Path::new(&path).canonicalize()
                && real.is_dir()
                && let Some(root) = real.to_str()
            {
                projects.insert(root.to_owned());
            }
        }
    }
    Ok(json!({"projects":projects}))
}

pub(crate) fn describe(tx: &Transaction<'_>, id: &str) -> Result<Value> {
    let file = name(id)?;
    let Some(root) = project(tx, id)? else {
        return Ok(json!({"file":format!("workflows/{file}")}));
    };
    Ok(json!({"project": Path::new(&root).file_name().and_then(|s|s.to_str()),
        "file":Path::new(&root).join(".codync/workflows").join(file)}))
}

// Publish with create-new semantics and remember the old location in the same commit as
// the new pointer. A failure before commit leaves the old source authoritative.
pub(crate) fn transfer(store: &Store, id: &str, base: i64, to: Option<&str>) -> Result<Value> {
    if let Some(path) = to {
        let options = choices(store)?;
        ensure!(options["projects"].as_array().is_some_and(|a| a.iter().any(|v| v == path)), "unknown project");
    }
    store.with_immediate(|tx| {
        settle(tx, id)?;
        let from = project(tx, id)?;
        ensure!(from.is_some() != to.is_some(), "move between a project and this computer");
        let digest = super::approved(tx, id)?.context("workflow is unavailable")?;
        let file = name(id)?;
        let source = open(tx, from.as_deref(), false)?;
        let target = open(tx, to, true)?;
        recover(&folder(tx)?, &source, &file, &digest)?;
        let data = verify(&source, &file, &digest)?;
        let changed = tx.execute(
            "UPDATE workflows SET revision=revision+1,updated_at=?3 WHERE id=?1 AND revision=?2",
            params![id, base, now_ms()],
        )?;
        ensure!(changed == 1, "This workflow was edited somewhere else");
        tx.execute("INSERT INTO workflow_transfers VALUES(?1,?2,?3,?4)", params![id, from, to, digest])?;
        if let Some(root) = to {
            tx.execute("INSERT INTO workflow_projects VALUES(?1,?2)", params![id, root])?;
        } else {
            tx.execute("DELETE FROM workflow_projects WHERE workflow_id=?1", [id])?;
        }
        publish(&target, &file, &data)?;
        verify(&target, &file, &digest)?;
        verify(&source, &file, &digest)?;
        Ok(())
    })?;
    store.with_immediate(|tx| {
        settle(tx, id)?;
        Ok(json!({"revision":base+1,"location":describe(tx,id)?}))
    })
}

pub(super) fn settle(tx: &Transaction<'_>, id: &str) -> Result<()> {
    let row = tx
        .query_row("SELECT old_root,new_root,digest FROM workflow_transfers WHERE workflow_id=?1", [id], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?))
        })
        .optional()?;
    let Some((from, to, digest)) = row else { return Ok(()) };
    let file = name(id)?;
    let target = open(tx, to.as_deref(), false)?;
    verify(&target, &file, &digest)?;
    let source = open(tx, from.as_deref(), false)?;
    if source.try_exists(&file)? {
        verify(&source, &file, &digest)?;
        source.remove_file(&file)?;
        sync(&source)?;
    }
    tx.execute("DELETE FROM workflow_transfers WHERE workflow_id=?1", [id])?;
    Ok(())
}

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
    workflow_id TEXT PRIMARY KEY, old_root TEXT, new_root TEXT, digest TEXT NOT NULL, stage TEXT NOT NULL);";

pub(super) fn project(tx: &Transaction<'_>, id: &str) -> Result<Option<String>> {
    Ok(tx.query_row("SELECT root FROM workflow_projects WHERE workflow_id=?1", [id], |r| r.get(0)).optional()?)
}

fn open(tx: &Transaction<'_>, root: Option<&str>, create: bool) -> Result<Dir> {
    let Some(root) = root else { return folder(tx) };
    let path = checked_root(tx, root)?;
    Ok(crate::opened::inside(path, Path::new(".codync/workflows"), create)?)
}

pub(super) fn checked_root<'a>(tx: &Transaction<'_>, root: &'a str) -> Result<&'a Path> {
    let path = Path::new(root);
    ensure!(path.is_absolute() && dunce::canonicalize(path)? == path, "project folder has changed");
    let data = Path::new(tx.path().context("missing data folder")?).parent().context("missing parent")?;
    let data = dunce::canonicalize(data)?;
    ensure!(!path.starts_with(data), "project must be outside the data folder");
    Ok(path)
}

pub(super) fn directory(tx: &Transaction<'_>, id: &str) -> Result<Dir> {
    open(tx, project(tx, id)?.as_deref(), false)
}

pub(crate) fn choices(store: &Store) -> Result<Value> {
    let mut projects = std::collections::BTreeSet::new();
    for bot in store.bots()?.into_iter().filter(|b| !b.deleted) {
        for path in bot.config.projects {
            if let Ok(real) = dunce::canonicalize(&path)
                && real.is_dir()
                && real.file_name().is_some()
                && let Some(root) = real.to_str()
            {
                projects.insert(root.to_owned());
            }
        }
    }
    Ok(json!({"projects":projects}))
}

pub(crate) fn describe(tx: &Transaction<'_>, id: &str) -> Result<Value> {
    if let Some(reference) = super::project::find(tx, id)? {
        return Ok(reference.location());
    }
    let file = name(id)?;
    let Some(root) = project(tx, id)? else {
        return Ok(json!({"file":format!("workflows/{file}")}));
    };
    Ok(json!({"project": Path::new(&root).file_name().and_then(|s|s.to_str()),
        "file":Path::new(&root).join(".codync").join("workflows").join(file)}))
}

// Intent survives a rollback of the pointer, even if the old file was already removed.
pub(crate) fn transfer(store: &Store, id: &str, base: i64, to: Option<&str>) -> Result<Value> {
    if let Some(path) = to {
        let options = choices(store)?;
        ensure!(options["projects"].as_array().is_some_and(|a| a.iter().any(|v| v == path)), "unknown project");
    }
    let stage = format!(".{}.moving", uuid::Uuid::new_v4());
    store.with_immediate(|tx| {
        ensure!(super::project::find(tx, id)?.is_none(), "a project workflow stays in its project");
        settle(tx, id)?;
        let from = project(tx, id)?;
        ensure!(from.is_some() != to.is_some(), "move between a project and this computer");
        let digest = super::approved(tx, id)?.context("workflow is unavailable")?;
        let file = name(id)?;
        let source = open(tx, from.as_deref(), false)?;
        let target = open(tx, to, true)?;
        recover(&folder(tx)?, &source, &file, &digest)?;
        verify(&source, &file, &digest)?;
        ensure!(!target.try_exists(&file)?, "The workflow file already exists");
        let current = tx.prepare("SELECT 1 FROM workflows WHERE id=?1 AND revision=?2")?.exists(params![id, base])?;
        ensure!(current, "This workflow was edited somewhere else");
        tx.execute("INSERT INTO workflow_transfers VALUES(?1,?2,?3,?4,?5)", params![id, from, to, digest, stage])?;
        Ok(())
    })?;
    store.with_immediate(|tx| {
        let digest = super::approved(tx, id)?.context("workflow is unavailable")?;
        let file = name(id)?;
        let intent = "SELECT 1 FROM workflow_transfers JOIN workflows ON id=workflow_id
                      WHERE workflow_id=?1 AND stage=?2 AND revision=?3 AND digest=?4";
        ensure!(
            tx.prepare(intent)?.exists(params![id, stage, base, digest])?,
            "This workflow was edited somewhere else"
        );
        let source = directory(tx, id)?;
        let data = verify(&source, &file, &digest)?;
        let target = open(tx, to, false)?;
        publish(&target, &file, &data)?;
        settle(tx, id)?;
        ensure!(project(tx, id)?.as_deref() == to, "This workflow was edited somewhere else");
        Ok(json!({"revision":base+1,"location":describe(tx,id)?}))
    })
}

pub(super) fn settle(tx: &Transaction<'_>, id: &str) -> Result<()> {
    let row = tx
        .query_row("SELECT old_root,new_root,digest,stage FROM workflow_transfers WHERE workflow_id=?1", [id], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .optional()?;
    let Some((from, to, digest, stage)) = row else { return Ok(()) };
    let file = name(id)?;
    let source = open(tx, from.as_deref(), false)?;
    let target = open(tx, to.as_deref(), false)?;
    if project(tx, id)? == from {
        // Before the pointer changed, a missing or different destination is never ours.
        if !target.try_exists(&file)? || verify(&target, &file, &digest).is_err() {
            ensure!(source.try_exists(&file)? && !source.try_exists(&stage)?, "Workflow transfer needs attention");
            tx.execute("DELETE FROM workflow_transfers WHERE workflow_id=?1", [id])?;
            return Ok(());
        }
        if source.try_exists(&file)? {
            verify(&source, &file, &digest)?;
        }
        sync(&target)?;
        if let Some(root) = to {
            tx.execute("INSERT INTO workflow_projects VALUES(?1,?2)", params![id, root])?;
        } else {
            tx.execute("DELETE FROM workflow_projects WHERE workflow_id=?1", [id])?;
        }
        tx.execute(
            "UPDATE workflows SET enabled=0,revision=revision+1,updated_at=?2 WHERE id=?1",
            params![id, now_ms()],
        )?;
    }
    verify(&target, &file, &digest)?;
    if !source.try_exists(&stage)? && source.try_exists(&file)? {
        verify(&source, &file, &digest)?;
        source.rename(&file, &source, &stage)?;
        sync(&source)?;
    }
    if source.try_exists(&stage)? {
        if let Err(error) = verify(&source, &stage, &digest) {
            source.hard_link(&stage, &source, &file)?;
            source.remove_file(&stage)?;
            return Err(error);
        }
        verify(&target, &file, &digest)?;
        source.remove_file(&stage)?;
        sync(&source)?;
    }
    tx.execute("DELETE FROM workflow_transfers WHERE workflow_id=?1", [id])?;
    Ok(())
}

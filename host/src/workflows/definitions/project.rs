//! A Claude project owns its source. Codync stores only a reference,
//! an approved digest, and this computer's trigger and layout choices.
use super::{Definition, approved, bytes, digest_of, location, verify};
use crate::store::{Store, now_ms};
use crate::workflows::{default_graph, model::new_id, script, store};
use anyhow::{Context as _, Result, ensure};
use cap_std::fs::Dir;
use rusqlite::{OptionalExtension as _, Transaction, params};
use serde_json::{Value, json};
use std::path::Path;

const DIR: &str = ".claude/workflows";

pub(crate) struct Project {
    root: String,
    file: String,
}

pub(crate) fn find(tx: &Transaction<'_>, id: &str) -> Result<Option<Project>> {
    Ok(tx
        .query_row("SELECT root,file FROM workflow_references WHERE workflow_id=?1", [id], |r| {
            Ok(Project { root: r.get(0)?, file: r.get(1)? })
        })
        .optional()?)
}

fn valid(file: &str) -> bool {
    file.strip_suffix(".js").is_some_and(|stem| {
        !stem.is_empty()
            && stem.len() <= 160
            && stem.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
            && !stem.starts_with('.')
    })
}

fn open(tx: &Transaction<'_>, root: &str) -> Result<Dir> {
    let root = location::checked_root(tx, root)?;
    Ok(crate::opened::inside(root, Path::new(DIR), false)?)
}

impl Project {
    pub(super) fn location(&self) -> Value {
        let root = Path::new(&self.root);
        json!({"project":root.file_name().and_then(|s|s.to_str()),"file":root.join(DIR).join(&self.file),"readOnly":true})
    }

    fn folder(&self, tx: &Transaction<'_>) -> Result<Dir> {
        ensure!(valid(&self.file), "invalid workflow name");
        open(tx, &self.root)
    }

    pub(super) fn read(&self, tx: &Transaction<'_>, id: &str) -> Result<Definition> {
        let digest = approved(tx, id)?.context("review this project's workflow first")?;
        let data = verify(&self.folder(tx)?, &self.file, &digest)?;
        let raw: String =
            tx.query_row("SELECT layout FROM workflow_references WHERE workflow_id=?1", [id], |r| r.get(0))?;
        Ok(Definition { script: String::from_utf8(data)?, graph: serde_json::from_str(&raw)?, source: "script".into() })
    }

    pub(super) fn save(&self, tx: &Transaction<'_>, id: &str, def: &Definition) -> Result<()> {
        ensure!(
            def.source == "script" && !script::has_body(&def.graph) && self.read(tx, id)?.script == def.script,
            "edit this workflow in its project"
        );
        tx.execute(
            "UPDATE workflow_references SET layout=?2 WHERE workflow_id=?1",
            params![id, serde_json::to_string(&def.graph)?],
        )?;
        Ok(())
    }

    pub(super) fn candidate(&self, tx: &Transaction<'_>, id: &str) -> Result<(String, super::Graph, String)> {
        let data = bytes(&self.folder(tx)?, &self.file)?;
        let raw: String =
            tx.query_row("SELECT layout FROM workflow_references WHERE workflow_id=?1", [id], |r| r.get(0))?;
        Ok((digest_of(&data), serde_json::from_str(&raw)?, String::from_utf8(data)?))
    }
}

pub(crate) fn list(db: &Store) -> Result<Value> {
    let mut rows = Vec::new();
    let mut unavailable = Vec::new();
    let choices = location::choices(db)?;
    for root in choices["projects"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let dir = match db.with_immediate(|tx| open(tx, root)) {
            Ok(dir) => dir,
            Err(error)
                if error.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
            {
                continue;
            }
            Err(_) => {
                unavailable.push(root);
                continue;
            }
        };
        for entry in dir.entries()? {
            let entry = entry?;
            let Some(file) = entry.file_name().to_str().filter(|s| valid(s)).map(str::to_owned) else { continue };
            if !entry.file_type()?.is_file() {
                continue;
            }
            let id: Option<String> = db.with_immediate(|tx| {
                Ok(tx
                    .query_row(
                        "SELECT workflow_id FROM workflow_references WHERE root=?1 AND file=?2",
                        params![root, file],
                        |r| r.get(0),
                    )
                    .optional()?)
            })?;
            rows.push(json!({"root":root,"file":file,"workflowId":id}));
            ensure!(rows.len() <= 1024, "too many project workflows");
        }
    }
    rows.sort_by(|a, b| (a["root"].as_str(), a["file"].as_str()).cmp(&(b["root"].as_str(), b["file"].as_str())));
    Ok(json!({"files":rows,"unavailable":unavailable}))
}

pub(crate) fn review(db: &Store, root: &str, file: &str, approval: Option<&str>) -> Result<Value> {
    ensure!(valid(file), "invalid workflow name");
    let choices = location::choices(db)?;
    ensure!(choices["projects"].as_array().is_some_and(|a| a.iter().any(|v| v == root)), "unknown project");
    let data = db.with_immediate(|tx| bytes(&open(tx, root)?, file))?;
    let digest = digest_of(&data);
    let script = String::from_utf8(data)?;
    let graph = default_graph();
    let applied = script::prepare(&script, &graph, "", &|id| store::bot_state(db, id))?;
    let title = store::title_of(applied.title.as_deref().unwrap_or(file));
    let Some(expected) = approval else { return Ok(json!({"script":script,"digest":digest,"title":title})) };
    ensure!(digest == expected, "This workflow was edited somewhere else");
    let id = new_id();
    let now = now_ms();
    db.with_immediate(|tx|{
        verify(&open(tx,root)?,file,&digest)?;
        tx.execute("INSERT INTO workflows(id,title,revision,enabled,strokes_json,next_run_number,created_at,updated_at,source,script_text)
            VALUES(?1,?2,1,1,'[]',1,?3,?3,'script','')",params![id,title,now])?;
        tx.execute("INSERT INTO workflow_references(workflow_id,root,file,layout) VALUES(?1,?2,?3,?4)",
            params![id,root,file,serde_json::to_string(&graph)?])?;
        tx.execute("INSERT INTO workflow_files(workflow_id,digest) VALUES(?1,?2)",params![id,digest])?;
        store::write_graph(tx,&id,&graph,now,&std::collections::HashSet::new(),&script)?;
        Ok(json!({"id":id,"revision":1}))
    })
}

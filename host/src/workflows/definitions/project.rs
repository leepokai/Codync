//! A project owns its source. Codync stores only a reference,
//! an approved digest, and this computer's trigger and layout choices.
use super::{Definition, approved, bytes, digest_of, location};
use crate::store::{Store, now_ms};
use crate::workflows::{default_graph, model::new_id, script, store};
use anyhow::{Context as _, Result, ensure};
use cap_std::fs::Dir;
use rusqlite::{OptionalExtension as _, Transaction, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const CLAUDE: &str = ".claude";
const CODYNC: &str = ".codync";

fn directory(source: &str) -> PathBuf {
    Path::new(source).join("workflows")
}

// The identifier travels unchanged through preview, approval and storage.
// Bare names identify Claude sources. Only a fixed prefix can select Codync.
fn source(file: &str) -> (&'static str, &str) {
    file.strip_prefix(".codync/workflows/").map_or((CLAUDE, file), |name| (CODYNC, name))
}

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

fn open(tx: &Transaction<'_>, root: &str, source: &str) -> Result<Dir> {
    let root = location::checked_root(tx, root)?;
    Ok(crate::opened::inside(root, &directory(source), false)?)
}

fn layout(tx: &Transaction<'_>, id: &str) -> Result<super::Graph> {
    let raw: String =
        tx.query_row("SELECT layout FROM workflow_references WHERE workflow_id=?1", [id], |r| r.get(0))?;
    Ok(serde_json::from_str(&raw)?)
}

/// A branch switch is a new authority boundary even if the file hasn't changed.
pub(crate) fn branch(root: &Path) -> Result<String> {
    if !root.join(".git").try_exists()? {
        return Ok(String::new());
    }
    let head = crate::git::blocking_command(root).args(["symbolic-ref", "--quiet", "HEAD"]).output()?;
    let out = if head.status.code() == Some(1) {
        crate::git::blocking_command(root).args(["rev-parse", "--verify", "HEAD"]).output()?
    } else {
        head
    };
    ensure!(out.status.success(), "cannot verify the workflow branch");
    Ok(String::from_utf8(out.stdout)?)
}

fn stamp(root: &str, file: &str, data: &[u8]) -> Result<String> {
    Ok(digest_of(&serde_json::to_vec(&(root, file, branch(Path::new(root))?, digest_of(data)))?))
}

impl Project {
    pub(super) fn location(&self) -> Value {
        let root = Path::new(&self.root);
        let (folder, name) = source(&self.file);
        json!({"project":root.file_name().and_then(|s|s.to_str()),"file":root.join(directory(folder)).join(name),"readOnly":true})
    }

    fn data(&self, tx: &Transaction<'_>) -> Result<Vec<u8>> {
        let (directory, name) = source(&self.file);
        ensure!(valid(name), "invalid workflow name");
        bytes(&open(tx, &self.root, directory)?, name)
    }

    pub(super) fn read(&self, tx: &Transaction<'_>, id: &str) -> Result<Definition> {
        let digest = approved(tx, id)?.context("review this project's workflow first")?;
        let data = self.data(tx)?;
        let current = stamp(&self.root, &self.file, &data)?;
        if current != digest {
            // Only earlier Claude references approved the bytes without a branch.
            ensure!(
                source(&self.file).0 == CLAUDE && digest_of(&data) == digest,
                "This workflow was edited somewhere else"
            );
            tx.execute("UPDATE workflow_files SET digest=?2 WHERE workflow_id=?1", params![id, current])?;
        }
        Ok(Definition { script: String::from_utf8(data)?, graph: layout(tx, id)?, source: "script".into() })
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
        let data = self.data(tx)?;
        Ok((stamp(&self.root, &self.file, &data)?, layout(tx, id)?, String::from_utf8(data)?))
    }
}

pub(crate) fn list(db: &Store) -> Result<Value> {
    let mut rows = Vec::new();
    let mut unavailable = std::collections::BTreeSet::new();
    let choices = location::choices(db)?;
    for root in choices["projects"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let ids = db.with_immediate(|tx| {
            let mut query = tx.prepare(
                "SELECT file,workflow_id FROM workflow_references WHERE root=?1
                UNION ALL SELECT '.codync/workflows/' || workflow_id || '.js', workflow_id FROM workflow_projects WHERE root=?1",
            )?;
            Ok(query
                .query_map([root], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?)
        })?;
        for folder in [CLAUDE, CODYNC] {
            let dir = match db.with_immediate(|tx| open(tx, root, folder)) {
                Ok(dir) => dir,
                Err(error)
                    if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
                {
                    continue;
                }
                Err(_) => {
                    unavailable.insert(root);
                    continue;
                }
            };
            let base = Path::new(root).join(directory(folder));
            for entry in dir.entries()? {
                let entry = entry?;
                let Some(file) = entry.file_name().to_str().filter(|s| valid(s)).map(str::to_owned) else { continue };
                if !entry.file_type()?.is_file() {
                    continue;
                }
                let path = base.join(&file);
                let file = if folder == CLAUDE { file } else { format!(".codync/workflows/{file}") };
                let id = ids.get(&file);
                rows.push(json!({"root":root,"file":file,"path":path,"workflowId":id}));
                ensure!(rows.len() <= 1024, "too many project workflows");
            }
        }
    }
    rows.sort_by(|a, b| (a["root"].as_str(), a["file"].as_str()).cmp(&(b["root"].as_str(), b["file"].as_str())));
    // Keep the project-only list intact for callers that discover project files.
    let mut review: Vec<_> = rows.iter().filter(|row| row["workflowId"].is_null()).cloned().collect();
    db.with_immediate(|tx| {
        let mut ids = tx.prepare("SELECT id FROM workflows ORDER BY updated_at DESC, id")?;
        for id in ids.query_map([], |row| row.get::<_, String>(0))? {
            let id = id?;
            let location = location::describe(tx, &id)?;
            review.push(json!({"workflowId":id,"file":location["file"]}));
        }
        Ok(())
    })?;
    Ok(json!({"files":rows,"reviewFiles":review,"unavailable":unavailable}))
}

pub(crate) fn review(db: &Store, root: &str, file: &str, approval: Option<&str>) -> Result<Value> {
    let (directory, name) = source(file);
    ensure!(valid(name), "invalid workflow name");
    let read = |tx: &Transaction<'_>| {
        if directory != CLAUDE {
            ensure!(
                !tx.prepare(
                    // interface-text-ok: SQL checks the existing link
                    "SELECT 1 FROM workflow_projects WHERE root=?1 AND workflow_id || '.js' = ?2 COLLATE NOCASE"
                )?
                .exists(params![root, name])?,
                "workflow already linked"
            );
        }
        bytes(&open(tx, root, directory)?, name)
    };
    let choices = location::choices(db)?;
    ensure!(choices["projects"].as_array().is_some_and(|a| a.iter().any(|v| v == root)), "unknown project");
    let data = db.with_immediate(read)?;
    let digest = stamp(root, file, &data)?;
    let script = String::from_utf8(data)?;
    let graph = default_graph();
    let applied = script::prepare(crate::workflows::executor::known_harness, &script, &graph, "", &|id| {
        store::bot_state(db, id)
    })?;
    let title = store::title_of(applied.title.as_deref().unwrap_or(name));
    let Some(expected) = approval else { return Ok(json!({"script":script,"digest":digest,"title":title})) };
    ensure!(digest == expected, "This workflow was edited somewhere else");
    let id = new_id();
    let now = now_ms();
    db.with_immediate(|tx|{
        ensure!(stamp(root,file,&read(tx)?)?==digest,"This workflow was edited somewhere else");
        tx.execute("INSERT INTO workflows(id,title,revision,enabled,strokes_json,next_run_number,created_at,updated_at,source,script_text)
            VALUES(?1,?2,1,1,'[]',1,?3,?3,'script','')",params![id,title,now])?;
        tx.execute("INSERT INTO workflow_references(workflow_id,root,file,layout) VALUES(?1,?2,?3,?4)",
            params![id,root,file,serde_json::to_string(&graph)?])?;
        tx.execute("INSERT INTO workflow_files(workflow_id,digest) VALUES(?1,?2)",params![id,digest])?;
        store::write_graph(tx,&id,&graph,now,&std::collections::HashSet::new(),&script)?;
        Ok(json!({"id":id,"revision":1}))
    })
}

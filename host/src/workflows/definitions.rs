//! A workflow belongs to the computer. The file contains no local authority.
//! An approval is for the exact bytes read from one location.
pub(crate) mod location;
pub(crate) mod project;
use super::{graph::BotState, model::Graph, script};
use crate::opened;
use anyhow::{Context as _, Result, ensure};
use cap_std::fs::{Dir, OpenOptions};
use rusqlite::{OptionalExtension as _, Transaction, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read as _, Write as _};
use std::path::Path;

pub(crate) const TABLES: &str = "
CREATE TEMP TABLE IF NOT EXISTS workflow_drafts(id TEXT PRIMARY KEY, ticket TEXT NOT NULL, digest TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS workflow_references(
    workflow_id TEXT PRIMARY KEY,root TEXT NOT NULL,file TEXT NOT NULL,layout TEXT NOT NULL,UNIQUE(root,file));
CREATE TABLE IF NOT EXISTS workflow_upgrades(workflow_id TEXT PRIMARY KEY,problem TEXT);
CREATE TABLE IF NOT EXISTS workflow_files(
    workflow_id TEXT PRIMARY KEY, digest TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS workflow_published(workflow_id TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS workflow_retired(workflow_id TEXT PRIMARY KEY, digest TEXT NOT NULL);";

pub(super) struct Definition {
    pub graph: Graph,
    pub script: String,
    pub source: String,
}

const HEADER: &str = "// @codync-canvas ";
const LIMIT: u64 = 16 * 1024 * 1024;

/// Node and edge identity, triggers, ink, layout, loops and other details JS can't express.
/// Matched fields are reconstructed from the script. No second copy of a prompt or script.
#[derive(Serialize, Deserialize)]
struct Canvas {
    graph: Graph,
    fields: Vec<(usize, usize, Vec<String>)>,
}

fn projected(script: &str, graph: &Graph) -> Option<Graph> {
    let prepare = |source: &str| {
        script::prepare(crate::workflows::executor::known_harness, source, graph, "", &|_| BotState::Ok)
            .ok()
            .map(|v| v.graph)
    };
    prepare(script).or_else(|| {
        // The previous file format projects its canvas from the old call syntax.
        let converted = script::upgrade::convert(crate::workflows::executor::known_harness, script).ok()?;
        (converted != script).then(|| prepare(&converted)).flatten()
    })
}

impl Definition {
    fn encode(&self) -> Result<Vec<u8>> {
        let mut graph = self.graph.clone();
        let mut fields = Vec::new();
        if let Some(drawn) = projected(&self.script, &graph) {
            let mut used = std::collections::HashSet::new();
            for (i, node) in graph
                .nodes
                .iter_mut()
                .enumerate()
                .filter(|(_, n)| n.kind != super::NodeKind::Trigger && !n.kind.is_annotation())
            {
                let matching = drawn.nodes.iter().enumerate().filter(|(j, n)| n.kind == node.kind && !used.contains(j));
                if let Some((j, step)) = matching.max_by_key(|(_, n)| (n.id == node.id, n.fields == node.fields)) {
                    used.insert(j);
                    let keys: Vec<_> = step
                        .fields
                        .iter()
                        .filter(|(k, v)| node.fields.get(*k) == Some(*v))
                        .map(|(k, _)| k.clone())
                        .collect();
                    for key in &keys {
                        node.fields.remove(key);
                    }
                    if !keys.is_empty() {
                        fields.push((i, j, keys));
                    }
                }
            }
        }
        let layout = serde_json::to_string(&Canvas { graph, fields })?
            .replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029");
        Ok(format!("{HEADER}{layout}\n{}", self.script).into_bytes())
    }

    fn decode(raw: &str, source: String) -> Result<Self> {
        let (header, script) =
            raw.strip_prefix(HEADER).and_then(|s| s.split_once('\n')).context("Missing workflow layout")?;
        let Canvas { mut graph, fields } = serde_json::from_str(header)?;
        if !fields.is_empty() {
            let drawn = projected(script, &graph).context("Could not reconstruct workflow steps")?;
            for (i, j, keys) in fields {
                let step = drawn.nodes.get(j).context("Missing workflow step")?;
                let node = graph.nodes.get_mut(i).context("Missing canvas node")?;
                ensure!(node.kind == step.kind, "workflow step kind differs from the saved layout");
                for key in keys {
                    let value = step.fields.get(&key).context("Missing step field")?;
                    node.fields.insert(key, value.clone());
                }
            }
        }
        Ok(Definition { graph, script: script.into(), source })
    }
}

fn folder(tx: &Transaction<'_>) -> Result<Dir> {
    let root = tx.path().and_then(|p| Path::new(p).parent());
    #[cfg(test)]
    let temp;
    #[cfg(test)]
    let root = if root.is_none() {
        tx.execute("INSERT OR IGNORE INTO kv(k,v) VALUES('test.workflow.home',?1)", [super::new_id()])?;
        let unique: String = tx.query_row("SELECT v FROM kv WHERE k='test.workflow.home'", [], |r| r.get(0))?;
        temp = std::path::PathBuf::from(std::env::var_os("CODYNC_TEST_HOME").context("Use tools/temp-home.mjs")?)
            .join(unique);
        std::fs::create_dir_all(&temp)?;
        Some(temp.as_path())
    } else {
        root
    };
    Ok(opened::inside(root.context("Missing workflow data folder")?, Path::new("workflows"), true)?)
}

fn name(id: &str) -> Result<String> {
    ensure!(uuid::Uuid::parse_str(id).is_ok(), "invalid workflow file name");
    Ok(format!("{id}.js"))
}

fn digest_of(bytes: &[u8]) -> String {
    crate::chat::files::digest_hex(&Sha256::digest(bytes))
}

fn bytes(dir: &Dir, file: &str) -> Result<Vec<u8>> {
    let input = opened::plain(dir, Path::new(file), OpenOptions::new().read(true))?;
    let mut data = Vec::new();
    input.take(LIMIT + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= LIMIT, "This script is too long");
    Ok(data)
}

pub(super) fn approved(tx: &Transaction<'_>, id: &str) -> Result<Option<String>> {
    Ok(tx.query_row("SELECT digest FROM workflow_files WHERE workflow_id=?1", [id], |r| r.get(0)).optional()?)
}

fn verify(dir: &Dir, file: &str, digest: &str) -> Result<Vec<u8>> {
    let raw = bytes(dir, file).context("Workflow file missing or unreadable")?;
    ensure!(digest_of(&raw) == digest, "This workflow was edited somewhere else");
    Ok(raw)
}

pub(super) fn read(tx: &Transaction<'_>, id: &str) -> Result<Definition> {
    if let Some(reference) = project::find(tx, id)? {
        return reference.read(tx, id);
    }
    let digest = approved(tx, id)?.context("Workflow migration needs attention")?;
    location::settle(tx, id)?;
    let dir = location::directory(tx, id)?;
    let file = name(id)?;
    if !tx.prepare("SELECT 1 FROM workflow_published WHERE workflow_id=?1")?.exists([id])? {
        recover(&folder(tx)?, &dir, &file, &digest)?;
    }
    let raw = verify(&dir, &file, &digest)?;
    let source = tx.query_row("SELECT source FROM workflows WHERE id=?1", [id], |r| r.get(0))?;
    Definition::decode(std::str::from_utf8(&raw)?, source)
}

#[cfg_attr(not(unix), expect(clippy::unnecessary_wraps, reason = "only Unix flushes directory entries"))]
fn sync(dir: &Dir) -> Result<()> {
    #[cfg(unix)]
    dir.open(".")?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

fn publish(dir: &Dir, file: &str, data: &[u8]) -> Result<()> {
    let temp = format!(".{}.tmp", uuid::Uuid::new_v4());
    let mut opts = OpenOptions::new();
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let mut output = opened::plain(dir, Path::new(&temp), opts.create_new(true).write(true))?;
    let written = (|| -> Result<()> {
        output.write_all(data)?;
        output.sync_all()?;
        drop(output);
        dir.hard_link(&temp, dir, file)?;
        Ok(())
    })();
    dir.remove_file(&temp)?;
    written?;
    sync(dir)
}

// The previous bytes survive until the SQLite transaction commits. A crash before commit
// rolls back only a replacement we wrote, never an editor's unrelated change.
fn recover(private: &Dir, dir: &Dir, file: &str, approved: &str) -> Result<()> {
    let previous = format!(".{file}.previous");
    let pending = format!(".{file}.pending");
    if !private.try_exists(&pending)? {
        return Ok(());
    }
    let journal = String::from_utf8(bytes(private, &pending)?)?;
    let (old, next) = journal.split_once(':').context("Unreadable workflow recovery journal")?;
    if next != approved && dir.try_exists(&previous)? {
        verify(dir, &previous, old)?;
        if dir.try_exists(file)? && digest_of(&bytes(dir, file)?) != old {
            verify(dir, file, next)?;
            dir.remove_file(file)?;
        }
        if !dir.try_exists(file)? {
            dir.hard_link(&previous, dir, file)?;
        }
        verify(dir, file, old)?;
        sync(dir)?;
    }
    if dir.try_exists(&previous)? {
        dir.remove_file(&previous)?;
    }
    private.remove_file(&pending)?;
    sync(private)?;
    sync(dir)
}

pub(super) fn write(tx: &Transaction<'_>, id: &str, definition: &Definition) -> Result<()> {
    if let Some(reference) = project::find(tx, id)? {
        return reference.save(tx, id, definition);
    }
    let data = definition.encode()?;
    let digest = digest_of(&data);
    let file = name(id)?;
    location::settle(tx, id)?;
    let dir = location::directory(tx, id)?;
    if let Some(old) = approved(tx, id)? {
        recover(&folder(tx)?, &dir, &file, &old)?;
        verify(&dir, &file, &old)?;
        if old != digest {
            tx.execute("INSERT OR IGNORE INTO workflow_published VALUES(?1)", [id])?;
            let previous = format!(".{file}.previous");
            ensure!(!dir.try_exists(&previous)?, "This workflow was edited somewhere else");
            publish(&folder(tx)?, &format!(".{file}.pending"), format!("{old}:{digest}").as_bytes())?;
            dir.rename(&file, &dir, &previous)?;
            if let Err(error) = verify(&dir, &previous, &old) {
                dir.hard_link(&previous, &dir, &file)?;
                dir.remove_file(&previous)?;
                folder(tx)?.remove_file(format!(".{file}.pending"))?;
                return Err(error);
            }
            sync(&dir)?;
        }
    }
    if !dir.try_exists(&file)? {
        publish(&dir, &file, &data)?;
    }
    let raw = verify(&dir, &file, &digest)?;
    let copy = Definition::decode(std::str::from_utf8(&raw)?, definition.source.clone())?;
    ensure!(
        copy.graph == definition.graph && copy.script == definition.script,
        "workflow readback did not match the original"
    );
    tx.execute("INSERT INTO workflow_files(workflow_id,digest) VALUES(?1,?2) ON CONFLICT(workflow_id) DO UPDATE SET digest=excluded.digest",params![id,digest])?;
    Ok(())
}

pub(super) fn retire(tx: &Transaction<'_>, id: &str) -> Result<()> {
    if tx.execute("DELETE FROM workflow_references WHERE workflow_id=?1", [id])? != 0 {
        tx.execute("DELETE FROM workflow_files WHERE workflow_id=?1", [id])?;
        return Ok(());
    }
    if let Some(digest) = approved(tx, id)? {
        // A missing project may return later. Forget its link, never schedule a
        // deletion there unless the approved file was present at removal.
        let known = match location::settle(tx, id).and_then(|()| location::directory(tx, id)) {
            Ok(dir) => {
                let file = name(id)?;
                recover(&folder(tx)?, &dir, &file, &digest)?;
                dir.try_exists(&file)? && digest_of(&bytes(&dir, &file)?) == digest
            }
            Err(error)
                if error.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
            {
                false
            }
            Err(error) => return Err(error),
        };
        tx.execute("DELETE FROM workflow_transfers WHERE workflow_id=?1", [id])?;
        tx.execute("DELETE FROM workflow_published WHERE workflow_id=?1", [id])?;
        if known {
            tx.execute("INSERT INTO workflow_retired VALUES(?1,?2)", params![id, digest])?;
        } else {
            tx.execute("DELETE FROM workflow_projects WHERE workflow_id=?1", [id])?;
        }
        tx.execute("DELETE FROM workflow_files WHERE workflow_id=?1", [id])?;
    }
    Ok(())
}

// Commit each recovery separately. A disconnected project must neither roll back
// other recoveries nor commit half of its own transfer.
pub(crate) fn cleanup(store: &crate::store::Store) {
    let pending = store.with_immediate(|tx| {
        let mut st = tx.prepare(
            "SELECT workflow_id FROM workflow_transfers
            UNION SELECT workflow_id FROM workflow_published UNION SELECT workflow_id FROM workflow_retired",
        )?;
        Ok(st.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?)
    });
    match pending {
        Ok(ids) => {
            for id in ids {
                if let Err(error) = store.with_immediate(|tx| cleanup_one(tx, &id)) {
                    tracing::warn!(error = format!("{error:#}"), "could not clean up workflow file");
                }
            }
        }
        Err(error) => tracing::warn!(error = format!("{error:#}"), "could not list pending workflow files"),
    }
}

fn cleanup_one(tx: &Transaction<'_>, id: &str) -> Result<()> {
    location::settle(tx, id)?;
    let file = name(id)?;
    if let Some(digest) = tx
        .query_row(
            "SELECT digest FROM workflow_published JOIN workflow_files USING(workflow_id) WHERE workflow_id=?1",
            [id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        recover(&folder(tx)?, &location::directory(tx, id)?, &file, &digest)?;
        tx.execute("DELETE FROM workflow_published WHERE workflow_id=?1", [id])?;
    }
    if let Some(digest) = tx
        .query_row("SELECT digest FROM workflow_retired WHERE workflow_id=?1", [id], |r| r.get::<_, String>(0))
        .optional()?
    {
        let dir = location::directory(tx, id)?;
        if dir.try_exists(&file)? {
            verify(&dir, &file, &digest)?;
            dir.remove_file(file)?;
        }
        tx.execute("DELETE FROM workflow_projects WHERE workflow_id=?1", [id])?;
        tx.execute("DELETE FROM workflow_retired WHERE workflow_id=?1", [id])?;
    }
    Ok(())
}

/// Inspect without trusting the canvas comment as executable code. The parser decides the steps.
pub(super) fn candidate(tx: &Transaction<'_>, id: &str) -> Result<(String, Graph, String)> {
    if let Some(reference) = project::find(tx, id)? {
        return reference.candidate(tx, id);
    }
    let old = approved(tx, id)?.context("Workflow not found")?;
    location::settle(tx, id)?;
    let dir = location::directory(tx, id)?;
    let file = name(id)?;
    recover(&folder(tx)?, &dir, &file, &old)?;
    let data = bytes(&dir, &file)?;
    let digest = digest_of(&data);
    let raw = std::str::from_utf8(&data)?;
    let (graph, body) = if let Some((header, body)) = raw.strip_prefix(HEADER).and_then(|v| v.split_once('\n')) {
        (serde_json::from_str::<Canvas>(header)?.graph, body)
    } else {
        (super::default_graph(), raw)
    };
    Ok((digest, graph, body.to_owned()))
}

#[cfg(test)]
mod tests;
#[cfg(all(test, windows))]
mod windows_tests;

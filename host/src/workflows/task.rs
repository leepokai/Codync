//! A development thread can ask to run a script linked to its own project.
//! The thread remains the caller. Its parent supplies neither a session nor an approval.
use super::{definitions::location, tools::run_payload};
use crate::{chat::work, git, hub::Hub};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc, time::Duration};

const UNAVAILABLE: &str = "no linked script for this task and project";
const LIMIT: Duration = Duration::from_secs(10);

struct Scope {
    task: String,
    owner: String,
    project: String,
    cwd: String,
    managed: Option<String>,
}

async fn scope(hub: &Arc<Hub>, home: &str) -> Result<Option<Scope>> {
    let (hub, home) = (hub.clone(), home.to_owned());
    tokio::task::spawn_blocking(move || {
        let Some(row) = hub.store.bot(&home)?.filter(|row| !row.deleted) else { return Ok(None) };
        let cfg = row.config;
        let Some((task, project, managed)) = work::workflow_project(&hub.store, &cfg) else { return Ok(None) };
        let owner = cfg.owner().to_owned();
        Ok(Some(Scope { task, owner, project, cwd: cfg.cwd, managed }))
    })
    .await?
}

impl Scope {
    // No script body, webhook, run history or outputs of another caller.
    fn scripts(&self, hub: &Hub) -> Result<Vec<Value>> {
        hub.store.with_immediate(|tx| {
            let mut query = tx.prepare(
                "SELECT w.id,w.title,w.revision,w.enabled FROM workflows w
                 JOIN workflow_projects p ON p.workflow_id=w.id
                 WHERE w.owner_bot_id=?1 AND p.root=?2 AND w.source='script' ORDER BY w.id",
            )?;
            let rows = query.query_map([&self.owner, &self.project], |row| {
                Ok(json!({"id":row.get::<_,String>(0)?, "title":row.get::<_,String>(1)?,
                    "revision":row.get::<_,i64>(2)?, "enabled":row.get::<_,bool>(3)?, "runOnly":true}))
            })?;
            let mut scripts = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            for script in &mut scripts {
                script["location"] = location::describe(tx, script["id"].as_str().context(UNAVAILABLE)?)?;
            }
            Ok(scripts)
        })
    }

    async fn snapshot(&self, dir: &Path) -> Result<Value> {
        let root = Path::new(&self.project);
        let cwd = Path::new(&self.cwd);
        ensure!(
            dir.is_absolute()
                && dir.starts_with(cwd)
                && dir != root
                && !dir.components().any(|c| c == std::path::Component::ParentDir),
            "expected a worktree in this task"
        );
        for path in [root, cwd, dir] {
            ensure!(dunce::simplified(&tokio::fs::canonicalize(path).await?) == path, "folder changed");
        }
        let listed = git::run(root, &["worktree", "list", "--porcelain", "-z"], LIMIT).await?;
        let common = git::rev_parse_path(root, &["--git-common-dir"], LIMIT).await?;
        let (branch, head) = checkout(dir, &listed, &common).await?;
        if let Some(expected) = &self.managed {
            let outer = if cwd == dir { branch } else { checkout(cwd, &listed, &common).await?.0 };
            ensure!(outer == expected, "task branch changed");
        }
        ensure!(!matches!(branch, "dev" | "main"), "choose a development branch");
        Ok(json!({"task":self.task,"owner":self.owner,"project":self.project,"cwd":self.cwd,
            "dir":dir,"branch":branch,"head":head}))
    }
}

async fn checkout<'a>(dir: &Path, listed: &'a str, common: &Path) -> Result<(&'a str, &'a str)> {
    let (branch, head) = listed
        .split("\0\0")
        .find_map(|entry| {
            let mut fields = entry.split('\0');
            if Path::new(fields.next()?.strip_prefix("worktree ")?) != dir {
                return None;
            }
            let head = fields.next()?.strip_prefix("HEAD ")?;
            Some((fields.find_map(|f| f.strip_prefix("branch refs/heads/"))?, head))
        })
        .context("expected a registered linked worktree on a branch")?;
    let actual = git::rev_parse_path(dir, &["--git-common-dir"], LIMIT).await?;
    // interface-text-ok: HEAD is a Git revision passed as an argument.
    ensure!(
        tokio::fs::symlink_metadata(dir.join(".git")).await?.is_file()
            && tokio::fs::canonicalize(actual).await? == tokio::fs::canonicalize(common).await?
            && git::run(dir, &["rev-parse", "HEAD"], LIMIT).await? == head
            && git::run(dir, &["symbolic-ref", "HEAD"], LIMIT).await? == format!("refs/heads/{branch}"),
        "worktree changed"
    );
    Ok((branch, head))
}

pub(super) async fn linked(hub: &Arc<Hub>, home: &str) -> Result<Vec<Value>> {
    match scope(hub, home).await? {
        Some(scope) => scope.scripts(hub),
        None => Ok(Vec::new()),
    }
}

async fn prepare(hub: &Arc<Hub>, home: &str, id: &str, args: &Value) -> Result<(Value, Value)> {
    let scope = scope(hub, home).await?.context(UNAVAILABLE)?;
    let script = scope.scripts(hub)?.into_iter().find(|s| s["id"] == id).context(UNAVAILABLE)?;
    ensure!(args.get("input").is_none_or(|v| v == ""), "use args.input only");
    let input: Value = serde_json::from_str(args["args"]["input"].as_str().context("expected JSON in args.input")?)?;
    let dir = input["dir"].as_str().context("missing worktree dir")?;
    ensure!(!dir.chars().any(char::is_control), "invalid worktree dir");
    Ok((script, scope.snapshot(Path::new(dir)).await?))
}

pub(super) async fn request(hub: &Arc<Hub>, home: &str, id: &str, args: &Value) -> Result<(String, String, Value)> {
    let (script, tree) = prepare(hub, home, id, args).await?;
    let mut payload = run_payload(hub, home, id, args)?;
    ensure!(
        script["revision"] == payload["revision"] && script["location"]["file"] == payload["file"],
        "workflow changed"
    );
    let fields = json!({"revision":payload["revision"],"file":payload["file"],"dir":tree["dir"],
        "branch":tree["branch"],"head":tree["head"],"args":payload["args"],"budget":payload["budget"]});
    let detail = format!("{}\n{}", super::tools::RUN_DETAIL, serde_json::to_string_pretty(&fields)?);
    ensure!(detail.encode_utf16().count() < crate::chat::own_action::MAX_CARD_DETAIL, "shorten the workflow arguments");
    payload["taskScope"] = tree;
    Ok((format!("Run workflow: {}", script["title"].as_str().context(UNAVAILABLE)?), detail, payload))
}

/// Re-resolve from the authenticated caller after the user decides, also on restart.
/// The workflow lock separately checks the pinned revision and file before starting.
pub(crate) async fn recheck(hub: &Arc<Hub>, payload: &Value) -> Result<()> {
    if let Some(expected) = payload.get("taskScope") {
        let home = payload["home"].as_str().context(UNAVAILABLE)?;
        let id = payload["workflow"].as_str().context(UNAVAILABLE)?;
        let (_, actual) = prepare(hub, home, id, payload).await?;
        ensure!(actual == *expected, "task or worktree changed, ask to run it again");
    }
    Ok(())
}

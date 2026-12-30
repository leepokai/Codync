//! One Git checkout per isolated step. Git runs outside the service gate.
use crate::LockExt;
use crate::chat::work::{self, Left, Worktree};
use crate::hub::Hub;
use crate::store::Store;
use anyhow::{Context as _, Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

pub(crate) fn active_steps(store: &Store, run: &str) -> Result<Vec<String>> {
    store.with_immediate(|tx| {
        let mut query = tx.prepare("SELECT step_id FROM workflow_worktrees WHERE run_id=?1 AND settled=0")?;
        Ok(query.query_map([run], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
    })
}

fn send(hub: &Hub, bot: &str, step: &str) -> Result<()> {
    super::worker::prepare(hub, bot, step)?;
    hub.send_cmd(bot, crate::agent::bot::Cmd::WorkflowStep { step_id: step.to_owned() })
}

pub(super) fn dispatch(hub: &Hub, bot: &str, step: &str) -> Result<()> {
    if !super::worker::private(bot) {
        return send(hub, bot, step);
    }
    let run = hub.store.with_immediate(|tx| {
        Ok(tx
            .query_row("SELECT run_id FROM workflow_worktrees WHERE step_id=?1 AND tree IS NULL", [step], |r| {
                r.get::<_, String>(0)
            })
            .optional()?)
    })?;
    let Some(run) = run else { return send(hub, bot, step) };
    let root = super::worker::source(&hub.store, step)?;
    let hub = hub.workflows.hub.get().and_then(std::sync::Weak::upgrade).context("workflow service unavailable")?;
    let (bot, step) = (bot.to_owned(), step.to_owned());
    if !hub.workflows.preparing.locked().insert(step.clone()) {
        return Ok(());
    }
    tokio::spawn(async move {
        let made = work::workflow_checkout(&root, &run, &step).await;
        let mut discard = None;
        {
            let _gate = hub.workflows.enter();
            hub.workflows.preparing.locked().remove(&step);
            let result = made.and_then(|tree| {
                let saved = hub.store.with_immediate(|tx| {
                    Ok(tx.execute(
                        "UPDATE workflow_worktrees SET tree=?2 WHERE step_id=?1 AND tree IS NULL
                     AND EXISTS(SELECT 1 FROM workflow_steps WHERE id=?1 AND status='running')",
                        params![step, serde_json::to_string(&tree)?],
                    )?)
                });
                if !matches!(saved, Ok(1)) {
                    discard = Some(tree);
                    saved?;
                    return Ok(());
                }
                send(&hub, &bot, &step)
            });
            if let Err(error) = result {
                tracing::warn!(step, error = format!("{error:#}"), "could not prepare isolated workflow step");
                if let Err(error) = super::run::fail_step(&hub, &step, "Could not create a worktree") {
                    tracing::warn!(step, error = format!("{error:#}"), "could not settle isolated step");
                }
            }
        }
        if let Some(tree) = discard {
            work::settle_worktree(Some(&hub), &tree).await;
        }
    });
    Ok(())
}

fn load(store: &Store, step: &str) -> Result<Worktree> {
    let raw = store.with_immediate(|tx| {
        Ok(tx.query_row("SELECT tree FROM workflow_worktrees WHERE step_id=?1 AND settled=0", [step], |r| {
            r.get::<_, String>(0)
        })?)
    })?;
    let tree: Worktree = serde_json::from_str(&raw)?;
    ensure!(work::usable_worktree(&tree), "workflow worktree missing");
    Ok(tree)
}

pub(super) fn cwd(store: &Store, step: &str) -> Result<String> {
    Ok(load(store, step)?.cwd)
}

pub(crate) fn source(store: &Store, step: &str, cwd: &str) -> Option<String> {
    let tree = load(store, step).ok()?;
    if tree.cwd == cwd { tree.source } else { None }
}

// The service tick is single-threaded. Leave a checkout pending until Git has
// decided its fate so a restart can resume cleanup, even after workflow deletion.
pub(super) async fn settle_one(hub: &Hub) -> Result<()> {
    let next = hub.store.with_immediate(|tx| {
        Ok(tx
            .query_row(
                "SELECT w.step_id,w.tree FROM workflow_worktrees w LEFT JOIN workflow_steps s ON s.id=w.step_id
         WHERE w.settled=0 AND w.tree IS NOT NULL AND (s.id IS NULL OR s.status!='running')
         AND NOT EXISTS(SELECT 1 FROM bots WHERE id='thread-workflow-' || w.step_id) LIMIT 1",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?)
    })?;
    let Some((step, raw)) = next else { return Ok(()) };
    let mut tree: Worktree = serde_json::from_str(&raw)?;
    tree.left = work::settle_worktree(Some(hub), &tree).await;
    let kept = matches!(tree.left, Left::Kept);
    let run = hub.store.with_immediate(|tx| {
        let run = tx
            .query_row("SELECT run_id,workflow_id FROM workflow_steps WHERE id=?1", [&step], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .optional()?;
        if kept && run.is_some() {
            tx.execute(
                "UPDATE workflow_worktrees SET tree=?2,settled=1 WHERE step_id=?1",
                params![step, serde_json::to_string(&tree)?],
            )?;
        } else {
            tx.execute("DELETE FROM workflow_worktrees WHERE step_id=?1", [&step])?;
        }
        Ok(run)
    })?;
    if let Some((id, workflow)) = run {
        hub.emit_workflow(json!({"type":"workflow","change":"run","workflowId":workflow,"runId":id}));
    }
    let outcome = if kept { "kept" } else { "removed" };
    crate::analytics::capture(
        hub,
        crate::analytics::Event::WorkflowWorktree,
        serde_json::Map::from_iter([("outcome".into(), outcome.into())]),
    );
    Ok(())
}

pub(super) fn list(store: &Store, run: &str, shown: &mut [Value]) -> Result<Vec<Value>> {
    store.with_immediate(|tx| {
        let mut query = tx.prepare(
            "SELECT step_id,tree FROM workflow_worktrees WHERE run_id=?1 AND tree IS NOT NULL ORDER BY rowid",
        )?;
        let mut rows = query.query([run])?;
        let mut trees = Vec::new();
        while let Some(row) = rows.next()? {
            let tree: Worktree = serde_json::from_str(&row.get::<_, String>(1)?)?;
            let id: String = row.get(0)?;
            // Only decorate the run view. A later step must still receive the original result.
            if tree.left == Left::Kept
                && let Some(step) = shown.iter_mut().find(|s| s["id"] == id)
            {
                let output = step["output"].as_str().unwrap_or_default();
                step["output"] = json!(format!("{}\n{}\n\n{output}", tree.branch, tree.path));
            }
            trees.push(json!({"stepId":id,"path":tree.path,"branch":tree.branch,"status":tree.left}));
        }
        Ok(trees)
    })
}

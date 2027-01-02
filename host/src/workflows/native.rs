//! Claude owns these runs. Keep observations apart from executable workflows so
//! an observed run can never turn into a script, a trigger or a control target.
mod origin;
use crate::{
    hub::Hub,
    store::{Store, now_ms},
};
use anyhow::{Context as _, Result};
use codync_agent::events::{TaskChange, TaskEnd, TaskKind};
pub(crate) use origin::branch;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(crate) const TABLES: &str = "
CREATE TABLE IF NOT EXISTS native_workflow_runs(
 seq INTEGER PRIMARY KEY AUTOINCREMENT,id TEXT NOT NULL UNIQUE,bot_id TEXT NOT NULL,task TEXT NOT NULL,
 title TEXT NOT NULL,started INTEGER NOT NULL,ended INTEGER,status TEXT NOT NULL,steps TEXT NOT NULL DEFAULT '{}');
CREATE UNIQUE INDEX IF NOT EXISTS native_running ON native_workflow_runs(bot_id,task) WHERE ended IS NULL;
CREATE INDEX IF NOT EXISTS native_owner ON native_workflow_runs(bot_id);";

/// A shim can keep a task alive across restarts. Match both ids before actors start.
pub(crate) fn recover(store: &Store, kept: &std::collections::HashSet<(&str, &str)>) -> Result<()> {
    store.with_immediate(|tx| {
        let mut query = tx.prepare("SELECT id,bot_id,task FROM native_workflow_runs WHERE ended IS NULL")?;
        let lost = query
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let now = now_ms();
        for (id, bot, task) in lost {
            if !kept.contains(&(bot.as_str(), task.as_str())) {
                tx.execute("UPDATE native_workflow_runs SET ended=?1,status='lost' WHERE id=?2", params![now, id])?;
            }
        }
        Ok(())
    })
}

pub(crate) fn finish(hub: &Hub, bot: &str, tasks: &[crate::hub::BackgroundTask], end: TaskEnd) {
    for task in tasks.iter().filter(|task| task.kind == crate::hub::BackgroundKind::Workflow) {
        record(hub, bot, &task.id, &TaskChange::Ended(end), None);
    }
}

pub(crate) fn record(hub: &Hub, bot: &str, task: &str, change: &TaskChange, branch: Option<&str>) {
    if !matches!(
        change,
        TaskChange::Started { kind: TaskKind::Workflow, .. } | TaskChange::Workflow { .. } | TaskChange::Ended(_)
    ) {
        return;
    }
    let result = save(&hub.store, bot, task, change, branch);
    let outcome = match (&result, change) {
        (Err(_), _) => Some("storage"),
        (Ok(Some(_)), TaskChange::Started { .. }) => Some("started"),
        (Ok(Some(_)), TaskChange::Workflow { steps, .. }) => progress_outcome(steps),
        (Ok(Some(_)), TaskChange::Ended(end)) => Some(end.as_str()),
        _ => None,
    };
    let timing = match (&result, change) {
        (Ok(Some(_)), TaskChange::Workflow { steps, .. }) => timing_outcome(steps),
        _ => None,
    };
    let context =
        (outcome == Some("started")).then_some(if branch.is_some() { "branch_known" } else { "branch_unavailable" });
    for outcome in outcome.into_iter().chain(timing).chain(context) {
        crate::analytics::capture(
            hub,
            crate::analytics::Event::NativeWorkflowSeen,
            serde_json::Map::from_iter([("outcome".to_owned(), outcome.into())]),
        );
    }
    match result {
        Ok(Some(id)) => {
            let key = format!("claude:{id}");
            hub.emit_workflow(json!({"type":"workflow","change":"run","workflowId":key,"runId":key}));
        }
        Ok(None) => {}
        Err(e) => tracing::warn!(error = format!("{e:#}"), "failed to record native workflow state"),
    }
}

fn save(store: &Store, bot: &str, task: &str, change: &TaskChange, branch: Option<&str>) -> Result<Option<String>> {
    let now = now_ms();
    store.with_immediate(|tx| {
        if let TaskChange::Started { kind: TaskKind::Workflow, name, .. } = change {
            let id = super::new_id();
            let title: String = name.chars().take(160).collect();
            let added = tx.execute(
                "INSERT INTO native_workflow_runs(id,bot_id,task,title,started,status,branch)
                SELECT ?1,?2,?3,?4,?5,'running',?6 FROM bots WHERE id=?2 AND deleted=0
                ON CONFLICT(bot_id,task) WHERE ended IS NULL DO NOTHING",
                params![id, bot, task, title, now, branch],
            )?;
            return Ok((added == 1).then_some(id));
        }
        let Some(id) = tx
            .query_row(
                "SELECT id FROM native_workflow_runs WHERE bot_id=?1 AND task=?2 AND ended IS NULL",
                params![bot, task],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        else {
            return Ok(None);
        };
        match change {
            TaskChange::Workflow { steps, .. } => {
                let old: String =
                    tx.query_row("SELECT steps FROM native_workflow_runs WHERE id=?1", [&id], |r| r.get(0))?;
                let mut all: BTreeMap<String, Value> = serde_json::from_str(&old)?;
                for row in steps {
                    let Some(index) = row["index"].as_u64() else { continue };
                    let kind = if row["type"] == "workflow_agent" { "agent" } else { "phase" };
                    let key = format!("{kind}:{index:016}");
                    if all.len() < 2048 || all.contains_key(&key) {
                        all.insert(key, row.clone());
                    }
                }
                let data = serde_json::to_string(&all)?;
                if data == old {
                    return Ok(None);
                }
                tx.execute("UPDATE native_workflow_runs SET steps=?2 WHERE id=?1", params![id, data])?;
            }
            TaskChange::Ended(end) => {
                let status = match end {
                    TaskEnd::Completed => "done",
                    other => other.as_str(),
                };
                tx.execute("UPDATE native_workflow_runs SET status=?2,ended=?3 WHERE id=?1", params![id, status, now])?;
            }
            _ => return Ok(None),
        }
        Ok(Some(id))
    })
}

fn summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({"sequence":r.get::<_,i64>(0)?,"id":r.get::<_,String>(1)?,"botId":r.get::<_,String>(2)?,
        "title":r.get::<_,String>(3)?,"startedAt":r.get::<_,i64>(4)?,"endedAt":r.get::<_,Option<i64>>(5)?,
        "status":r.get::<_,String>(6)?,"branch":r.get::<_,Option<String>>(7)?,"source":"claude","readOnly":true}))
}

pub(crate) fn list(store: &Store, before: Option<i64>) -> Result<Value> {
    let mut runs = store.with_immediate(|tx|{
        let mut q=tx.prepare("SELECT seq,id,bot_id,title,started,ended,status,branch FROM native_workflow_runs WHERE seq<?1 ORDER BY seq DESC LIMIT 50")?;
        let runs=q.query_map([before.unwrap_or(i64::MAX)],summary)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(runs)
    })?;
    origin::attach(store, &mut runs)?;
    Ok(json!({"runs":runs}))
}

pub(crate) fn detail(store: &Store, id: &str) -> Result<Value> {
    let mut run = store.with_immediate(|tx| {
        let (mut run, raw) = tx
            .query_row(
                "SELECT seq,id,bot_id,title,started,ended,status,branch,steps FROM native_workflow_runs WHERE id=?1",
                [id],
                |r| Ok((summary(r)?, r.get::<_, String>(8)?)),
            )
            .optional()?
            .context("unknown native workflow run")?;
        let steps: BTreeMap<String, Value> = serde_json::from_str(&raw)?;
        run["updates"] = json!(steps.into_values().collect::<Vec<_>>());
        Ok(run)
    })?;
    origin::attach(store, std::slice::from_mut(&mut run))?;
    Ok(json!({"run":run}))
}

/// A separate namespace lets the list open an observation directly, without
/// turning it into a workflow that could be saved, started or scheduled.
pub(crate) fn include(store: &Store, page: &mut Value) -> Result<()> {
    let native = list(store, None)?;
    let rows = page["workflows"].as_array_mut().context("missing workflow list")?;
    for run in native["runs"].as_array().context("missing observations")? {
        let id = run["id"].as_str().context("missing observation id")?;
        rows.push(json!({
            "id":format!("claude:{id}"),"title":format!("Claude Code · {}",run["title"].as_str().unwrap_or_default()),
            "origin":run["origin"],"branch":run["branch"],"startedAt":run["startedAt"],"workflowTitle":run["title"],
            "enabled":false,"revision":0,"updatedAt":run["endedAt"].as_i64().unwrap_or_else(||run["startedAt"].as_i64().unwrap_or_default()),
            "running":run["endedAt"].is_null().then_some("running"),
            "lastRun":{"number":run["sequence"],"status":run["status"],"endedAt":run["endedAt"]}
        }));
    }
    Ok(())
}

fn progress_outcome(steps: &[Value]) -> Option<&'static str> {
    let row = steps.iter().find(|row| row["type"] == "workflow_agent" && row["state"] == "progress")?;
    Some(if step_status(row["state"].as_str(), true) == "running" {
        "progress_handled"
    } else {
        "progress_interrupted"
    })
}

fn needs_terminal_progress(row: &Value) -> bool {
    row["cached"] != true
        && matches!(step_status(row["state"].as_str(), true), "done" | "failed")
        && row["durationMs"].is_null()
        && row["endedAt"].is_null()
}

fn step_end(row: &Value) -> Option<u64> {
    if row["cached"] == true {
        return None;
    }
    let start = row["startedAt"].as_u64()?;
    let end = row["durationMs"]
        .as_u64()
        .and_then(|ms| start.checked_add(ms))
        .or_else(|| row["endedAt"].as_u64())
        .or_else(|| row["lastProgressAt"].as_u64().filter(|_| needs_terminal_progress(row)))?;
    // Preserve the adapter's exact integer range on clients using JavaScript.
    (start <= end && end <= 9_007_199_254_740_991).then_some(end)
}

fn timing_outcome(steps: &[Value]) -> Option<&'static str> {
    let mut outcome = None;
    for row in steps.iter().filter(|row| row["type"] == "workflow_agent" && needs_terminal_progress(row)) {
        if step_end(row).is_none() {
            return Some("duration_missing");
        }
        outcome = Some("duration_recovered");
    }
    outcome
}

fn step_status(state: Option<&str>, live: bool) -> &'static str {
    match state {
        Some("done" | "completed") => "done",
        Some("failed" | "error") => "failed",
        Some("stopped" | "cancelled" | "canceled") => "stopped",
        Some("lost" | "interrupted") => "lost",
        // Progress snapshots are open-ended. Only a terminal update or run end closes the step.
        _ if live => "running",
        _ => "lost",
    }
}

pub(crate) fn view(store: &Store, id: &str) -> Result<Value> {
    let mut data = detail(store, id)?;
    let run = &mut data["run"];
    let key = format!("claude:{id}");
    run["id"] = json!(key);
    run["workflowId"] = json!(key);
    run["number"] = run["sequence"].clone();
    run["graph"] = json!({"nodes":[],"edges":[],"strokes":[]});
    let updates = run["updates"].take();
    let updates = updates.as_array().context("missing observations")?;
    let phases: BTreeMap<_, _> = updates
        .iter()
        .filter(|r| r["type"] == "workflow_phase")
        .filter_map(|r| Some((r["index"].as_u64()?, r["title"].as_str()?)))
        .collect();
    let mut steps = Vec::new();
    for row in updates.iter().filter(|r| r["type"] == "workflow_agent") {
        let index = row["index"].as_u64().context("missing observed step index")?;
        let step = format!("{key}:{index}");
        let phase = row["phaseTitle"].as_str().or_else(|| phases.get(&row["phaseIndex"].as_u64()?).copied());
        let status = step_status(row["state"].as_str(), run["endedAt"].is_null());
        let name = row["model"].as_str().map_or_else(|| "Claude Code".into(), |m| format!("Claude Code · {m}"));
        let ended = step_end(row);
        steps.push(json!({
            "id":step,"nodeId":step,"requestId":step,"attempt":row["attempt"].as_i64().unwrap_or(1),
            "kind":"agent","status":status,"input":"","passes":1,"truncated":false,"phase":phase,
            "title":row["label"].as_str().unwrap_or("Agent"),"agents":[name],
            "startedAt":row["startedAt"],"endedAt":ended
        }));
    }
    run["steps"] = json!(steps);
    Ok(data)
}

#[cfg(test)]
mod analytics_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn save(store: &Store, bot: &str, task: &str, change: &TaskChange) -> Result<Option<String>> {
        super::save(store, bot, task, change, None)
    }

    #[test]
    fn observed_steps_use_terminal_progress_only_when_duration_is_missing() {
        let db = Store::open(Path::new(":memory:")).unwrap();
        db.save_bot(&serde_json::from_value(json!({"id":"a","name":"a","cwd":"/","backend":"claude"})).unwrap())
            .unwrap();
        let start = TaskChange::Started {
            kind: TaskKind::Workflow,
            name: "Example".into(),
            description: None,
            tool_call: None,
        };
        let id = save(&db, "a", "task", &start).unwrap().unwrap();
        for (mut row, expected) in [
            (json!({"state":"done","startedAt":100,"lastProgressAt":310}), json!(310)),
            (json!({"state":"failed","startedAt":1000,"lastProgressAt":4000}), json!(4000)),
            (json!({"state":"completed","startedAt":100,"lastProgressAt":310}), json!(310)),
            (json!({"state":"error","startedAt":100,"lastProgressAt":320}), json!(320)),
            (json!({"state":"done","startedAt":100,"durationMs":0,"lastProgressAt":320}), json!(100)),
            (json!({"state":"done","startedAt":100,"endedAt":205,"lastProgressAt":320}), json!(205)),
            (json!({"state":"done","startedAt":100,"cached":true,"durationMs":5,"lastProgressAt":110}), Value::Null),
            (json!({"state":"done","startedAt":100,"lastProgressAt":80}), Value::Null),
            (json!({"state":"progress","startedAt":100,"lastProgressAt":320}), Value::Null),
            (json!({"state":"start","queuedAt":100,"lastProgressAt":320}), Value::Null),
            (json!({"state":"done","startedAt":9007199254740991_i64,"durationMs":1}), Value::Null),
        ] {
            row["index"] = json!(1);
            row["type"] = json!("workflow_agent");
            let change = TaskChange::Workflow { activity: None, steps: vec![row.clone()] };
            save(&db, "a", "task", &change).unwrap();
            assert_eq!(view(&db, &id).unwrap()["run"]["steps"][0]["endedAt"], expected, "{row}");
        }
    }

    #[test]
    fn terminal_steps_stay_terminal_while_other_agents_run() {
        let db = Store::open(Path::new(":memory:")).unwrap();
        db.save_bot(&serde_json::from_value(json!({"id":"a","name":"a","cwd":"/","backend":"claude"})).unwrap())
            .unwrap();
        let start = TaskChange::Started {
            kind: TaskKind::Workflow,
            name: "Example".into(),
            description: None,
            tool_call: None,
        };
        let id = save(&db, "a", "task", &start).unwrap().unwrap();
        for (state, expected) in [
            ("done", "done"),
            ("completed", "done"),
            ("failed", "failed"),
            ("error", "failed"),
            ("stopped", "stopped"),
            ("cancelled", "stopped"),
            ("canceled", "stopped"),
            ("lost", "lost"),
            ("interrupted", "lost"),
            ("progress", "running"),
        ] {
            let change = TaskChange::Workflow {
                activity: None,
                steps: vec![json!({"index":1,"type":"workflow_agent","state":state})],
            };
            save(&db, "a", "task", &change).unwrap();
            assert_eq!(view(&db, &id).unwrap()["run"]["steps"][0]["status"], expected, "{state}");
        }
        save(&db, "a", "task", &TaskChange::Ended(TaskEnd::Completed)).unwrap();
        assert_eq!(view(&db, &id).unwrap()["run"]["steps"][0]["status"], "lost");
    }

    #[test]
    fn native_progress_is_read_only_scoped_and_closed_after_restart() {
        let db = Store::open(Path::new(":memory:")).unwrap();
        for id in ["a", "b"] {
            db.save_bot(&serde_json::from_value(json!({"id":id,"name":id,"cwd":"/","backend":"claude"})).unwrap())
                .unwrap();
        }
        let start = TaskChange::Started {
            kind: TaskKind::Workflow,
            name: "Example".into(),
            description: None,
            tool_call: None,
        };
        let id = save(&db, "a", "task", &start).unwrap().unwrap();
        assert_eq!(save(&db, "a", "task", &start).unwrap(), None);
        let other = save(&db, "b", "task", &start).unwrap().unwrap();
        recover(&db, &[("a", "task")].into()).unwrap();
        assert_eq!(detail(&db, &id).unwrap()["run"]["status"], "running");
        assert_eq!(detail(&db, &other).unwrap()["run"]["status"], "lost");
        for state in ["start", "progress", "future", "done"] {
            let change = TaskChange::Workflow {
                activity: None,
                steps: vec![json!({"index":1,"type":"workflow_agent","state":state,"startedAt":1000,"durationMs":87})],
            };
            save(&db, "a", "task", &change).unwrap();
            if state != "done" {
                assert_eq!(view(&db, &id).unwrap()["run"]["steps"][0]["status"], "running", "{state}");
            }
        }
        save(&db, "a", "task", &TaskChange::Ended(TaskEnd::Completed)).unwrap();
        recover(&db, &std::collections::HashSet::new()).unwrap();
        let row = detail(&db, &id).unwrap();
        assert_eq!(row["run"]["status"], "done");
        assert_eq!(row["run"]["readOnly"], true);
        assert_eq!(row["run"]["updates"][0]["state"], "done");
        assert_eq!(detail(&db, &other).unwrap()["run"]["status"], "lost");
        assert!(super::super::store::load(&db, &id).unwrap().is_none());
        let mut page = json!({"workflows":[]});
        include(&db, &mut page).unwrap();
        let observed = view(&db, &id).unwrap();
        assert_eq!(page["workflows"][1]["id"], observed["run"]["id"]);
        assert_eq!(observed["run"]["steps"][0]["status"], "done");
        assert_eq!(observed["run"]["readOnly"], true);
        assert_eq!(observed["run"]["steps"][0]["endedAt"], 1087);
        db.delete_bot("a").unwrap();
        assert!(detail(&db, &id).is_err());
        assert_eq!(list(&db, None).unwrap()["runs"][0]["id"], other);
    }
    use std::path::Path;
}

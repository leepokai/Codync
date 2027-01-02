//! The lock around a sweep and a person's action, and the methods the API calls.

mod drafts;

use super::graph::Problem;
use super::model::{Graph, StepStatus, default_graph};
use super::outline::{self, EditMode};
use super::run;
use super::store::{self, Saved};
use super::{agent, hooks, schedule};
use crate::LockExt;
use crate::hub::Hub;
use crate::store::now_ms;
use anyhow::{Context as _, Result, bail};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::watch;

pub struct Workflows {
    pub(super) hub: std::sync::OnceLock<std::sync::Weak<Hub>>,
    pub(super) children: super::script_live::Pool,
    pub(super) slots: Mutex<super::slots::Queue>,
    pub(super) preparing: Mutex<HashSet<String>>,
    gate: Mutex<()>,
    /// Runs whose script replay is in progress. A second replay waits, then runs.
    replaying: Mutex<HashSet<String>>,
    // Dispatch can fail while the run holds both its replay claim and the service gate.
    pub(super) dispatch_failures: Mutex<HashSet<String>>,
    hooks: watch::Sender<u64>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Default for Workflows {
    fn default() -> Self {
        Self {
            hub: std::sync::OnceLock::new(),
            children: super::script_live::Pool::default(),
            slots: Mutex::default(),
            preparing: Mutex::default(),
            gate: Mutex::new(()),
            replaying: Mutex::new(HashSet::new()),
            dispatch_failures: Mutex::new(HashSet::new()),
            hooks: watch::channel(0).0,
            task: Mutex::new(None),
        }
    }
}

impl Workflows {
    pub fn subscribe_hooks(&self) -> watch::Receiver<u64> {
        self.hooks.subscribe()
    }

    pub(crate) fn enter(&self) -> MutexGuard<'_, ()> {
        self.gate.locked()
    }

    /// `true` when this call owns the run's replay. A replay already in progress returns `false`.
    pub(crate) fn claim_replay(&self, run_id: &str) -> bool {
        self.replaying.locked().insert(run_id.to_owned())
    }

    pub(crate) fn release_replay(&self, run_id: &str) {
        self.replaying.locked().remove(run_id);
    }

    pub fn keeps_awake(store: &crate::store::Store) -> bool {
        schedule::keeps_awake(store)
    }

    pub fn create(
        &self,
        hub: &Hub,
        title: &str,
        graph: Option<Graph>,
        script: Option<&str>,
        triggers: Option<Graph>,
        owner: Option<&str>,
    ) -> Result<Value> {
        let _gate = self.gate.locked();
        let mut graph = graph.unwrap_or_else(default_graph);
        if let Some(triggers) = triggers {
            graph.set_triggers(triggers.nodes);
        }
        let created = store::create(&hub.store, title, Some(graph), script, owner);
        count_created(hub, &created);
        if script.is_some() {
            count_script(hub, created.as_ref().map(|_| "created"));
        }
        let id = created.inspect_err(|error| count_refusal(hub, script, error))?;
        self.changed();
        emit(hub, "graph", &id, &json!({}));
        detail(hub, &id, false)
    }

    pub fn save(&self, hub: &Hub, id: &str, base: i64, graph: &Graph) -> Result<Value> {
        let _gate = self.gate.locked();
        match store::save(&hub.store, id, base, graph)? {
            Saved::Conflict => {
                Ok(json!({"ok": false, "conflict": true, "workflow": detail(hub, id, false)?["workflow"]}))
            }
            Saved::Ok { revision, .. } => {
                self.changed();
                emit(hub, "graph", id, &json!({}));
                let workflow = detail(hub, id, false)?["workflow"].clone();
                Ok(json!({"ok": true, "revision": revision, "workflow": workflow}))
            }
            Saved::Unchanged { revision } => {
                let workflow = detail(hub, id, false)?["workflow"].clone();
                Ok(json!({"ok": true, "revision": revision, "workflow": workflow}))
            }
        }
    }

    pub fn save_script(
        &self,
        hub: &Hub,
        id: &str,
        base: i64,
        script: Option<&str>,
        triggers: Option<&Graph>,
    ) -> Result<Value> {
        let _gate = self.gate.locked();
        let saved = store::save_script(&hub.store, id, base, script, triggers);
        if script.is_some() {
            count_script(
                hub,
                saved.as_ref().map(|saved| match saved {
                    Saved::Ok { .. } => "saved",
                    Saved::Conflict => "conflict",
                    Saved::Unchanged { .. } => "unchanged",
                }),
            );
        }
        match saved.inspect_err(|error| count_refusal(hub, script, error))? {
            Saved::Conflict => {
                Ok(json!({"ok": false, "conflict": true, "workflow": detail(hub, id, false)?["workflow"]}))
            }
            Saved::Ok { revision, left } => {
                if let Some(problem) = left {
                    count_problem(hub, problem);
                }
                self.changed();
                emit(hub, "graph", id, &json!({}));
                Ok(json!({"ok": true, "revision": revision, "workflow": detail(hub, id, false)?["workflow"]}))
            }
            Saved::Unchanged { revision } => {
                Ok(json!({"ok": true, "revision": revision, "workflow": detail(hub, id, false)?["workflow"]}))
            }
        }
    }

    pub fn move_file(&self, hub: &Hub, id: &str, base: i64, to: Option<&str>) -> Result<Value> {
        let _gate = self.gate.locked();
        let moved = super::definitions::location::transfer(&hub.store, id, base, to);
        let outcome = match &moved {
            Ok(_) if to.is_some() => "linked",
            Ok(_) => "local",
            Err(error) if error.is::<std::io::Error>() => "io",
            Err(_) => "refused",
        };
        let props = serde_json::Map::from_iter([("outcome".to_owned(), outcome.into())]);
        crate::analytics::capture(hub, crate::analytics::Event::WorkflowFileMoved, props);
        let answer = moved?;
        self.changed();
        hub.update_keep_awake();
        emit(hub, "graph", id, &json!({}));
        Ok(answer)
    }

    pub fn project_file(&self, hub: &Hub, root: &str, file: &str, digest: Option<&str>) -> Result<Value> {
        let _gate = self.gate.locked();
        let result = super::definitions::project::review(&hub.store, root, file, digest);
        let outcome = match &result {
            Ok(_) if digest.is_some() => "approved",
            Ok(_) => "preview",
            Err(e) if e.is::<std::io::Error>() => "io",
            Err(_) => "refused",
        };
        let props = serde_json::Map::from_iter([("outcome".to_owned(), outcome.into())]);
        crate::analytics::capture(hub, crate::analytics::Event::WorkflowProjectReviewed, props);
        let answer = result?;
        if let Some(id) = answer["id"].as_str() {
            self.changed();
            emit(hub, "graph", id, &json!({}));
        }
        Ok(answer)
    }

    pub fn review_file(&self, hub: &Hub, id: &str, approval: Option<(&str, i64)>) -> Result<Value> {
        let _gate = self.gate.locked();
        let answer = store::review_file(&hub.store, id, approval)?;
        if approval.is_some() {
            self.changed();
            emit(hub, "graph", id, &json!({}));
        }
        Ok(answer)
    }

    pub fn set_enabled(&self, hub: &Hub, id: &str, enabled: bool) -> Result<Value> {
        let _gate = self.gate.locked();
        store::set_enabled(&hub.store, id, enabled)?;
        self.changed();
        emit(hub, "enabled", id, &json!({"enabled": enabled}));
        hub.update_keep_awake();
        Ok(json!({"workflow": summary(hub, id)?}))
    }

    pub fn rename(&self, hub: &Hub, id: &str, title: &str) -> Result<Value> {
        let _gate = self.gate.locked();
        store::rename(&hub.store, id, title)?;
        emit(hub, "graph", id, &json!({}));
        Ok(json!({"workflow": summary(hub, id)?}))
    }

    pub fn remove(&self, hub: &Hub, id: &str) -> Result<Value> {
        let _gate = self.gate.locked();
        while let Some(run_id) = run::open_run(&hub.store, id)? {
            stop_locked(hub, &run_id)?;
        }
        // A canvas step can run without a run. Keep its reservation if deletion rolls back.
        let agents = running_agents(hub, None, id)?;
        super::results::before_removal(hub, id)?;
        store::remove(&hub.store, id)?;
        stop_agents(hub, agents);
        self.changed();
        emit(hub, "deleted", id, &json!({}));
        Ok(json!({}))
    }

    pub fn stop_run(&self, hub: &Hub, run_id: &str) -> Result<Value> {
        let _gate = self.gate.locked();
        stop_locked(hub, run_id)?;
        Ok(json!({}))
    }

    pub fn decide(&self, hub: &Hub, step_id: &str, approved: bool) -> Result<Value> {
        let replay = {
            let _gate = self.gate.locked();
            let replay = decide_locked(hub, step_id, approved)?;
            if let Err(error) = super::cards::sync(hub) {
                tracing::warn!(error = format!("{error:#}"), "could not settle workflow cards");
            }
            replay
        };
        if let Some(run_id) = replay {
            super::script_run::replay(hub, &run_id)?;
        }
        Ok(json!({}))
    }

    pub fn workflow(&self, hub: &Hub, id: &str, reveal: bool) -> Result<Value> {
        let _gate = self.gate.locked();
        detail(hub, id, reveal)
    }

    pub fn list(&self, hub: &Hub) -> Result<Value> {
        let _gate = self.gate.locked();
        let mut workflows = store::list(&hub.store)?;
        workflows.retain(|row| !row.is_null());
        hub.store.with_immediate(|tx| {
            let mut triggers = tx.prepare(
                "SELECT DISTINCT kind FROM workflow_triggers WHERE workflow_id=?1
                 ORDER BY CASE kind WHEN 'schedule' THEN 0 WHEN 'webhook' THEN 1 ELSE 2 END",
            )?;
            for row in &mut workflows {
                let id = row["id"].as_str().context("missing workflow id")?;
                let kinds =
                    triggers.query_map([id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                row["location"] = super::definitions::location::describe(tx, id)?;
                row["triggerKinds"] = json!(kinds);
            }
            Ok(())
        })?;
        Ok(json!({"workflows": workflows}))
    }

    pub fn versions(&self, hub: &Hub, id: &str) -> Result<Value> {
        let _gate = self.gate.locked();
        Ok(json!({"versions": store::versions(&hub.store, id)?}))
    }

    pub fn version(&self, hub: &Hub, id: &str, version: &str) -> Result<Value> {
        let _gate = self.gate.locked();
        Ok(json!({"graph": store::version_graph(&hub.store, id, version)?}))
    }

    pub fn runs(
        &self,
        hub: &Hub,
        id: &str,
        limit: i64,
        before_at: Option<i64>,
        before_id: Option<&str>,
    ) -> Result<Value> {
        let _gate = self.gate.locked();
        run::runs_page(&hub.store, id, limit, before_at, before_id)
    }

    pub fn run(&self, hub: &Hub, run_id: &str) -> Result<Value> {
        let _gate = self.gate.locked();
        run::run_detail(hub, run_id)
    }

    pub fn rotate(&self, hub: &Hub, id: &str, node: &str) -> Result<Value> {
        let _gate = self.gate.locked();
        let secret = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        let changed = hub.store.with_immediate(|tx| {
            Ok(tx.execute("UPDATE workflow_webhook_secrets SET secret = ?3, updated_at = ?4 WHERE workflow_id = ?1 AND node_id = ?2", params![id, node, secret, now_ms()])?)
        })?;
        if changed == 0 {
            bail!("This step has no webhook");
        }
        self.changed();
        Ok(json!({"secret": secret}))
    }

    pub fn run_step(&self, hub: &Hub, id: &str, node: &str, request: &str) -> Result<Value> {
        let _gate = self.gate.locked();
        run::run_solo(hub, id, node, request)
    }

    /// Page only the requested step's history, never the executor's own chat.
    pub fn transcript(&self, hub: &Hub, step: &str, before: Option<i64>) -> Result<Value> {
        let _gate = self.enter();
        let exists = hub.store.with_immediate(|tx| {
            Ok(tx.prepare("SELECT 1 FROM workflow_steps WHERE id=?1 AND kind='agent'")?.exists([step])?)
        })?;
        if !exists {
            bail!("This step was deleted");
        }
        let lane = agent::transcript(step);
        let mut entries = hub.store.history(&lane.chat, before.unwrap_or(i64::MAX), 51)?;
        let more = entries.len() > 50;
        if more {
            entries.remove(0);
        }
        let before = entries.first().filter(|_| more).map(|e| e.seq);
        let lines: Vec<_> = entries
            .iter()
            .filter_map(|entry| {
                let data = &entry.data;
                ["text", "title", "name"].iter().find_map(|key| data[*key].as_str().filter(|s| !s.trim().is_empty()))
            })
            .collect();
        Ok(json!({"entries":entries,"text":lines.join("\n\n"),"before":before}))
    }

    pub fn step(&self, hub: &Hub, step_id: &str) -> Result<Value> {
        let _gate = self.gate.locked();
        run::step_value(hub, step_id)
    }

    pub fn stop_step(&self, hub: &Hub, step_id: &str) -> Result<Value> {
        let _gate = self.gate.locked();
        run::stop_one(hub, step_id)?;
        Ok(json!({}))
    }

    pub fn finish(
        &self,
        hub: &Hub,
        step_id: &str,
        output: Option<&str>,
        error: Option<&str>,
        stopped: bool,
        usage: Option<super::Usage<'_>>,
    ) -> bool {
        let settled = {
            let _gate = self.gate.locked();
            agent::settle(hub, step_id, output, error, stopped, usage)
        };
        match settled {
            Ok(settled) => {
                if let Some(run_id) = settled.replay
                    && let Err(error) = super::script_run::replay(hub, &run_id)
                {
                    tracing::warn!(step = step_id, error = format!("{error:#}"), "couldn't replay a workflow script");
                }
                settled.keep
            }
            Err(error) => {
                tracing::warn!(step = step_id, error = format!("{error:#}"), "couldn't settle a workflow step");
                false
            }
        }
    }

    pub(crate) fn changed(&self) {
        self.hooks.send_modify(|n| *n = n.saturating_add(1));
    }
}

fn running_agents(hub: &Hub, run: Option<&str>, workflow: &str) -> Result<Vec<(String, String)>> {
    hub.store.with_immediate(|tx| {
        let mut st = tx.prepare(
            "SELECT bot_id, id FROM workflow_steps WHERE workflow_id = ?1 AND run_id IS ?2
            AND status = 'running' AND kind = 'agent' AND bot_id IS NOT NULL",
        )?;
        let rows = st.query_map(params![workflow, run], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

fn stop_agents(hub: &Hub, agents: Vec<(String, String)>) {
    for (bot, step) in agents {
        super::slots::release(hub, &step);
        if let Err(error) = hub.send_cmd(&bot, crate::agent::bot::Cmd::WorkflowStop { step_id: step }) {
            tracing::warn!(bot, error = format!("{error:#}"), "workflow actor already unavailable during stop");
        }
    }
}

fn stop_locked(hub: &Hub, run_id: &str) -> Result<()> {
    hub.workflows.children.forget(run_id);
    let workflow: Option<String> = hub.store.with_immediate(|tx| {
        tx.execute("UPDATE workflow_runs SET status = 'stopping', updated_at = ?2 WHERE id = ?1 AND status IN ('running','approval')", params![run_id, now_ms()])?;
        tx.query_row("SELECT workflow_id FROM workflow_runs WHERE id = ?1", [run_id], |r| r.get(0)).optional().map_err(anyhow::Error::from)
    })?;
    let Some(workflow) = workflow else { bail!("This run was deleted") };
    stop_agents(hub, running_agents(hub, Some(run_id), &workflow)?);
    let effects = run::advance(hub, run_id)?;
    run::dispatch_agents(hub, &effects);
    run::dispatch_pushes(hub, &effects);
    emit_run(hub, &workflow, run_id);
    Ok(())
}

pub fn start(hub: &Arc<Hub>) {
    hub.workflows.hub.get_or_init(|| Arc::downgrade(hub));
    let running = hub.clone();
    let task = tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        if let Err(error) = recover(&running) {
            tracing::warn!(error = format!("{error:#}"), "couldn't resume workflows");
        }
        loop {
            tick.tick().await;
            running.workflows.children.expire();
            if let Err(error) = super::isolation::settle_one(&running).await {
                tracing::warn!(error = format!("{error:#}"), "could not settle a workflow worktree");
            }
            if let Err(error) = super::results::deliver(&running) {
                tracing::warn!(error = format!("{error:#}"), "could not deliver workflow results");
            }
            {
                let _gate = running.workflows.enter();
                if let Err(error) = super::cards::sync(&running) {
                    tracing::warn!(error = format!("{error:#}"), "could not refresh workflow cards");
                }
                if let Err(error) = super::worker::reap(&running) {
                    tracing::warn!(error = format!("{error:#}"), "could not close a workflow worker");
                }
                if let Err(error) = super::slots::dispatch(&running) {
                    tracing::warn!(error = format!("{error:#}"), "couldn't dispatch workflow steps");
                }
            }
            if let Err(error) = super::script_journal::wake_runs(&running) {
                tracing::warn!(error = format!("{error:#}"), "workflow recovery");
            }
            if let Err(error) = schedule::tick(&running) {
                tracing::warn!(error = format!("{error:#}"), "workflow schedule");
            }
        }
    });
    *hub.workflows.task.locked() = Some(task);
}

fn decide_locked(hub: &Hub, step_id: &str, approved: bool) -> Result<Option<String>> {
    let now = now_ms();
    let placed: Option<(Option<String>, String, Option<StepStatus>)> = hub.store.with_immediate(|tx| {
        let Some((run_id, workflow, status)) = tx
            .query_row("SELECT run_id, workflow_id, status FROM workflow_steps WHERE id = ?1", [step_id], |r| {
                Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
            })
            .optional()?
        else {
            return Ok(None);
        };
        let status = StepStatus::parse(&status);
        if status == Some(StepStatus::Approval) {
            if approved {
                tx.execute(
                    "UPDATE workflow_steps SET status = 'done', output = input, ended_at = ?2, updated_at = ?2 WHERE id = ?1",
                    params![step_id, now],
                )?;
            } else if run_id.is_none() {
                tx.execute(
                    "UPDATE workflow_steps SET status = 'stopped', ended_at = ?2, updated_at = ?2 WHERE id = ?1",
                    params![step_id, now],
                )?;
            }
        }
        Ok(Some((run_id, workflow, status)))
    })?;
    let Some((run_id, workflow, status)) = placed else { bail!("This step was deleted") };
    // Only a step still waiting takes an answer: a late one (a second device, a stale card) changes nothing, except
    // that approving an approved step moves its run on again, so an approval whose follow-up failed can be resent.
    let waiting = status == Some(StepStatus::Approval);
    if !waiting || run_id.is_none() {
        run::emit_step(hub, &workflow, run_id.as_deref(), step_id);
    }
    let resent = approved && status == Some(StepStatus::Done);
    let Some(run_id) = run_id.filter(|_| waiting || resent) else { return Ok(None) };
    if !approved {
        stop_locked(hub, &run_id)?;
        return Ok(None);
    }
    if super::script_run::is_script_run(&hub.store, &run_id) {
        return Ok(Some(run_id));
    }
    let effects = run::advance(hub, &run_id)?;
    run::dispatch_agents(hub, &effects);
    run::dispatch_pushes(hub, &effects);
    Ok(None)
}

fn recover(hub: &Arc<Hub>) -> Result<()> {
    let scripts = {
        let _gate = hub.workflows.gate.locked();
        let runs = hub.store.with_immediate(|tx| {
            let mut st =
                tx.prepare("SELECT id FROM workflow_runs WHERE status IN ('running','approval','stopping')")?;
            let rows = st.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })?;
        let mut scripts = Vec::new();
        for run_id in runs {
            let exec: String = hub.store.with_immediate(|tx| {
                Ok(tx
                    .query_row("SELECT COALESCE(exec, 'graph') FROM workflow_runs WHERE id = ?1", [&run_id], |r| {
                        r.get(0)
                    })
                    .optional()?
                    .unwrap_or_else(|| "graph".into()))
            })?;
            if exec == "script" {
                scripts.push(run_id);
                continue;
            }
            let effects = run::advance(hub, &run_id)?;
            run::dispatch_pushes(hub, &effects);
            let started = effects.agents.clone();
            run::dispatch_agents(hub, &run::Effects { agents: started.clone(), pushes: Vec::new() });
            scripts.extend(resume_open(hub, Some(&run_id), &started)?);
        }
        scripts.extend(resume_open(hub, None, &[])?);
        scripts
    };
    for run_id in scripts {
        super::script_run::replay(hub, &run_id)?;
        let resumed = {
            let _gate = hub.workflows.enter();
            resume_open(hub, Some(&run_id), &[])?
        };
        for again in resumed {
            super::script_run::replay(hub, &again)?;
        }
    }
    Ok(())
}

/// `run_id` None: the steps run on their own ("Run this step"), outside any run.
fn resume_open(hub: &Hub, run_id: Option<&str>, started: &[(String, String)]) -> Result<Vec<String>> {
    let open = hub.store.with_immediate(|tx| {
        let mut st = tx.prepare(
            "SELECT id, COALESCE(bot_id, ''), started_at FROM workflow_steps WHERE run_id IS ?1 AND kind = 'agent' AND status = 'running' ORDER BY rowid",
        )?;
        let rows = st
            .query_map([run_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<i64>>(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })?;
    let mut replay = Vec::new();
    let mut resume = Vec::new();
    for (step, bot, began) in open {
        if bot.is_empty() || started.iter().any(|(_, id)| id == &step) {
            continue;
        }
        let slot = agent::session_slot(&step);
        let key = crate::store::run_session_key(&bot, &slot);
        if began.is_some() && hub.store.kv_get(&key).is_none() {
            if let Ok(settled) = agent::settle(hub, &step, None, Some("interrupted"), false, None)
                && let Some(run_id) = settled.replay
            {
                replay.push(run_id);
            }
        } else {
            resume.push((bot, step));
        }
    }
    super::slots::enqueue(hub, &resume)?;
    Ok(replay)
}

fn emit(hub: &Hub, change: &str, workflow: &str, extra: &Value) {
    let mut body = json!({"type": "workflow", "change": change, "workflowId": workflow, "runId": Value::Null});
    if let (Some(obj), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            obj.insert(key.clone(), value.clone());
        }
    }
    hub.emit_workflow(body);
}

fn emit_run(hub: &Hub, workflow: &str, run_id: &str) {
    hub.emit_workflow(json!({"type": "workflow", "change": "run", "workflowId": workflow, "runId": run_id}));
}

fn count_created(hub: &Hub, created: &Result<String>) {
    let outcome = match created {
        Ok(_) => "saved",
        Err(error) if error.is::<std::io::Error>() => "io",
        Err(_) => "refused",
    };
    let props = serde_json::Map::from_iter([("outcome".to_owned(), outcome.into())]);
    crate::analytics::capture(hub, crate::analytics::Event::WorkflowFileCreated, props);
}

fn summary(hub: &Hub, id: &str) -> Result<Value> {
    hub.store.with_immediate(|tx| {
        let mut row = store::metadata(tx, id)?.context("This workflow was deleted")?;
        row["location"] = super::definitions::location::describe(tx, id)?;
        Ok(row)
    })
}

fn count_script(hub: &Hub, result: Result<&'static str, &anyhow::Error>) {
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(error) if error.is::<std::io::Error>() => "io",
        Err(_) => "refused",
    };
    let props = serde_json::Map::from_iter([("outcome".to_owned(), outcome.into())]);
    crate::analytics::capture(hub, crate::analytics::Event::WorkflowScriptSubmitted, props);
}

/// Counts a script the host didn't take, by the kind of its problem only.
pub(super) fn count_refusal(hub: &Hub, script: Option<&str>, error: &anyhow::Error) {
    if script.is_some() {
        count_problem(hub, error.downcast_ref::<Problem>().map_or("other", |problem| problem.kind));
    }
}

fn count_problem(hub: &Hub, problem: &'static str) {
    let props = serde_json::Map::from_iter([("problem".to_owned(), problem.into())]);
    crate::analytics::capture(hub, crate::analytics::Event::WorkflowScriptSaveFailed, props);
}

fn detail(hub: &Hub, id: &str, reveal: bool) -> Result<Value> {
    let Some((mut summary, graph)) = store::load(&hub.store, id)? else { bail!("This workflow was deleted") };
    let mode = outline::edit_mode(&graph, summary["source"].as_str().unwrap_or("graph"));
    if mode != EditMode::Script {
        let [title, stored] = ["title", "script"].map(|key| summary[key].as_str().unwrap_or(""));
        summary["script"] =
            json!(super::script::current(crate::workflows::executor::known_harness, title, &graph, stored));
    }
    summary["location"] = hub.store.with_immediate(|tx| super::definitions::location::describe(tx, id))?;
    summary["graph"] = serde_json::to_value(&graph)?;
    summary["editMode"] = json!(match mode {
        EditMode::Outline => "outline",
        EditMode::Fields => "fields",
        EditMode::Script => "script",
        EditMode::ReadOnly => "readOnly",
    });
    let (phases, preview) = super::script::presentation(
        crate::workflows::executor::known_harness,
        summary["script"].as_str().unwrap_or(""),
    );
    summary["phases"] = json!(phases);
    if mode == EditMode::Script {
        if !preview.is_empty() {
            summary["preview"] = serde_json::to_value(super::script::preview_layout(&graph, &preview))?;
        }
        let outcome = if preview.is_empty() {
            "invalid"
        } else if preview.iter().any(|row| row["kind"] == "runtime") {
            "partial"
        } else {
            "shown"
        };
        let props = serde_json::Map::from_iter([("outcome".to_owned(), outcome.into())]);
        crate::analytics::capture(hub, crate::analytics::Event::WorkflowScriptPreview, props);
    }
    let public = crate::remote::cloud::codync_url(hub)
        .ok()
        .map(|base| format!("{}/v1/hooks/{}", base.trim_end_matches('/'), hub.identity.computer_id()));
    summary["webhooks"] =
        json!(hooks::reveal(&hub.store, id, reveal, &format!("http://127.0.0.1:{}", hub.port), public.as_deref(),)?);
    Ok(json!({"workflow": summary}))
}

/// Restores a saved graph. The current one is kept as a `restore` version first.
pub fn restore(workflows: &Workflows, hub: &Hub, id: &str, version: &str) -> Result<Value> {
    let _gate = workflows.gate.locked();
    let saved = store::version_snapshot(&hub.store, id, version)?;
    let Some((summary, _)) = store::load(&hub.store, id)? else { bail!("This workflow was deleted") };
    let revision = summary["revision"].as_i64().unwrap_or(0);
    match store::restore_saved(&hub.store, id, revision, &saved.graph, &saved.script, &saved.source) {
        Ok(Saved::Ok { .. }) => {
            workflows.changed();
            emit(hub, "graph", id, &json!({}));
            detail(hub, id, false)
        }
        Ok(Saved::Conflict | Saved::Unchanged { .. }) => bail!("This workflow was edited somewhere else"),
        Err(error) => Err(error),
    }
}

/// Starts a run by hand (the app, a tool, a team).
pub fn start_run(hub: &Hub, id: &str, request: &str, from: Option<&str>, input: &str) -> Result<Value> {
    start_with(hub, id, request, from, run::Input::Text(input))
}

pub fn start_request(hub: &Hub, id: &str, request: &str, from: Option<&str>, params: &Value) -> Result<Value> {
    let input = run::Input::Request(params);
    start_with(hub, id, request, from, input)
}

pub(super) fn start_with(
    hub: &Hub,
    id: &str,
    request: &str,
    from: Option<&str>,
    input: run::Input<'_>,
) -> Result<Value> {
    // `run::start` takes the gate itself and drops it before a script replay.
    let detail = run::start(hub, id, request, from, super::model::RunSource::Manual, input, None)?;
    emit_run(hub, id, detail["run"]["id"].as_str().unwrap_or(""));
    Ok(detail)
}

pub fn clear_bot(hub: &Hub, bot: &str) {
    match store::clear_bot(&hub.store, bot) {
        Ok(ids) => {
            for id in ids {
                emit(hub, "graph", &id, &json!({}));
            }
        }
        Err(error) => tracing::warn!(error = format!("{error:#}"), "could not clear workflow steps for a deleted bot"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::script::fixtures::{body, canvas};
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn a_script_save_that_is_refused_or_leaves_the_canvas_is_counted_without_its_words() {
        let sent = crate::analytics::tests::queued(|hub| {
            let shown = r#"await output({ target: "notify", text: p });"#;
            let with_condition = body(&format!(r#"const p = "secret"; if (match(p, "secret")) {{ {shown} }}"#));
            let without = body(&format!(r#"const p = "secret"; {shown}"#));
            let dynamic = body(&format!(r#"const p = "secret"; if (p.length > 3) {{ {shown} }}"#));
            let too_long = body(&format!(r#"const p = "{}"; {shown}"#, "secret".repeat(5_000)));

            let made = hub.workflows.create(hub, "secret", None, Some(&with_condition), None, None).unwrap();
            let id = made["workflow"]["id"].as_str().unwrap();
            let save = |base, script: &str| hub.workflows.save_script(hub, id, base, Some(script), None);
            assert!(hub.workflows.create(hub, "secret", None, Some(&too_long), None, None).is_err());
            assert!(save(1, "secret").is_err());
            assert!(save(1, &body("secret();")).is_err());
            save(1, &dynamic).unwrap();
            // Off the canvas already: there is nothing more to lose.
            save(2, &format!("{dynamic}\n")).unwrap();
            save(3, &without).unwrap();
            save(4, &dynamic).unwrap();
        });
        let outcomes: Vec<_> = sent
            .iter()
            .filter(|e| e["event"] == "workflow_script_submitted")
            .map(|e| e["properties"]["outcome"].as_str().unwrap())
            .collect();
        assert_eq!(outcomes, ["created", "refused", "refused", "refused", "saved", "saved", "saved", "saved"]);
        let failed = sent.iter().filter(|e| e["event"] == "workflow_script_save_failed");
        let problems: Vec<_> = failed.map(|e| e["properties"]["problem"].as_str().unwrap_or("")).collect();
        assert_eq!(problems, ["limit", "other", "unavailable", "condition_left_canvas", "left_canvas"]);
        assert!(!format!("{sent:?}").contains("secret"), "{sent:?}");
    }

    #[test]
    fn a_canvas_stored_with_a_script_that_said_less_keeps_everything_through_a_script_save() {
        crate::analytics::tests::queued(|hub| {
            let bot = json!({"id": "a", "name": "A", "backend": "claude", "cwd": "/nowhere"});
            hub.store.save_bot(&serde_json::from_value(bot).unwrap()).unwrap();
            // Each canvas with the statements 2.64 wrote for it.
            for (written, stored) in [
                (
                    "t>c c.yes>p p>o c.no>o",
                    r#"  // @node c
  let step1;
  if (args.input.includes("ship")) {
  // @node p
  await approval("Ship?")
  } else {
  }
  // @node o
  await output({ target: "notify", text: "" })"#,
                ),
                (
                    "t>c c.yes>d d.yes>o",
                    r#"  // @node o
  await output({ target: "notify", text: "" })"#,
                ),
                (
                    "t>a m>a a>p p>o",
                    r#"  // @node m
  const step1 = "Be brief."
  // @node a
  const step2 = await agent("Input 1:\n" + args.input + "\n\n" + "Input 2:\n" + step1, { bot: "a", required: true, label: "Do it." })
  // @node p
  await approval("Ship?")
  // @node o
  await output({ target: "notify", text: "" })"#,
                ),
            ] {
                let drawn = canvas(written);
                let id = stored_with(hub, &drawn, stored);
                let edited = format!("{}\n", shown(hub, &id));
                let saved = hub.workflows.save_script(hub, &id, 1, Some(&edited), None).unwrap();
                let saved: Graph = serde_json::from_value(saved["workflow"]["graph"].clone()).unwrap();
                assert_eq!(parts(&saved), parts(&drawn), "{edited}");
            }
        });
    }

    #[test]
    fn a_script_someone_wrote_is_shown_as_they_wrote_it() {
        crate::analytics::tests::queued(|hub| {
            for (written, own) in [
                // 2.64 gave the output the prompt twice.
                (
                    "m>c c.yes>o m>o",
                    r#"const p = "Be brief."; if (match(p, "ship")) { await output({ target: "notify", text: p }); }"#,
                ),
                // 2.64 left the returned call off the canvas.
                (
                    "m>o",
                    r#"const p = "Be brief."; await output({ target: "notify", text: p }); return agent(p, { bot: "a", required: true });"#,
                ),
            ] {
                let id = stored_with(hub, &canvas(written), own);
                assert_eq!(shown(hub, &id), body(own));
            }
        });
    }

    /// Every step with its settings, and every line.
    fn parts(graph: &Graph) -> BTreeSet<String> {
        let steps = graph.nodes.iter().map(|node| format!("{}: {}", node.id, json!(node.fields)));
        steps.chain(graph.edges.iter().map(|edge| edge.id.clone())).collect()
    }

    /// A workflow with this canvas whose stored script runs `statements`.
    fn stored_with(hub: &Hub, graph: &Graph, statements: &str) -> String {
        let made = hub.workflows.create(hub, "N", Some(graph.clone()), None, None, None).unwrap();
        let id = made["workflow"]["id"].as_str().unwrap().to_owned();
        let script = body(statements);
        hub.store
            .with_immediate(|tx| {
                super::super::definitions::write(
                    tx,
                    &id,
                    &super::super::definitions::Definition { graph: graph.clone(), script, source: "graph".into() },
                )
            })
            .unwrap();
        id
    }

    fn shown(hub: &Hub, id: &str) -> String {
        hub.workflows.workflow(hub, id, false).unwrap()["workflow"]["script"].as_str().unwrap().to_owned()
    }
}

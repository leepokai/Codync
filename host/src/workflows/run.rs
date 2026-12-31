//! One run: a snapshot of the graph, then steps until only a bot or a person is left.

use super::graph::BotState;
use super::graph::loop_edges;
use super::limits::{MAX_RUN_PAGE, MAX_STEPS, MAX_TEXT};
use super::model::{Branch, Graph, Node, NodeKind, OutputTarget, RunSource, RunStatus, StepStatus, field_str, new_id};
use super::store;
use super::walk::{self, Action, Recorded};
use crate::LockExt;
use crate::hub::Hub;
use crate::remote::push::{AlertKind, Words, WorkflowLink};
use crate::store::{EntryKind, Lane, Store, now_ms, run_session_key};
use anyhow::{Context as _, Result, bail};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub struct Effects {
    pub agents: Vec<(String, String)>,
    pub pushes: Vec<Push>,
}

pub struct Push {
    pub bot: String,
    pub title: String,
    pub body: String,
    /// Codync says `body`, not a bot or the person who made the workflow.
    pub ours: bool,
    pub kind: AlertKind,
    pub workflow: String,
    pub run: Option<String>,
    pub step: String,
}

fn runnable(store: &Store, id: &str) -> Result<(Value, Graph)> {
    let Some((summary, graph)) = store::load(store, id)? else { bail!("This workflow was deleted") };
    if let Some(problem) = summary["fileProblem"].as_str() {
        bail!("{problem}");
    }
    Ok((summary, graph))
}

enum Begun {
    Graph(Value),
    Script(String),
}

#[derive(Clone, Copy)]
pub(super) enum Input<'a> {
    Text(&'a str),
    Request(&'a Value),
    Chat(&'a Value),
    Reviewed(&'a Value),
}

fn allows_overlap(source: RunSource, definition: Option<&str>) -> bool {
    source == RunSource::Manual && definition == Some("script")
}

pub(super) fn start(
    hub: &Hub,
    id: &str,
    request: &str,
    from: Option<&str>,
    source: RunSource,
    input: Input<'_>,
    scheduled_for: Option<i64>,
) -> Result<Value> {
    let key = match source {
        RunSource::Manual => format!("manual:{request}"),
        RunSource::Schedule => format!("schedule:{}:{}", from.unwrap_or(""), scheduled_for.unwrap_or(0)),
        RunSource::Webhook => format!("webhook:{}:{request}", from.unwrap_or("")),
    };
    let begun = {
        // Held for the check and the insert. A script replay runs after this guard drops.
        let _gate = hub.workflows.enter();
        if let Some(existing) = find_key(&hub.store, id, &key)? {
            return run_detail(hub, &existing);
        }
        let (summary, graph) = runnable(&hub.store, id)?;
        if source == RunSource::Schedule && !scheduled_trigger(&graph, from) {
            bail!("This trigger is no longer on a schedule");
        }
        if !can_start(&graph, summary["source"].as_str() == Some("script"), source) {
            bail!("Add a trigger first");
        }
        let enabled = summary["enabled"].as_bool().unwrap_or(false);
        if !enabled && source != RunSource::Manual {
            bail!("This workflow is paused");
        }
        if !allows_overlap(source, summary["source"].as_str()) && open_run(&hub.store, id)?.is_some() {
            bail!("A run is already in progress");
        }
        let review = if let Input::Reviewed(body) = input {
            if summary["source"] != "script" {
                bail!("This workflow was edited somewhere else");
            }
            Some(body)
        } else {
            None
        };
        let (home, input) = match input {
            Input::Chat(card) => {
                if card["revision"] != summary["revision"] || card["file"] != super::worker::file(&hub.store, id)? {
                    bail!("workflow changed after the request, ask to run it again");
                }
                let home = card["home"].as_str().context("missing workflow chat")?;
                if hub.store.bot(home)?.is_none_or(|row| row.deleted) {
                    bail!("the chat was deleted");
                }
                (Some(home), Input::Request(card))
            }
            other => (None, other),
        };
        let encoded;
        let (payload, json_args, budget) = match input {
            Input::Chat(_) => unreachable!("chat input decoded above"),
            Input::Text(text) => (text, false, None),
            Input::Reviewed(params) | Input::Request(params) => {
                let budget = super::budget::limit(params)?;
                if let Some(value) = params.get("args") {
                    encoded = serde_json::to_string(value)?;
                    if encoded.chars().count() > super::limits::MAX_INPUT {
                        bail!("A step's text is too long");
                    }
                    (encoded.as_str(), true, budget)
                } else {
                    (params["input"].as_str().unwrap_or(""), false, budget)
                }
            }
        };
        let snapshot = graph.clone();
        let new = NewRun { workflow: id, from, source, payload, scheduled_for, home, key: &key };
        if summary["source"].as_str() == Some("script") {
            Begun::Script(super::script_run::start_script(hub, &new, &summary, &snapshot, json_args, budget, review)?)
        } else {
            if budget.is_some() {
                bail!("Only script runs accept a token budget");
            }
            Begun::Graph(start_graph(hub, &new, &summary, &snapshot)?)
        }
    };
    match begun {
        Begun::Graph(detail) => Ok(detail),
        Begun::Script(run_id) => {
            super::script_run::replay(hub, &run_id)?;
            hub.emit_workflow(json!({"type": "workflow", "change": "run", "workflowId": id, "runId": run_id}));
            run_detail(hub, &run_id)
        }
    }
}

/// What a new `workflow_runs` row records besides its graph: the workflow, where and why it starts, its idempotency key.
#[derive(Clone, Copy)]
pub(super) struct NewRun<'a> {
    pub workflow: &'a str,
    pub from: Option<&'a str>,
    pub source: RunSource,
    pub payload: &'a str,
    pub scheduled_for: Option<i64>,
    pub key: &'a str,
    pub home: Option<&'a str>,
}

fn start_graph(hub: &Hub, new: &NewRun<'_>, summary: &Value, snapshot: &Graph) -> Result<Value> {
    let NewRun { workflow: id, from, source, payload, scheduled_for, key, home } = *new;
    let scope = scope_of(snapshot, from)?;
    let mut frozen = serde_json::to_value(snapshot)?;
    frozen["returnNodes"] = json!(super::script::returned_agents(summary["script"].as_str().unwrap_or(""), snapshot));
    check_ready(snapshot, &scope)?;
    let run_id = new_id();
    let now = now_ms();
    let number = hub.store.with_immediate(|tx| {
        let number: i64 = tx.query_row("SELECT next_run_number FROM workflows WHERE id = ?1", [id], |r| r.get(0))?;
        tx.execute("UPDATE workflows SET next_run_number = ?2 WHERE id = ?1", params![id, number + 1])?;
        tx.execute(
            "INSERT INTO workflow_runs(id, workflow_id, number, trigger_node_id, from_node_id, source, scheduled_for, idempotency_key, revision, graph_json, payload, status, started_at, updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'running',?12,?12)",
            params![
                run_id,
                id,
                number,
                from.filter(|node| snapshot.nodes.iter().any(|n| n.id == *node && n.kind == NodeKind::Trigger)),
                from,
                source.as_str(),
                scheduled_for,
                key,
                summary["revision"].as_i64().unwrap_or(0),
                serde_json::to_string(&frozen)?,
                payload,
                now,
            ],
        )?;
        super::results::remember(tx, &run_id, home, summary)?;
        if from.is_some_and(|node| snapshot.nodes.iter().any(|n| n.id == node && n.kind != NodeKind::Trigger)) {
            reuse(tx, id, &run_id, snapshot, &scope, now)?;
        }
        Ok(number)
    })?;
    let _ = number;
    let _ = store::record_version(
        &hub.store,
        id,
        summary["revision"].as_i64().unwrap_or(0),
        super::model::VersionKind::Run,
        snapshot,
    );
    let effects = advance(hub, &run_id)?;
    dispatch_agents(hub, &effects);
    dispatch_pushes(hub, &effects);
    hub.emit_workflow(json!({"type": "workflow", "change": "run", "workflowId": id, "runId": run_id}));
    run_detail(hub, &run_id)
}

fn scope_of(graph: &Graph, from: Option<&str>) -> Result<HashSet<String>> {
    let steps: HashSet<String> = graph.nodes.iter().filter(|n| n.kind.is_step()).map(|n| n.id.clone()).collect();
    let Some(from) = from else { return Ok(steps) };
    if !steps.contains(from) {
        bail!("That step is not in this workflow");
    }
    let forward = walk(graph, from, true);
    let kind = graph.nodes.iter().find(|n| n.id == from).map(|n| n.kind);
    if kind == Some(NodeKind::Trigger) {
        let mut scope = forward;
        scope.extend(walk_back(graph, &scope));
        Ok(scope.into_iter().filter(|id| steps.contains(id)).collect())
    } else {
        Ok(forward.into_iter().filter(|id| steps.contains(id)).collect())
    }
}

fn walk(graph: &Graph, start: &str, forward: bool) -> HashSet<String> {
    let mut seen = HashSet::from([start.to_owned()]);
    let mut queue = vec![start.to_owned()];
    while let Some(id) = queue.pop() {
        for edge in &graph.edges {
            let next = if forward { edge.from == id } else { edge.to == id };
            let other = if forward { edge.to.clone() } else { edge.from.clone() };
            if next && seen.insert(other.clone()) {
                queue.push(other);
            }
        }
    }
    seen
}

fn walk_back(graph: &Graph, seeds: &HashSet<String>) -> HashSet<String> {
    let mut seen = HashSet::new();
    let mut queue: Vec<String> = seeds.iter().cloned().collect();
    while let Some(id) = queue.pop() {
        for edge in &graph.edges {
            if edge.to != id {
                continue;
            }
            let other = graph.nodes.iter().find(|n| n.id == edge.from);
            if other.is_some_and(|n| n.kind == NodeKind::Trigger) {
                continue;
            }
            if seen.insert(edge.from.clone()) {
                queue.push(edge.from.clone());
            }
        }
    }
    seen
}

/// A manual run with steps can start from those steps. A blank canvas, a script, or a
/// schedule or webhook still needs a trigger node.
fn scheduled_trigger(graph: &Graph, from: Option<&str>) -> bool {
    let Some(id) = from else { return false };
    graph.nodes.iter().any(|node| {
        node.id == id
            && node.kind == NodeKind::Trigger
            && field_str(&node.fields, "trigger") == Some("schedule")
            && node.schedule.is_some()
    })
}

fn can_start(graph: &Graph, scripted: bool, source: RunSource) -> bool {
    if graph.nodes.iter().any(|node| node.kind == NodeKind::Trigger) {
        return true;
    }
    if scripted || source != RunSource::Manual {
        return false;
    }
    graph.nodes.iter().any(|node| {
        matches!(
            node.kind,
            NodeKind::Prompt | NodeKind::Agent | NodeKind::Condition | NodeKind::Approval | NodeKind::Output
        )
    })
}

fn check_ready(graph: &Graph, scope: &HashSet<String>) -> Result<()> {
    for node in graph.nodes.iter().filter(|n| scope.contains(&n.id)) {
        match node.kind {
            NodeKind::Agent => {
                if field_str(&node.fields, "botId").unwrap_or("").trim().is_empty() || bot_state_bad(node) {
                    bail!("Choose a bot for this step");
                }
                let task = field_str(&node.fields, "task").unwrap_or("").trim();
                let fed = graph.edges.iter().any(|edge| edge.to == node.id);
                if task.is_empty() && !fed {
                    bail!("This step needs instructions");
                }
            }
            NodeKind::Output
                if field_str(&node.fields, "target") == Some("chat")
                    && field_str(&node.fields, "botId").unwrap_or("").trim().is_empty() =>
            {
                bail!("Choose a bot for this step");
            }
            NodeKind::Trigger
                if field_str(&node.fields, "trigger") == Some("schedule")
                    && !matches!(node.schedule, Some(crate::routines::Trigger::Cron { .. })) =>
            {
                bail!("Pick when this workflow runs");
            }
            _ => {}
        }
    }
    Ok(())
}

fn bot_state_bad(node: &Node) -> bool {
    field_str(&node.fields, "botId").unwrap_or("").trim().is_empty()
}

fn reuse(
    tx: &rusqlite::Transaction<'_>,
    workflow: &str,
    run: &str,
    graph: &Graph,
    scope: &HashSet<String>,
    now: i64,
) -> Result<()> {
    let mut needed = HashSet::new();
    for id in scope {
        for edge in &graph.edges {
            if edge.to == *id && !scope.contains(&edge.from) {
                needed.insert(edge.from.clone());
            }
        }
    }
    for node in needed {
        let Some(previous) = tx.query_row(
            "SELECT output, branch FROM workflow_steps WHERE workflow_id = ?1 AND node_id = ?2 AND status = 'done' ORDER BY ended_at DESC, id DESC LIMIT 1",
            params![workflow, node],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?)),
        ).optional()? else { continue };
        let kind = graph.nodes.iter().find(|n| n.id == node).map_or("prompt", |n| n.kind.as_str());
        insert_step(
            tx,
            &NewStep {
                id: &new_id(),
                workflow,
                run: Some(run),
                node: &node,
                attempt: 1,
                request: &format!("{run}:{node}:reused"),
                kind,
                bot: None,
                status: StepStatus::Done,
                input: "",
                output: previous.0.as_deref().unwrap_or(""),
                branch: previous.1.as_deref(),
                passes: 1,
                truncated: false,
                error: None,
                now,
            },
        )?;
    }
    Ok(())
}

pub fn advance(hub: &Hub, run_id: &str) -> Result<Effects> {
    let mut effects = Effects { agents: Vec::new(), pushes: Vec::new() };
    let cap = usize::try_from(MAX_STEPS).unwrap_or(2000);
    for _ in 0..cap {
        let Some(run) = load_run(&hub.store, run_id)? else { return Ok(effects) };
        if !RunStatus::parse(&run.status).is_some_and(RunStatus::is_open) {
            return Ok(effects);
        }
        let graph: Graph = serde_json::from_str(&run.graph)?;
        let steps = load_steps(&hub.store, run_id)?;
        let open = steps.iter().any(|s| s.status.is_open());
        let actions = if run.status == "stopping" {
            Vec::new()
        } else {
            let scope: HashSet<String> =
                graph.nodes.iter().filter(|n| n.kind.is_step()).map(|n| n.id.clone()).collect();
            walk::next_actions(&graph, &recorded(&steps), &scope_for_run(&graph, &run, &steps), &loop_edges(&graph))
                .into_iter()
                .filter(|action| scope.contains(action_node(action)))
                .collect()
        };
        if actions.is_empty() {
            settle_run(hub, &run, &steps, &mut effects)?;
            return Ok(effects);
        }
        let _ = open;
        for action in actions {
            apply(hub, &run, &graph, &action, &mut effects)?;
        }
    }
    Ok(effects)
}

fn scope_for_run(graph: &Graph, run: &RunRow, steps: &[StepRow]) -> HashSet<String> {
    if run.from.is_none() {
        return graph.nodes.iter().filter(|n| n.kind.is_step()).map(|n| n.id.clone()).collect();
    }
    let mut scope = HashSet::new();
    if let Some(from) = &run.from {
        scope = scope_of(graph, Some(from)).unwrap_or_default();
    }
    for step in steps {
        if step.request_id.ends_with(":reused") {
            scope.remove(&step.node_id);
        }
    }
    scope
}

fn action_node(action: &Action) -> &str {
    match action {
        Action::Start { node_id, .. } | Action::Skip { node_id } | Action::Fail { node_id, .. } => node_id,
    }
}

fn apply(hub: &Hub, run: &RunRow, graph: &Graph, action: &Action, effects: &mut Effects) -> Result<()> {
    let node_id = action_node(action);
    let Some(node) = graph.nodes.iter().find(|n| n.id == node_id).cloned() else { return Ok(()) };
    let now = now_ms();
    match action {
        Action::Skip { .. } => {
            record(hub, run, &node, &StepWrite::new(StepStatus::Skipped, "", false, 1), now).map(drop)
        }
        Action::Fail { error, .. } => {
            let failed = StepWrite { error: Some(error), ..StepWrite::new(StepStatus::Failed, "", false, 1) };
            record(hub, run, &node, &failed, now).map(drop)
        }
        Action::Start { input, truncated, passes, .. } => {
            let started = StepWrite::new(StepStatus::Done, input, *truncated, *passes);
            match node.kind {
                NodeKind::Trigger => {
                    record(hub, run, &node, &StepWrite { output: Some(&run.payload), ..started }, now).map(drop)
                }
                NodeKind::Prompt => {
                    let text = field_str(&node.fields, "text").unwrap_or("");
                    record(hub, run, &node, &StepWrite { output: Some(text), ..started }, now).map(drop)
                }
                NodeKind::Condition => {
                    let branch = condition_branch(&node, input);
                    let done = StepWrite { output: Some(input.as_str()), branch: Some(branch), ..started };
                    record(hub, run, &node, &done, now).map(drop)
                }
                NodeKind::Approval => {
                    let step = record(hub, run, &node, &StepWrite { status: StepStatus::Approval, ..started }, now)?;
                    if let Some(push) = approval_push(hub, run, &node, &step, input) {
                        effects.pushes.push(push);
                    }
                    Ok(())
                }
                NodeKind::Output => finish_output(hub, run, &node, started, now, effects),
                NodeKind::Agent => {
                    let bot = field_str(&node.fields, "botId").unwrap_or("").trim().to_owned();
                    if bot.is_empty() || !matches!(store::bot_state(&hub.store, &bot), BotState::Ok) {
                        let failed = StepWrite {
                            status: StepStatus::Failed,
                            truncated: false,
                            error: Some("Choose a bot for this step"),
                            ..started
                        };
                        return record(hub, run, &node, &failed, now).map(drop);
                    }
                    let step = record(hub, run, &node, &StepWrite { status: StepStatus::Running, ..started }, now)?;
                    effects.agents.push((bot, step));
                    Ok(())
                }
                NodeKind::Text | NodeKind::Note | NodeKind::Shape => Ok(()),
            }
        }
    }
}

fn condition_branch(node: &Node, input: &str) -> Branch {
    let op = field_str(&node.fields, "op").unwrap_or("");
    let value = field_str(&node.fields, "value").unwrap_or("");
    let yes = match op {
        "contains" => input.contains(value),
        "equals" => input == value,
        "regex" => regex::Regex::new(value).is_ok_and(|re| re.is_match(input)),
        "empty" => input.trim().is_empty(),
        _ => false,
    };
    if yes { Branch::Yes } else { Branch::No }
}

/// `started`: the output step's input, as `Action::Start` handed it over.
fn finish_output(
    hub: &Hub,
    run: &RunRow,
    node: &Node,
    started: StepWrite<'_>,
    now: i64,
    effects: &mut Effects,
) -> Result<()> {
    let shown = output_text(node, started.input);
    if OutputTarget::parse(field_str(&node.fields, "target")).is_chat() {
        let bot = field_str(&node.fields, "botId").unwrap_or("").trim();
        if !matches!(store::bot_state(&hub.store, bot), BotState::Ok) {
            let failed = StepWrite { status: StepStatus::Failed, error: Some("Choose a bot for this step"), ..started };
            return record(hub, run, node, &failed, now).map(drop);
        }
        let step = new_id();
        let turn = hub.store.max_turn(bot) + 1;
        let data = json!({"text": clip(&shown), "workflowId": run.workflow, "runId": run.id, "stepId": step, "notice": "workflow-output"});
        hub.add_entry_once(&format!("workflow-output-{step}"), &Lane::main(bot), EntryKind::Notice, turn, &data)?;
        write_step(&hub.store, run, node, &step, &StepWrite { output: Some(&shown), ..started }, now)?;
        return Ok(());
    }
    let step = record(hub, run, node, &StepWrite { input: &shown, output: Some(&shown), ..started }, now)?;
    if let Some(bot) = anchor(hub, run, Some(node)) {
        effects.pushes.push(Push {
            bot,
            title: run.title.clone(),
            body: clip(&shown),
            ours: false,
            kind: AlertKind::Done,
            workflow: run.workflow.clone(),
            run: Some(run.id.clone()),
            step,
        });
    }
    Ok(())
}

fn output_text(node: &Node, input: &str) -> String {
    if !input.is_empty() {
        return input.to_owned();
    }
    field_str(&node.fields, "text").unwrap_or("").to_owned()
}

fn approval_push(hub: &Hub, run: &RunRow, node: &Node, step: &str, input: &str) -> Option<Push> {
    let question = field_str(&node.fields, "question").unwrap_or("").trim();
    let body = if question.is_empty() { "Approve this step?" } else { question };
    let _ = input;
    Some(Push {
        bot: anchor(hub, run, None)?,
        title: run.title.clone(),
        body: body.to_owned(),
        ours: question.is_empty(),
        kind: AlertKind::NeedsInput,
        workflow: run.workflow.clone(),
        run: Some(run.id.clone()),
        step: step.to_owned(),
    })
}

fn anchor(hub: &Hub, run: &RunRow, node: Option<&Node>) -> Option<String> {
    if let Some(node) = node.filter(|n| OutputTarget::parse(field_str(&n.fields, "target")).is_chat()) {
        return field_str(&node.fields, "botId").map(str::trim).filter(|id| !id.is_empty()).map(str::to_owned);
    }
    let graph: Graph = serde_json::from_str(&run.graph).ok()?;
    graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Agent && field_str(&n.fields, "botId").is_some())
        .and_then(|n| field_str(&n.fields, "botId").map(str::to_owned))
        .or_else(|| lead(&hub.store))
}

fn lead(store: &Store) -> Option<String> {
    store.bots().ok()?.into_iter().find(|b| !b.deleted && b.config.lead).map(|b| b.config.id)
}

fn settle_run(hub: &Hub, run: &RunRow, steps: &[StepRow], effects: &mut Effects) -> Result<()> {
    let stopping = run.status == "stopping";
    if stopping {
        for step in steps.iter().filter(|s| s.status.is_open()) {
            hub.store.with_immediate(|tx| {
                tx.execute(
                    "UPDATE workflow_steps SET status = 'stopped', ended_at = ?2, updated_at = ?2 WHERE id = ?1",
                    params![step.id, now_ms()],
                )?;
                Ok(())
            })?;
        }
    } else if steps.iter().any(|s| s.status == StepStatus::Running) {
        hub.store.with_immediate(|tx| {
            Ok(tx.execute(
                "UPDATE workflow_runs SET status = 'running', updated_at = ?2 WHERE id = ?1",
                params![run.id, now_ms()],
            )?)
        })?;
        return Ok(());
    } else if steps.iter().any(|s| s.status == StepStatus::Approval) {
        hub.store.with_immediate(|tx| {
            Ok(tx.execute(
                "UPDATE workflow_runs SET status = 'approval', updated_at = ?2 WHERE id = ?1",
                params![run.id, now_ms()],
            )?)
        })?;
        hub.emit_workflow(json!({"type": "workflow", "change": "run", "workflowId": run.workflow, "runId": run.id}));
        return Ok(());
    }
    let steps = load_steps(&hub.store, &run.id)?;
    let (status, error) = outcome(stopping, &steps);
    let frozen: Value = serde_json::from_str(&run.graph)?;
    let output = frozen["returnNodes"].as_array().and_then(|ids| {
        steps
            .iter()
            .filter(|step| {
                status == RunStatus::Done
                    && step.kind == "agent"
                    && step.status == StepStatus::Done
                    && ids.iter().any(|id| id == &step.node_id)
            })
            .max_by_key(|step| step.attempt)
            .and_then(|step| step.output.as_deref())
    });
    let now = now_ms();
    hub.store.with_immediate(|tx| {
        tx.execute(
            "UPDATE workflow_runs SET status = ?2, error = ?3, ended_at = ?4, updated_at = ?4, output = ?5 WHERE id = ?1",
            params![run.id, status.as_str(), error, now, output],
        )?;
        Ok(())
    })?;
    // Its trigger leads to no step.
    if steps.iter().all(|step| step.kind == "trigger") {
        let source = serde_json::Map::from_iter([("source".to_owned(), json!(run.source))]);
        crate::analytics::capture(hub, crate::analytics::Event::WorkflowRunEmpty, source);
    }
    for step in &steps {
        if step.kind == "agent"
            && let Some(bot) = &step.bot
        {
            let _ = hub.store.kv_delete(&run_session_key(bot, &format!("workflow-{}", step.id)));
        }
    }
    if status == RunStatus::Failed
        && let (Some(bot), Some(error)) = (anchor(hub, run, None), error.clone())
    {
        effects.pushes.push(Push {
            bot,
            title: run.title.clone(),
            body: clip(&error),
            ours: true,
            kind: AlertKind::Failed,
            workflow: run.workflow.clone(),
            run: Some(run.id.clone()),
            step: steps.first().map(|s| s.id.clone()).unwrap_or_default(),
        });
    }
    hub.emit_workflow(json!({"type": "workflow", "change": "run", "workflowId": run.workflow, "runId": run.id}));
    let _ = status;
    Ok(())
}

/// The run's status and error, read from each node's latest attempt: a retried step's older attempt no longer counts.
fn outcome(stopping: bool, steps: &[StepRow]) -> (RunStatus, Option<String>) {
    // Rows are in attempt order: a row is its node's latest when no later row has the same node.
    // Kept in row order so the first failed step's error is stable.
    let latest: Vec<&StepRow> = steps
        .iter()
        .enumerate()
        .filter(|(i, s)| !steps[i + 1..].iter().any(|t| t.node_id == s.node_id))
        .map(|(_, s)| s)
        .collect();
    let failed = latest.iter().find(|s| s.status == StepStatus::Failed);
    let status = if stopping || (failed.is_none() && latest.iter().any(|s| s.status == StepStatus::Stopped)) {
        RunStatus::Stopped
    } else if failed.is_some() {
        RunStatus::Failed
    } else {
        RunStatus::Done
    };
    (status, failed.and_then(|s| s.error.clone()))
}

/// What a new step row holds about its node: where it stands, what went in and came out.
#[derive(Clone, Copy)]
struct StepWrite<'a> {
    status: StepStatus,
    input: &'a str,
    output: Option<&'a str>,
    branch: Option<Branch>,
    truncated: bool,
    error: Option<&'a str>,
    passes: i64,
}

impl<'a> StepWrite<'a> {
    const fn new(status: StepStatus, input: &'a str, truncated: bool, passes: i64) -> Self {
        Self { status, input, output: None, branch: None, truncated, error: None, passes }
    }
}

/// Writes a new step for `node` and tells the clients; returns its id.
fn record(hub: &Hub, run: &RunRow, node: &Node, write: &StepWrite<'_>, now: i64) -> Result<String> {
    let step = new_id();
    write_step(&hub.store, run, node, &step, write, now)?;
    emit_step(hub, &run.workflow, Some(&run.id), &step);
    Ok(step)
}

/// `run` None: a step run on its own ("Run this step").
pub(super) fn emit_step(hub: &Hub, workflow: &str, run: Option<&str>, step: &str) {
    hub.emit_workflow(
        json!({"type": "workflow", "change": "step", "workflowId": workflow, "runId": run, "stepId": step}),
    );
}

fn write_step(store: &Store, run: &RunRow, node: &Node, step: &str, write: &StepWrite<'_>, now: i64) -> Result<()> {
    let attempt = next_attempt(store, &run.id, &node.id)?;
    let bot = field_str(&node.fields, "botId").map(str::trim).filter(|id| !id.is_empty());
    store.with_immediate(|tx| {
        insert_step(
            tx,
            &NewStep {
                id: step,
                workflow: &run.workflow,
                run: Some(&run.id),
                node: &node.id,
                attempt,
                request: &format!("{}:{}:{attempt}", run.id, node.id),
                kind: node.kind.as_str(),
                bot,
                status: write.status,
                input: write.input,
                output: write.output.unwrap_or(""),
                branch: write.branch.map(Branch::as_str),
                passes: write.passes,
                truncated: write.truncated,
                error: write.error,
                now,
            },
        )
    })
}

/// A new `workflow_steps` row, a field per column the INSERT binds.
#[derive(Clone, Copy)]
struct NewStep<'a> {
    id: &'a str,
    workflow: &'a str,
    run: Option<&'a str>,
    node: &'a str,
    attempt: i64,
    request: &'a str,
    kind: &'a str,
    bot: Option<&'a str>,
    status: StepStatus,
    input: &'a str,
    output: &'a str,
    branch: Option<&'a str>,
    passes: i64,
    truncated: bool,
    error: Option<&'a str>,
    now: i64,
}

fn insert_step(tx: &rusqlite::Transaction<'_>, row: &NewStep<'_>) -> Result<()> {
    let &NewStep {
        id,
        workflow,
        run,
        node,
        attempt,
        request,
        kind,
        bot,
        status,
        input,
        output,
        branch,
        passes,
        truncated,
        error,
        now,
    } = row;
    tx.execute(
        "INSERT INTO workflow_steps(id, workflow_id, run_id, node_id, attempt, request_id, kind, bot_id, status, input, output, branch, passes, truncated, error, started_at, ended_at, created_at, updated_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?18)",
        params![id, workflow, run, node, attempt, request, kind, bot, status.as_str(), input, output, branch, passes, i64::from(truncated), error, (kind != "agent" || !status.is_open()).then_some(now), (!status.is_open()).then_some(now), now],
    )?;
    Ok(())
}

fn next_attempt(store: &Store, run: &str, node: &str) -> Result<i64> {
    let count: i64 = store.with_immediate(|tx| {
        Ok(tx.query_row(
            "SELECT COALESCE(MAX(attempt), 0) FROM workflow_steps WHERE run_id = ?1 AND node_id = ?2",
            params![run, node],
            |r| r.get(0),
        )?)
    })?;
    Ok(count + 1)
}

// An optional failure already returned null to the script, and earlier
// attempts are history. Keep those rows readable without offering a retry.
fn mark_retryable(store: &Store, run: &RunRow, steps: &[StepRow], shown: &mut [Value]) -> Result<()> {
    if !matches!(run.status.as_str(), "failed" | "stopped") {
        return Ok(());
    }
    let script = run.exec == "script";
    if !script && open_run(store, &run.workflow)?.is_some() {
        return Ok(());
    }
    let (spent, optional) = if script {
        store.with_immediate(|tx| {
            let mut query = tx.prepare(
                "SELECT step_id FROM workflow_optional_calls JOIN workflow_steps ON id=step_id WHERE run_id=?1",
            )?;
            let ids = query.query_map([&run.id], |r| r.get::<_, String>(0))?.collect::<Result<HashSet<_>, _>>()?;
            Ok((super::budget::exhausted(tx, &run.id)?, ids))
        })?
    } else {
        (false, HashSet::new())
    };
    let mut seen = HashSet::new();
    for (step, value) in steps.iter().zip(shown).rev() {
        if seen.insert(step.node_id.as_str())
            && step.status == StepStatus::Failed
            && !(spent && step.kind == "agent")
            && !(script && step.node_id.contains('#'))
            && !optional.contains(&step.id)
        {
            value["canRetry"] = json!(true);
        }
    }
    Ok(())
}

pub fn run_detail(hub: &Hub, run_id: &str) -> Result<Value> {
    let Some(run) = load_run(&hub.store, run_id)? else { bail!("This run was deleted") };
    let steps = load_steps(&hub.store, run_id)?;
    let graph: Graph =
        serde_json::from_str(&run.graph).unwrap_or(Graph { nodes: vec![], edges: vec![], strokes: vec![] });
    let mut shown: Vec<_> = steps.iter().map(|s| step_json(s, &graph)).collect();
    mark_retryable(&hub.store, &run, &steps, &mut shown)?;
    let worktrees = super::isolation::list(&hub.store, run_id, &mut shown)?;
    Ok(json!({
        "run": {
            "id": run.id,
            "workflowId": run.workflow,
            "number": run.number,
            "source": run.source,
            "status": run.status,
            "worktrees": worktrees,
            "exec": run.exec, "budget": super::budget::detail(&hub.store, run_id)?,
            "output": run.output,
            "startedAt": run.started,
            "endedAt": run.ended,
            "error": run.error,
            "graph": graph,
            "steps": shown,
        }
    }))
}

fn step_json(step: &StepRow, graph: &Graph) -> Value {
    let title = step.label.as_deref().filter(|s| !s.is_empty()).map_or_else(
        || graph.nodes.iter().find(|n| n.id == step.node_id).map_or_else(|| step.kind.clone(), step_title),
        str::to_owned,
    );

    json!({
        "id": step.id,
        "nodeId": step.node_id,
        "phase":step.phase,
        "agents":step.agents,
        "attempt": step.attempt,
        "requestId": step.request_id,
        "kind": step.kind,
        "supportsActivity": step.kind == "agent",
        "canRetry": false,
        "botId": step.bot,
        "status": step.status.as_str(),
        "input": clip(&step.input),
        "output": step.output.as_ref().map(|t| clip(t)),
        "branch": step.branch.map(Branch::as_str),
        "passes": step.passes,
        "truncated": step.truncated,
        "error": step.error.as_ref().map(|t| clip(t)),
        "startedAt": step.started,
        "endedAt": step.ended,
        "title": title,
    })
}

/// What a step without words of its own is called ([`step_title`]): a phrase in every app, while a prompt's first line or an
/// approval's question stays as written. The three apps have the same list (`STEP_TITLES`, the iPhone's `shownTitle`).
pub const STEP_NAMES: [&str; 10] =
    ["Agent", "Approval", "Chat", "Condition", "Manual", "Note", "Notification", "Prompt", "Schedule", "Webhook"];

pub fn step_title(node: &Node) -> String {
    match node.kind {
        NodeKind::Trigger => match field_str(&node.fields, "trigger") {
            Some("schedule") => "Schedule",
            Some("webhook") => "Webhook",
            _ => "Manual",
        }
        .into(),
        NodeKind::Prompt => first_line(field_str(&node.fields, "text")).unwrap_or("Prompt").into(),
        NodeKind::Agent => "Agent".into(),
        NodeKind::Condition => "Condition".into(),
        NodeKind::Approval => first_line(field_str(&node.fields, "question")).unwrap_or("Approval").into(),
        NodeKind::Output if field_str(&node.fields, "target") == Some("chat") => "Chat".into(),
        NodeKind::Output => "Notification".into(),
        NodeKind::Text | NodeKind::Note | NodeKind::Shape => "Note".into(),
    }
}

fn first_line(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|t| !t.is_empty()).map(|t| t.lines().next().unwrap_or(t))
}

fn clip(text: &str) -> String {
    text.chars().take(MAX_TEXT).collect()
}

struct RunRow {
    id: String,
    workflow: String,
    number: i64,
    from: Option<String>,
    source: String,
    graph: String,
    payload: String,
    status: String,
    error: Option<String>,
    output: Option<String>,
    exec: String,
    started: i64,
    ended: Option<i64>,
    title: String,
}

struct StepRow {
    label: Option<String>,
    phase: Option<String>,
    agents: Vec<String>,
    id: String,
    node_id: String,
    attempt: i64,
    request_id: String,
    kind: String,
    bot: Option<String>,
    status: StepStatus,
    input: String,
    output: Option<String>,
    branch: Option<Branch>,
    passes: i64,
    truncated: bool,
    error: Option<String>,
    started: Option<i64>,
    ended: Option<i64>,
}

fn load_run(store: &Store, id: &str) -> Result<Option<RunRow>> {
    store.with_immediate(|tx| {
        tx.query_row(
            "SELECT r.id, r.workflow_id, r.number, r.from_node_id, r.source, r.graph_json, COALESCE(r.payload, ''), r.status, r.error, r.output, COALESCE(r.exec, 'graph'), r.started_at, r.ended_at, w.title
             FROM workflow_runs r JOIN workflows w ON w.id = r.workflow_id WHERE r.id = ?1",
            [id],
            |r| {
                Ok(RunRow {
                    id: r.get(0)?,
                    workflow: r.get(1)?,
                    number: r.get(2)?,
                    from: r.get(3)?,
                    source: r.get(4)?,
                    graph: r.get(5)?,
                    payload: r.get(6)?,
                    status: r.get(7)?,
                    error: r.get(8)?,
                    output: r.get(9)?,
                    exec: r.get(10)?,
                    started: r.get(11)?,
                    ended: r.get(12)?,
                    title: r.get(13)?,
                })
            },
        )
        .optional()
        .map_err(Into::into)
    })
}

const STEP_SELECT: &str = "SELECT id, node_id, attempt, request_id, kind, bot_id, status, input, output,
    branch, passes, truncated, error, started_at, ended_at, label, phase, COALESCE(agents, '[]')
    FROM workflow_steps LEFT JOIN workflow_executions ON step_id=id";

fn read_step(r: &rusqlite::Row<'_>) -> rusqlite::Result<StepRow> {
    Ok(StepRow {
        id: r.get(0)?,
        node_id: r.get(1)?,
        attempt: r.get(2)?,
        request_id: r.get(3)?,
        kind: r.get(4)?,
        bot: r.get(5)?,
        status: StepStatus::parse(&r.get::<_, String>(6)?).unwrap_or(StepStatus::Failed),
        input: r.get(7)?,
        output: r.get(8)?,
        branch: r.get::<_, Option<String>>(9)?.as_deref().and_then(|b| match b {
            "yes" => Some(Branch::Yes),
            "no" => Some(Branch::No),
            _ => None,
        }),
        passes: r.get(10)?,
        truncated: r.get::<_, i64>(11)? == 1,
        error: r.get(12)?,
        started: r.get(13)?,
        ended: r.get(14)?,
        label: r.get(15)?,
        phase: r.get(16)?,
        agents: serde_json::from_str(&r.get::<_, String>(17)?).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(17, rusqlite::types::Type::Text, Box::new(error))
        })?,
    })
}

fn load_steps(store: &Store, run: &str) -> Result<Vec<StepRow>> {
    store.with_immediate(|tx| {
        let mut st = tx.prepare(&format!("{STEP_SELECT} WHERE run_id=?1 ORDER BY created_at, workflow_steps.rowid"))?;
        let rows = st.query_map([run], read_step)?.collect::<Result<Vec<_>, _>>()?;
        Ok(in_attempt_order(rows))
    })
}

/// Rows come in creation order. Each node's own rows are put back in attempt order in the places they hold,
/// so a retry written in the same millisecond, or after the clock moved back, still reads as that node's latest.
fn in_attempt_order(rows: Vec<StepRow>) -> Vec<StepRow> {
    let order: Vec<String> = rows.iter().map(|r| r.node_id.clone()).collect();
    let mut by_node: HashMap<String, Vec<StepRow>> = HashMap::new();
    for row in rows {
        by_node.entry(row.node_id.clone()).or_default().push(row);
    }
    for attempts in by_node.values_mut() {
        attempts.sort_by_key(|r| std::cmp::Reverse(r.attempt));
    }
    order.into_iter().filter_map(|node| by_node.get_mut(&node).and_then(Vec::pop)).collect()
}

fn recorded(steps: &[StepRow]) -> Vec<Recorded> {
    steps
        .iter()
        .map(|s| Recorded {
            node_id: s.node_id.clone(),
            status: s.status,
            output: s.output.clone().unwrap_or_default(),
            branch: s.branch,
            ended_at: s.ended.unwrap_or(0),
        })
        .collect()
}

fn find_key(store: &Store, workflow: &str, key: &str) -> Result<Option<String>> {
    store.with_immediate(|tx| {
        tx.query_row(
            "SELECT id FROM workflow_runs WHERE workflow_id = ?1 AND idempotency_key = ?2",
            params![workflow, key],
            |r| r.get(0),
        )
        .optional()
        .map_err(Into::into)
    })
}

pub fn open_run(store: &Store, workflow: &str) -> Result<Option<String>> {
    store.with_immediate(|tx| {
        tx.query_row("SELECT id FROM workflow_runs WHERE workflow_id = ?1 AND status IN ('running','approval','stopping') LIMIT 1", [workflow], |r| r.get(0)).optional().map_err(Into::into)
    })
}

fn step_node(store: &Store, step: &str) -> Option<String> {
    store
        .with_immediate(|tx| {
            tx.query_row("SELECT node_id FROM workflow_steps WHERE id = ?1", [step], |r| r.get(0))
                .optional()
                .map_err(Into::into)
        })
        .ok()
        .flatten()
}

pub fn dispatch_pushes(hub: &Hub, effects: &Effects) {
    for push in &effects.pushes {
        let Ok(Some(bot)) = hub.store.bot(&push.bot) else { continue };
        crate::remote::push::notify(
            hub,
            &bot.config,
            None,
            Words::Theirs(&push.title),
            Words::of(&push.body, push.ours),
            push.kind,
            // Its Notification node is something the user asked to hear; a review card or a failure sounds anyway.
            crate::remote::push::AlertSource::Workflow,
            Some(&WorkflowLink {
                workflow: push.workflow.clone(),
                run: push.run.clone(),
                step: push.step.clone(),
                node: step_node(&hub.store, &push.step).unwrap_or_default(),
            }),
        );
    }
}

pub fn dispatch_agents(hub: &Hub, effects: &Effects) {
    if let Err(error) = super::slots::enqueue(hub, &effects.agents) {
        tracing::warn!(error = format!("{error:#}"), "couldn't queue workflow steps");
    }
}

pub fn fail_step(hub: &Hub, step: &str, error: &str) -> Result<()> {
    super::slots::release(hub, step);
    let now = now_ms();
    let run: Option<String> = hub.store.with_immediate(|tx| {
        tx.execute("UPDATE workflow_steps SET status = 'failed', error = ?2, ended_at = ?3, updated_at = ?3 WHERE id = ?1 AND status = 'running'", params![step, error, now])?;
        Ok(tx.query_row("SELECT run_id FROM workflow_steps WHERE id = ?1", [step], |r| r.get::<_, Option<String>>(0))?)
    })?;
    if let Some(run) = run {
        if super::script_run::is_script_run(&hub.store, &run) {
            hub.workflows.dispatch_failures.locked().insert(run);
            return Ok(());
        }
        let effects = advance(hub, &run)?;
        dispatch_agents(hub, &effects);
        dispatch_pushes(hub, &effects);
    }
    Ok(())
}

pub fn runs_page(
    store: &Store,
    workflow: &str,
    limit: i64,
    before_at: Option<i64>,
    before_id: Option<&str>,
) -> Result<Value> {
    let limit = limit.clamp(1, MAX_RUN_PAGE);
    let take = usize::try_from(limit).unwrap_or(20);
    store.with_immediate(|tx| {
        let rows = if let (Some(at), Some(id)) = (before_at, before_id) {
            let mut st = tx.prepare("SELECT id, number, source, status, started_at, ended_at, error FROM workflow_runs WHERE workflow_id = ?1 AND (started_at, id) < (?2, ?3) ORDER BY started_at DESC, id DESC LIMIT ?4")?;
            st.query_map(params![workflow, at, id, limit + 1], run_summary)?.collect::<Result<Vec<_>, _>>()?
        } else {
            let mut st = tx.prepare("SELECT id, number, source, status, started_at, ended_at, error FROM workflow_runs WHERE workflow_id = ?1 ORDER BY started_at DESC, id DESC LIMIT ?2")?;
            st.query_map(params![workflow, limit + 1], run_summary)?.collect::<Result<Vec<_>, _>>()?
        };
        let has_more = rows.len() > take;
        Ok(json!({"runs": rows.into_iter().take(take).collect::<Vec<_>>(), "hasMore": has_more}))
    })
}

fn run_summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(
        json!({"id": r.get::<_, String>(0)?, "number": r.get::<_, i64>(1)?, "source": r.get::<_, String>(2)?, "status": r.get::<_, String>(3)?, "startedAt": r.get::<_, i64>(4)?, "endedAt": r.get::<_, Option<i64>>(5)?, "error": r.get::<_, Option<String>>(6)?}),
    )
}

/// One node, outside a full run. An assistant step stays `running` until the bot answers.
pub fn run_solo(hub: &Hub, workflow: &str, node_id: &str, request: &str) -> Result<Value> {
    if let Some(existing) = find_request(&hub.store, workflow, request)? {
        return step_value(hub, &existing);
    }
    let (summary, graph) = runnable(&hub.store, workflow)?;
    if open_run(&hub.store, workflow)?.is_some() {
        bail!("A run is already in progress");
    }
    if summary["source"].as_str() == Some("script") {
        bail!("This workflow decides its steps when it runs.");
    }
    let Some(node) = graph.nodes.iter().find(|n| n.id == node_id).cloned() else {
        bail!("That step is not in this workflow");
    };
    if !matches!(node.kind, NodeKind::Agent | NodeKind::Condition | NodeKind::Approval | NodeKind::Output) {
        bail!("This step can't run on its own");
    }
    let upstream = upstream_text(&hub.store, workflow, &graph, node_id)?;
    let input = match node.kind {
        NodeKind::Agent => upstream.unwrap_or_default(),
        _ => upstream.context_missing()?,
    };
    let title = summary_title(&summary);
    let now = now_ms();
    let step = new_id();
    let attempt = solo_attempt(&hub.store, workflow, node_id)?;
    let bot = field_str(&node.fields, "botId").map(str::trim).filter(|id| !id.is_empty()).map(str::to_owned);
    let solo = NewStep {
        id: &step,
        workflow,
        run: None,
        node: node_id,
        attempt,
        request,
        kind: node.kind.as_str(),
        bot: None,
        status: StepStatus::Done,
        input: &input,
        output: "",
        branch: None,
        passes: 1,
        truncated: false,
        error: None,
        now,
    };
    match node.kind {
        NodeKind::Agent => {
            if bot.as_deref().is_none_or(|id| !matches!(store::bot_state(&hub.store, id), BotState::Ok)) {
                bail!("Choose a bot for this step");
            }
            if field_str(&node.fields, "task").unwrap_or("").trim().is_empty() && input.trim().is_empty() {
                bail!("This step needs instructions");
            }
            hub.store.with_immediate(|tx| {
                insert_step(tx, &NewStep { bot: bot.as_deref(), status: StepStatus::Running, ..solo })
            })?;
            if let Some(bot) = &bot {
                dispatch_agents(hub, &Effects { agents: vec![(bot.clone(), step.clone())], pushes: Vec::new() });
            }
        }
        NodeKind::Condition => {
            let branch = condition_branch(&node, &input);
            hub.store.with_immediate(|tx| {
                insert_step(tx, &NewStep { output: &input, branch: Some(branch.as_str()), ..solo })
            })?;
        }
        NodeKind::Approval => {
            hub.store.with_immediate(|tx| insert_step(tx, &NewStep { status: StepStatus::Approval, ..solo }))?;
            if let Some(bot) = lead(&hub.store) {
                let question = field_str(&node.fields, "question").unwrap_or("").trim();
                let body = if question.is_empty() { "Approve this step?" } else { question };
                dispatch_pushes(
                    hub,
                    &Effects {
                        agents: Vec::new(),
                        pushes: vec![Push {
                            bot,
                            title: title.clone(),
                            body: body.to_owned(),
                            ours: question.is_empty(),
                            kind: AlertKind::NeedsInput,
                            workflow: workflow.to_owned(),
                            run: None,
                            step: step.clone(),
                        }],
                    },
                );
            }
        }
        NodeKind::Output => finish_solo_output(hub, &title, &node, solo)?,
        _ => bail!("This step can't run on its own"),
    }
    emit_step(hub, workflow, None, &step);
    step_value(hub, &step)
}

fn summary_title(summary: &Value) -> String {
    summary["title"].as_str().unwrap_or("Workflow").to_owned()
}

trait MissingInput {
    fn context_missing(self) -> Result<String>;
}

impl MissingInput for Option<String> {
    fn context_missing(self) -> Result<String> {
        self.ok_or_else(|| anyhow::anyhow!("Run the previous step first"))
    }
}

/// `solo`: the step row `run_solo` began, which this fills in for an output node.
fn finish_solo_output(hub: &Hub, title: &str, node: &Node, solo: NewStep<'_>) -> Result<()> {
    let NewStep { id: step, workflow, input, .. } = solo;
    let shown = output_text(node, input);
    if OutputTarget::parse(field_str(&node.fields, "target")).is_chat() {
        let bot = field_str(&node.fields, "botId").unwrap_or("").trim();
        if !matches!(store::bot_state(&hub.store, bot), BotState::Ok) {
            bail!("Choose a bot for this step");
        }
        let turn = hub.store.max_turn(bot) + 1;
        let data = json!({"text": clip(&shown), "workflowId": workflow, "runId": Value::Null, "stepId": step, "notice": "workflow-output"});
        hub.add_entry_once(&format!("workflow-output-{step}"), &Lane::main(bot), EntryKind::Notice, turn, &data)?;
    } else if let Some(bot) = lead(&hub.store) {
        dispatch_pushes(
            hub,
            &Effects {
                agents: Vec::new(),
                pushes: vec![Push {
                    bot,
                    title: title.to_owned(),
                    body: clip(&shown),
                    ours: false,
                    kind: AlertKind::Done,
                    workflow: workflow.to_owned(),
                    run: None,
                    step: step.to_owned(),
                }],
            },
        );
    }
    hub.store.with_immediate(|tx| {
        insert_step(tx, &NewStep { bot: field_str(&node.fields, "botId"), output: &shown, ..solo })
    })
}

/// Stops one step. An assistant that is still queued or running is cancelled on that bot.
pub fn stop_one(hub: &Hub, step_id: &str) -> Result<()> {
    let Some(row) = step_meta(&hub.store, step_id)? else { bail!("This step was deleted") };
    if !row.status.is_open() {
        // The canvas can still be showing this step as running. Tell it to reload.
        if let Some(run) = &row.run {
            hub.emit_workflow(json!({"type": "workflow", "change": "run", "workflowId": row.workflow, "runId": run}));
        }
        return Ok(());
    }
    super::slots::release(hub, step_id);
    if row.kind == "agent"
        && row.status == StepStatus::Running
        && let Some(bot) = &row.bot
        && hub.send_cmd(bot, crate::agent::bot::Cmd::WorkflowStop { step_id: step_id.to_owned() }).is_ok()
    {
        return Ok(());
    }
    let now = now_ms();
    hub.store.with_immediate(|tx| {
        Ok(tx.execute("UPDATE workflow_steps SET status = 'stopped', ended_at = ?2, updated_at = ?2 WHERE id = ?1 AND status IN ('running','approval')", params![step_id, now])?)
    })?;
    if let Some(run) = row.run {
        let effects = advance(hub, &run)?;
        dispatch_agents(hub, &effects);
        dispatch_pushes(hub, &effects);
    }
    Ok(())
}

/// Runs the same node again. A closed run is reopened; a different open run blocks it.
pub fn retry_one(hub: &Hub, step_id: &str) -> Result<Value> {
    let Some(row) = step_meta(&hub.store, step_id)? else {
        return Err(crate::analytics::Refused::error("deleted", "This step was deleted"));
    };
    if row.status.is_open() {
        return Err(crate::analytics::Refused::error("busy", "This step is still running"));
    }
    let Some(run_id) = row.run.clone() else {
        return run_solo(hub, &row.workflow, &row.node, &new_id());
    };
    let gate = hub.workflows.enter();
    runnable(&hub.store, &row.workflow)?;
    if node_busy(&hub.store, &run_id, &row.node)? {
        return Err(crate::analytics::Refused::error("busy", "This step is still running"));
    }
    if super::script_run::is_script_run(&hub.store, &run_id) {
        drop(gate);
        hub.workflows.children.forget(&run_id);
        return retry_script(hub, &row, &run_id, step_id);
    }
    if let Some(open) = open_run(&hub.store, &row.workflow)?
        && open != run_id
    {
        return Err(crate::analytics::Refused::error("busy", "A run is already in progress"));
    }
    let now = now_ms();
    hub.store.with_immediate(|tx| {
        Ok(tx.execute(
            "UPDATE workflow_runs SET status = 'running', error = NULL, ended_at = NULL, updated_at = ?2 WHERE id = ?1",
            params![run_id, now],
        )?)
    })?;
    let Some(run) = load_run(&hub.store, &run_id)? else { bail!("This run was deleted") };
    let graph: Graph = serde_json::from_str(&run.graph)?;
    let mut effects = Effects { agents: Vec::new(), pushes: Vec::new() };
    apply(
        hub,
        &run,
        &graph,
        &Action::Start {
            node_id: row.node.clone(),
            input: row.input.clone(),
            truncated: row.truncated,
            passes: row.passes.saturating_add(1),
        },
        &mut effects,
    )?;
    let more = advance(hub, &run_id)?;
    effects.agents.extend(more.agents);
    effects.pushes.extend(more.pushes);
    dispatch_agents(hub, &effects);
    dispatch_pushes(hub, &effects);
    hub.emit_workflow(json!({"type": "workflow", "change": "run", "workflowId": row.workflow, "runId": run_id}));
    let latest = hub.store.with_immediate(|tx| {
        tx.query_row(
            "SELECT id FROM workflow_steps WHERE run_id = ?1 AND node_id = ?2 ORDER BY attempt DESC, id DESC LIMIT 1",
            params![run_id, row.node],
            |r| r.get::<_, String>(0),
        )
        .map_err(anyhow::Error::from)
    })?;
    step_value(hub, &latest)
}

fn node_busy(store: &Store, run_id: &str, node: &str) -> Result<bool> {
    store.with_immediate(|tx| {
        let count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM workflow_steps WHERE run_id = ?1 AND node_id = ?2 AND status IN ('running','approval')",
            params![run_id, node],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    })
}

fn retry_script(hub: &Hub, row: &StepMeta, run_id: &str, step_id: &str) -> Result<Value> {
    let now = now_ms();
    hub.store.with_immediate(|tx| {
        let snapshot: String =
            tx.query_row("SELECT script_text FROM workflow_runs WHERE id=?1", [run_id], |r| r.get(0))?;
        super::script::draws(&snapshot)?;
        if row.kind == "agent" && super::budget::exhausted(tx, run_id)? {
            return Err(crate::analytics::Refused::error("budget", "Workflow token budget exhausted"));
        }
        // An optional failure resolved to null. Later calls may have consumed it.
        if row.status == StepStatus::Failed
            && tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM workflow_optional_calls WHERE step_id=?1)",
                [step_id],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(crate::analytics::Refused::error("optional", "Start a new run to retry an optional step"));
        }
        tx.execute(
            "UPDATE workflow_runs SET status = 'running', error = NULL, ended_at = NULL, updated_at = ?2 WHERE id = ?1",
            params![run_id, now],
        )?;
        // Keep the failed row and its request id. Hide it from replay; the new attempt
        // takes a different request id when it is inserted.
        tx.execute("UPDATE workflow_steps SET node_id = node_id || '#' || id WHERE id = ?1", [step_id])?;
        Ok(())
    })?;
    super::script_run::replay(hub, run_id)?;
    hub.emit_workflow(json!({"type": "workflow", "change": "run", "workflowId": row.workflow, "runId": run_id}));
    let latest = hub.store.with_immediate(|tx| {
        tx.query_row(
            "SELECT id FROM workflow_steps WHERE run_id = ?1 AND node_id = ?2 ORDER BY created_at DESC, id DESC LIMIT 1",
            params![run_id, row.node],
            |r| r.get::<_, String>(0),
        )
        .map_err(anyhow::Error::from)
    })?;
    step_value(hub, &latest)
}

struct StepMeta {
    workflow: String,
    run: Option<String>,
    node: String,
    kind: String,
    bot: Option<String>,
    status: StepStatus,
    input: String,
    passes: i64,
    truncated: bool,
}

fn step_meta(store: &Store, id: &str) -> Result<Option<StepMeta>> {
    store.with_immediate(|tx| {
        tx.query_row(
            "SELECT workflow_id, run_id, node_id, kind, bot_id, status, input, passes, truncated FROM workflow_steps WHERE id = ?1",
            [id],
            |r| {
                Ok(StepMeta {
                    workflow: r.get(0)?,
                    run: r.get(1)?,
                    node: r.get(2)?,
                    kind: r.get(3)?,
                    bot: r.get(4)?,
                    status: StepStatus::parse(&r.get::<_, String>(5)?).unwrap_or(StepStatus::Failed),
                    input: r.get(6)?,
                    passes: r.get(7)?,
                    truncated: r.get::<_, i64>(8)? == 1,
                })
            },
        )
        .optional()
        .map_err(Into::into)
    })
}

pub fn step_value(hub: &Hub, step: &str) -> Result<Value> {
    let Some(meta) = step_meta(&hub.store, step)? else { bail!("This step was deleted") };
    let graph = match &meta.run {
        Some(run) => match load_run(&hub.store, run)? {
            Some(row) => serde_json::from_str(&row.graph)?,
            None => live_graph(hub, &meta.workflow)?,
        },
        None => live_graph(hub, &meta.workflow)?,
    };
    let row = load_steps_one(&hub.store, step)?.unwrap_or_else(|| StepRow {
        label: None,
        phase: None,
        agents: Vec::new(),
        id: step.to_owned(),
        node_id: meta.node,
        attempt: 1,
        request_id: String::new(),
        kind: meta.kind,
        bot: meta.bot,
        status: meta.status,
        input: meta.input,
        output: None,
        branch: None,
        passes: meta.passes,
        truncated: meta.truncated,
        error: None,
        started: None,
        ended: None,
    });
    let mut step = step_json(&row, &graph);
    if meta.run.is_none() && matches!(row.status, StepStatus::Failed) && open_run(&hub.store, &meta.workflow)?.is_none()
    {
        step["canRetry"] = json!(true);
    }
    Ok(json!({"step": step}))
}

pub(super) fn live_graph(hub: &Hub, workflow: &str) -> Result<Graph> {
    Ok(store::load(&hub.store, workflow)?.map_or_else(empty_graph, |(_, graph)| graph))
}

fn empty_graph() -> Graph {
    Graph { nodes: Vec::new(), edges: Vec::new(), strokes: Vec::new() }
}

fn load_steps_one(store: &Store, id: &str) -> Result<Option<StepRow>> {
    store.with_immediate(|tx| {
        tx.query_row(&format!("{STEP_SELECT} WHERE id=?1"), [id], read_step).optional().map_err(Into::into)
    })
}

fn find_request(store: &Store, workflow: &str, request: &str) -> Result<Option<String>> {
    store.with_immediate(|tx| {
        tx.query_row(
            "SELECT id FROM workflow_steps WHERE workflow_id = ?1 AND request_id = ?2",
            params![workflow, request],
            |r| r.get(0),
        )
        .optional()
        .map_err(Into::into)
    })
}

fn solo_attempt(store: &Store, workflow: &str, node: &str) -> Result<i64> {
    let count: i64 = store.with_immediate(|tx| {
        Ok(tx.query_row("SELECT COALESCE(MAX(attempt), 0) FROM workflow_steps WHERE workflow_id = ?1 AND node_id = ?2 AND run_id IS NULL", params![workflow, node], |r| r.get(0))?)
    })?;
    Ok(count + 1)
}

fn upstream_text(store: &Store, workflow: &str, graph: &Graph, node: &str) -> Result<Option<String>> {
    let incoming: Vec<_> = graph.edges.iter().filter(|edge| edge.to == node).collect();
    if incoming.is_empty() {
        return Ok(None);
    }
    let mut parts = Vec::new();
    // As in a whole run, what it only waits for brings no text.
    for from in incoming.into_iter().filter(|edge| !edge.is_order()).map(|edge| &edge.from) {
        let output: Option<String> = store.with_immediate(|tx| {
            Ok(tx
                .query_row(
                    "SELECT output FROM workflow_steps WHERE workflow_id = ?1 AND node_id = ?2 AND status = 'done' ORDER BY ended_at DESC, id DESC LIMIT 1",
                    params![workflow, from],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten())
        })?;
        let Some(output) = output else { return Ok(None) };
        parts.push(output);
    }
    Ok(Some(parts.join("\n\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::tests::queued;
    use crate::workflows::script::tests::{body, canvas};

    #[test]
    fn only_an_explicit_script_run_can_overlap_an_open_run() {
        assert!(allows_overlap(RunSource::Manual, Some("script")));
        assert!(!allows_overlap(RunSource::Manual, Some("graph")));
        for source in [RunSource::Schedule, RunSource::Webhook] {
            assert!(!allows_overlap(source, Some("script")));
            assert!(!allows_overlap(source, Some("graph")));
        }
    }

    /// A daily schedule `s` and a webhook `w`.
    fn triggers() -> [Node; 2] {
        let cron = json!({"type": "cron", "expression": "0 9 * * *", "timeZone": "UTC"});
        let daily = json!({"trigger": "schedule", "timezone": "UTC"});
        [
            json!({"id": "s", "kind": "trigger", "at": {"x": 80, "y": 80}, "fields": daily, "schedule": cron}),
            json!({"id": "w", "kind": "trigger", "at": {"x": 80, "y": 300}, "fields": {"trigger": "webhook"}}),
        ]
        .map(|node| serde_json::from_value(node).unwrap())
    }

    #[test]
    fn a_step_without_words_of_its_own_has_a_name_the_apps_translate() {
        let kinds = ["trigger", "prompt", "agent", "condition", "approval", "output", "text", "note", "shape"];
        let bare = kinds.map(|kind| (kind, json!({})));
        let said = [
            ("trigger", json!({"trigger": "schedule"})),
            ("trigger", json!({"trigger": "webhook"})),
            ("output", json!({"target": "chat"})),
        ];
        for (kind, fields) in bare.into_iter().chain(said) {
            let node = json!({"id": "n", "kind": kind, "at": {"x": 0, "y": 0}, "fields": fields});
            let name = step_title(&serde_json::from_value(node).unwrap());
            assert!(STEP_NAMES.contains(&name.as_str()), "{kind}: {name}");
        }
    }

    /// Creates a workflow whose steps can call the bot `a`, and gives its id.
    fn created(hub: &Hub, graph: Graph, script: Option<&str>) -> String {
        let bot = json!({"id": "a", "name": "A", "backend": "claude", "cwd": "/nowhere"});
        hub.store.save_bot(&serde_json::from_value(bot).unwrap()).unwrap();
        let made = hub.workflows.create(hub, "secret", Some(graph), script, None, None).unwrap();
        made["workflow"]["id"].as_str().unwrap().to_owned()
    }

    /// What a run started by one of `triggers` had for steps, each with what it was given.
    fn run_from(hub: &Hub, workflow: &str, trigger: &str) -> Vec<String> {
        let (source, due) = if trigger == "s" { (RunSource::Schedule, Some(1)) } else { (RunSource::Webhook, None) };
        let detail = start(hub, workflow, "r", Some(trigger), source, Input::Text("secret"), due).unwrap();
        let steps = detail["run"]["steps"].as_array().unwrap().iter();
        let mut steps: Vec<String> = steps
            .map(|step| format!("{}: {}", step["kind"].as_str().unwrap(), step["input"].as_str().unwrap()))
            .collect();
        steps.sort();
        steps
    }

    #[test]
    fn every_trigger_starts_a_script_whose_first_step_does_not_read_its_text() {
        let sent = queued(|hub| {
            let script = body(
                r#"const a = await agent("What is new?", { bot: "a", required: true }); await output({ target: "notify", text: a });"#,
            );
            let [daily, hook] = triggers();
            for nodes in [vec![daily.clone()], vec![hook.clone()], vec![daily, hook]] {
                let id = created(hub, Graph { nodes: nodes.clone(), ..empty_graph() }, Some(&script));
                for trigger in nodes {
                    assert_eq!(run_from(hub, &id, &trigger.id), ["agent: ", "output: ", "trigger: "]);
                }
            }
        });
        assert!(sent.iter().all(|event| event["event"] != "workflow_run_empty"), "{sent:?}");
    }

    #[test]
    fn a_trigger_no_line_leads_from_starts_nothing_and_is_counted_by_its_kind_only() {
        let sent = queued(|hub| {
            let mut drawn = canvas("p>o");
            drawn.nodes.extend(triggers());
            let id = created(hub, drawn, None);
            assert_eq!(run_from(hub, &id, "s"), ["trigger: "]);
            assert_eq!(run_from(hub, &id, "w"), ["trigger: "]);
        });
        let empty: Vec<_> = sent.iter().filter(|event| event["event"] == "workflow_run_empty").collect();
        assert_eq!(
            empty.iter().map(|event| &event["properties"]["source"]).collect::<Vec<_>>(),
            ["schedule", "webhook"]
        );
        assert!(!format!("{empty:?}").contains("secret"), "{empty:?}");
    }

    #[test]
    fn a_step_run_on_its_own_is_given_only_what_its_text_lines_bring() {
        queued(|hub| {
            let id = created(hub, canvas("t>a:order a>p:order t>o:order m>o"), None);
            start(hub, &id, "r", None, RunSource::Manual, Input::Text("payload"), None).unwrap();
            for (step, given) in [("a", ""), ("p", ""), ("o", "Be brief.")] {
                assert_eq!(run_solo(hub, &id, step, step).unwrap()["step"]["input"], given, "{step}");
            }
        });
    }

    fn row(id: &str, node: &str, status: StepStatus, error: Option<&str>) -> StepRow {
        StepRow {
            label: None,
            phase: None,
            agents: Vec::new(),
            id: id.into(),
            node_id: node.into(),
            attempt: 1,
            request_id: id.into(),
            kind: "agent".into(),
            bot: None,
            status,
            input: String::new(),
            output: None,
            branch: None,
            passes: 1,
            truncated: false,
            error: error.map(str::to_owned),
            started: None,
            ended: None,
        }
    }

    #[test]
    fn workflow_retry_respects_open_runs_prior_attempts_and_spent_budgets() {
        queued(|hub| {
            let id = created(hub, canvas("t>p"), None);
            let started = start(hub, &id, "r", None, RunSource::Manual, Input::Text(""), None).unwrap();
            let mut run = load_run(&hub.store, started["run"]["id"].as_str().unwrap()).unwrap().unwrap();
            let steps = [
                row("old", "a", StepStatus::Failed, None),
                row("new", "a", StepStatus::Done, None),
                row("prior", "call-1#prior", StepStatus::Failed, None),
                row("current", "call-1", StepStatus::Failed, None),
            ];
            let eligible = |run: &RunRow| {
                let mut shown = vec![json!({}); steps.len()];
                mark_retryable(&hub.store, run, &steps, &mut shown).unwrap();
                shown.iter().map(|s| s["canRetry"] == true).collect::<Vec<_>>()
            };
            assert_eq!(eligible(&run), [false; 4]);
            run.status = "failed".into();
            assert_eq!(eligible(&run), [false; 4], "the graph still has an open run");
            run.exec = "script".into();
            assert_eq!(eligible(&run), [false, false, false, true]);
            hub.store.with_immediate(|tx| {
                tx.execute("INSERT INTO workflow_budgets(run_id,tokens) VALUES(?1,1)", [&run.id])?;
                tx.execute("INSERT INTO workflow_usage(step_id,tokens,incomplete) SELECT id,1,0 FROM workflow_steps WHERE run_id=?1 LIMIT 1", [&run.id])?;
                Ok(())
            }).unwrap();
            assert_eq!(eligible(&run), [false; 4]);
        });
    }

    #[test]
    fn a_retried_step_that_succeeds_finishes_the_run() {
        let steps = [row("1", "a", StepStatus::Failed, Some("boom")), row("2", "a", StepStatus::Done, None)];
        assert_eq!(outcome(false, &steps), (RunStatus::Done, None));
        let steps = [row("1", "a", StepStatus::Stopped, None), row("2", "a", StepStatus::Done, None)];
        assert_eq!(outcome(false, &steps), (RunStatus::Done, None));
        let steps = [row("1", "a", StepStatus::Done, None), row("2", "b", StepStatus::Failed, Some("boom"))];
        assert_eq!(outcome(false, &steps), (RunStatus::Failed, Some("boom".into())));
        let steps = [row("1", "a", StepStatus::Done, None), row("2", "b", StepStatus::Stopped, None)];
        assert_eq!(outcome(false, &steps), (RunStatus::Stopped, None));
        let steps = [row("1", "a", StepStatus::Stopped, None), row("2", "b", StepStatus::Failed, Some("boom"))];
        assert_eq!(outcome(false, &steps), (RunStatus::Failed, Some("boom".into())));
        let steps = [row("1", "a", StepStatus::Failed, Some("boom"))];
        assert_eq!(outcome(true, &steps), (RunStatus::Stopped, Some("boom".into())));
    }

    #[test]
    fn rows_created_out_of_attempt_order_still_end_on_the_latest_attempt() {
        let attempt = |id, node, n, status, error| StepRow { attempt: n, ..row(id, node, status, error) };
        let rows = vec![
            attempt("z", "a", 2, StepStatus::Done, None),
            attempt("b1", "b", 1, StepStatus::Done, None),
            attempt("y", "a", 1, StepStatus::Failed, Some("boom")),
        ];
        let rows = in_attempt_order(rows);
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["y", "b1", "z"]);
        assert_eq!(outcome(false, &rows), (RunStatus::Done, None));
    }
}

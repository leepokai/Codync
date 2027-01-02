//! Workflow methods. A conflict is a normal answer: the editor resets from it.

use super::str_arg;
use crate::hub::Hub;
use crate::workflows::Graph;
use anyhow::{Context, Result};
use serde_json::Value;
use std::ops::ControlFlow;
use std::sync::Arc;

pub(super) async fn call(hub: &Arc<Hub>, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    if method == "workflowCall" {
        return crate::workflows::tool_call(
            &hub.workflows,
            hub,
            str_arg(&b, "botId")?,
            str_arg(&b, "name")?,
            &b["arguments"],
        )
        .await
        .map(ControlFlow::Break);
    }
    if !method.contains("Workflow") && !method.starts_with("workflow") {
        return Ok(ControlFlow::Continue(b));
    }
    let hub = hub.clone();
    let method = method.to_owned();
    tokio::task::spawn_blocking(move || dispatch(&hub, &method, b)).await?
}

fn dispatch(hub: &Arc<Hub>, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    let answer = match method {
        "previewWorkflowRun" => crate::workflows::worker::preview_run(hub, str_arg(&b, "id")?, &b)?,
        "startReviewedWorkflowRun" => {
            crate::workflows::worker::reviewed_run(hub, str_arg(&b, "id")?, str_arg(&b, "requestId")?, &b)?
        }
        "setWorkflowStarter" => crate::workflows::worker::bind(
            hub,
            str_arg(&b, "id")?,
            b["baseRevision"].as_i64().context("baseRevision is required")?,
            str_arg(&b, "starter")?,
            b.get("overrides"),
        )?,
        "workflowModelNames" => crate::workflows::executor::model_names(hub, None)?,
        "setWorkflowModelNames" => crate::workflows::executor::model_names(hub, Some(&b["modelNames"]))?,
        "previewWorkflowExecution" => crate::workflows::executor::plan(hub, &b)?,
        "workflowSettings" => crate::workflows::slots::settings(hub, None)?,
        "setWorkflowStepsAtOnce" => crate::workflows::slots::settings(hub, Some(&b["stepsAtOnce"]))?,
        "workflowProjectFiles" => crate::workflows::definitions::project::list(&hub.store)?,
        "previewProjectWorkflow" | "approveProjectWorkflow" => hub.workflows.project_file(
            hub,
            str_arg(&b, "root")?,
            str_arg(&b, "file")?,
            if method == "approveProjectWorkflow" { Some(str_arg(&b, "digest")?) } else { None },
        )?,
        "workflowNativeRuns" => crate::workflows::native::list(&hub.store, b["before"].as_i64())?,
        "workflowNativeRun" => crate::workflows::native::detail(&hub.store, str_arg(&b, "runId")?)?,
        "workflowProjects" => crate::workflows::definitions::location::choices(&hub.store)?,
        "moveWorkflowFile" => hub.workflows.move_file(
            hub,
            str_arg(&b, "id")?,
            b["baseRevision"].as_i64().context("baseRevision is required")?,
            match b.get("project") {
                Some(Value::Null) => None,
                Some(Value::String(path)) => Some(path.as_str()),
                _ => anyhow::bail!("project is required"),
            },
        )?,
        "previewWorkflowFile" => hub.workflows.review_file(hub, str_arg(&b, "id")?, None)?,
        "approveWorkflowFile" => hub.workflows.review_file(
            hub,
            str_arg(&b, "id")?,
            Some((str_arg(&b, "digest")?, b["baseRevision"].as_i64().context("baseRevision is required")?)),
        )?,
        "workflows" => {
            let mut page = hub.workflows.list(hub)?;
            if b["includeNative"] == true {
                crate::workflows::native::include(&hub.store, &mut page)?;
            }
            page
        }
        "workflow" => hub.workflows.workflow(hub, str_arg(&b, "id")?, b["reveal"].as_bool().unwrap_or(false))?,
        "createWorkflow" if b["blankDraft"] == true => {
            anyhow::ensure!(b.get("script").is_none() && b.get("triggers").is_none(), "expected a blank workflow");
            let graph = graph_of(&b)?.context("expected an empty graph")?;
            anyhow::ensure!(
                graph.nodes.is_empty() && graph.edges.is_empty() && graph.strokes.is_empty(),
                "expected an empty graph"
            );
            hub.workflows.blank(hub)?
        }
        "discardWorkflowDraft" => hub.workflows.leave_blank(hub, str_arg(&b, "id")?, str_arg(&b, "draftTicket")?)?,
        "createWorkflow" => hub.workflows.create(
            hub,
            b["title"].as_str().unwrap_or(""),
            graph_of(&b)?,
            b["script"].as_str(),
            triggers_of(&b)?,
            None,
        )?,
        "saveWorkflowScript" => hub.workflows.save_script(
            hub,
            str_arg(&b, "id")?,
            b["baseRevision"].as_i64().context("`baseRevision` is required")?,
            b["script"].as_str(),
            triggers_of(&b)?.as_ref(),
        )?,
        "renameWorkflow" => hub.workflows.rename(hub, str_arg(&b, "id")?, str_arg(&b, "title")?)?,
        "deleteWorkflow" => hub.workflows.remove(hub, str_arg(&b, "id")?)?,
        "setWorkflowEnabled" => hub.workflows.set_enabled(
            hub,
            str_arg(&b, "id")?,
            b["enabled"].as_bool().context("`enabled` is required")?,
        )?,
        "saveWorkflowGraph" => {
            let graph = serde_json::from_value(b["graph"].clone()).context("`graph` is required")?;
            hub.workflows.save(
                hub,
                str_arg(&b, "id")?,
                b["baseRevision"].as_i64().context("`baseRevision` is required")?,
                &graph,
            )?
        }
        "workflowVersions" => hub.workflows.versions(hub, str_arg(&b, "id")?)?,
        "workflowVersion" => hub.workflows.version(hub, str_arg(&b, "id")?, str_arg(&b, "versionId")?)?,
        "restoreWorkflowVersion" => {
            crate::workflows::restore(&hub.workflows, hub, str_arg(&b, "id")?, str_arg(&b, "versionId")?)?
        }
        "startWorkflowRun" => crate::workflows::start_request(
            hub,
            str_arg(&b, "id")?,
            str_arg(&b, "requestId")?,
            b["fromNodeId"].as_str(),
            &b,
        )?,
        "stopWorkflowRun" => hub.workflows.stop_run(hub, str_arg(&b, "runId")?)?,
        "decideWorkflowStep" => hub.workflows.decide(
            hub,
            str_arg(&b, "stepId")?,
            b["approved"].as_bool().context("`approved` is required")?,
        )?,
        "workflowRuns" => {
            let before = b["before"].as_object();
            hub.workflows.runs(
                hub,
                str_arg(&b, "id")?,
                b["limit"].as_i64().unwrap_or(20),
                before.and_then(|v| v["startedAt"].as_i64()),
                before.and_then(|v| v["id"].as_str()),
            )?
        }
        "workflowRun" => {
            let id = str_arg(&b, "runId")?;
            let mut response = if let Some(native) = id.strip_prefix("claude:") {
                crate::workflows::native::view(&hub.store, native)?
            } else {
                hub.workflows.run(hub, id)?
            };
            if let Some(steps) = response["run"]["steps"].as_array_mut() {
                summarize(steps);
            }
            response
        }
        "rotateWorkflowWebhook" => hub.workflows.rotate(hub, str_arg(&b, "id")?, str_arg(&b, "nodeId")?)?,
        "runWorkflowStep" => {
            hub.workflows.run_step(hub, str_arg(&b, "id")?, str_arg(&b, "nodeId")?, str_arg(&b, "requestId")?)?
        }
        "workflowStepEntries" => hub.workflows.transcript(hub, str_arg(&b, "stepId")?, b["before"].as_i64())?,
        "workflowStep" => hub.workflows.step(hub, str_arg(&b, "stepId")?)?,
        "stopWorkflowStep" => hub.workflows.stop_step(hub, str_arg(&b, "stepId")?)?,
        "retryWorkflowStep" => crate::workflows::retry_step(hub, str_arg(&b, "stepId")?)?,
        _ => return Ok(ControlFlow::Continue(b)),
    };
    Ok(ControlFlow::Break(answer))
}

fn triggers_of(body: &Value) -> Result<Option<Graph>> {
    if body.get("triggers").is_none() || body["triggers"].is_null() {
        return Ok(None);
    }
    if body["triggers"].is_array() {
        let nodes = serde_json::from_value(body["triggers"].clone()).context("`triggers` is invalid")?;
        return Ok(Some(Graph { nodes, edges: Vec::new(), strokes: Vec::new() }));
    }
    Ok(Some(serde_json::from_value(body["triggers"].clone()).context("`triggers` is invalid")?))
}

fn graph_of(body: &Value) -> Result<Option<Graph>> {
    if body.get("graph").is_none() || body["graph"].is_null() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_value(body["graph"].clone()).context("`graph` is invalid")?))
}

/// Keep action rows reachable even in a large phase. The original list always
/// stays available for graph state, progress and expansion.
fn summarize(steps: &mut [Value]) {
    for group in steps.chunk_by_mut(|a, b| a["phase"] == b["phase"]) {
        if group.len() <= 50 || group[0]["phase"].as_str().is_none_or(str::is_empty) {
            continue;
        }
        let (first, tail) = group.split_at_mut(50);
        let key = first[49]["id"].clone();
        let mut counts = std::collections::BTreeMap::<String, usize>::new();
        for step in tail {
            let Some(state) = step["status"].as_str() else { continue };
            if matches!(state, "approval" | "running" | "failed" | "stopping") {
                continue;
            }
            *counts.entry(state.to_owned()).or_default() += 1;
            step["foldedUnder"] = key.clone();
        }
        if !counts.is_empty() {
            first[49]["moreStates"] = serde_json::to_value(counts).expect("string keys and counts");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn workflow_draft_requires_an_explicit_empty_create_and_returns_the_ticket_only_once() {
        let hub = crate::chat::calls::context::tests::hub();
        let mut request = json!({"title":"Workflow","graph":{"nodes":[],"edges":[],"strokes":[]}});
        let ordinary = dispatch(&hub, "createWorkflow", request.clone()).unwrap().break_value().unwrap();
        assert!(ordinary.get("draftTicket").is_none());
        request["blankDraft"] = json!(true);
        request["script"] = json!("existing script");
        assert!(dispatch(&hub, "createWorkflow", request.clone()).is_err());
        request.as_object_mut().unwrap().remove("script");
        let made = dispatch(&hub, "createWorkflow", request).unwrap().break_value().unwrap();
        let ticket = made["draftTicket"].as_str().unwrap();
        let list = dispatch(&hub, "workflows", json!({})).unwrap().break_value().unwrap();
        assert!(!list.to_string().contains(ticket));
        let leave = json!({"id":made["workflow"]["id"], "draftTicket":ticket});
        let result = dispatch(&hub, "discardWorkflowDraft", leave).unwrap().break_value().unwrap();
        assert_eq!(result["discarded"], true);
    }

    #[test]
    fn a_long_phase_keeps_actions_and_the_next_phase_visible() {
        let mut steps: Vec<_> = (0..56).map(|n| json!({"id":n.to_string(),"phase":"Check","status":"done"})).collect();
        steps[51]["status"] = json!("approval");
        steps[52]["status"] = json!("failed");
        steps[53]["status"] = json!("running");
        steps[54]["status"] = json!("skipped");
        steps[55]["phase"] = json!("Report");
        summarize(&mut steps);
        assert_eq!(steps[49]["moreStates"], json!({"done":1,"skipped":1}));
        assert_eq!(steps[50]["foldedUnder"], "49");
        for i in [48, 49, 51, 52, 53, 55] {
            assert_eq!(steps[i].get("foldedUnder"), None);
        }
    }
}

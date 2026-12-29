//! The local clients review the actual files, not a caller-supplied script.
//! Build the plan again inside the run gate and use those exact bytes.
use super::{Plan, composition, executor, prepare_plan, project};
use crate::hub::Hub;
use crate::workflows::{agent_type, run, service, store};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

fn inspect(hub: &Hub, id: &str, summary: &Value, body: &Value) -> Result<(Plan, Value)> {
    ensure!(
        summary["source"] == "script" && summary["revision"] == body["baseRevision"],
        "This workflow was edited somewhere else"
    );
    let starter = body["starter"].as_str().context("choose a workflow starter first")?;
    let (plan, cfg) = prepare_plan(hub, id, summary, starter, body.get("overrides"))?;
    let src = summary["script"].as_str().context("missing script")?;
    let mut steps = Vec::new();
    for r in composition::requests(src, &plan.children)? {
        if r.isolation.is_some() {
            let folder = project(&cfg, &plan.binding.file)?;
            ensure!(crate::chat::work::in_repo(folder), "choose a git project for the workflow starter");
        }
        let (chosen, source) = plan.binding.overrides.apply(&r);
        let request = agent_type::model(&plan.types, chosen)?;
        let mut step = executor::preview(&hub.store, &request, Some(&cfg), &plan.names)?;
        if let Some(source) = source {
            step["source"] = source.into();
        }
        steps.push(step);
    }
    let bytes = serde_json::to_vec(&(id, src, &plan.binding, &steps))?;
    let digest = crate::chat::files::digest_hex(&Sha256::digest(bytes));
    let preview = json!({"digest":digest, "steps":steps, "file":plan.binding.file, "branch":plan.binding.branch,
        "script":src, "children":plan.children.keys().collect::<Vec<_>>()});
    Ok((plan, preview))
}

pub(crate) fn preview_run(hub: &Hub, id: &str, body: &Value) -> Result<Value> {
    let _gate = hub.workflows.enter();
    let (summary, _) = store::load(&hub.store, id)?.context("This workflow was deleted")?;
    let result = inspect(hub, id, &summary, body);
    executor::report(hub, "preview", if result.is_ok() { "ready" } else { "invalid" });
    result.map(|(_, preview)| preview)
}

pub(crate) fn reviewed_run(hub: &Hub, id: &str, request: &str, body: &Value) -> Result<Value> {
    let result = service::start_with(hub, id, request, None, run::Input::Reviewed(body));
    executor::report(
        hub,
        if body["remember"] == true { "remember" } else { "once" },
        if result.is_ok() { "started" } else { "failed" },
    );
    result
}

pub(in crate::workflows) fn authorized(
    hub: &Hub,
    id: &str,
    summary: &Value,
    body: &Value,
) -> Result<(String, Option<String>)> {
    let (plan, preview) = inspect(hub, id, summary, body)?;
    ensure!(preview["digest"] == body["digest"], "This workflow was edited somewhere else");
    let remember = body["remember"].as_bool().context("remember is required")?;
    let saved = remember.then(|| serde_json::to_string(&plan.binding)).transpose()?;
    Ok((serde_json::to_string(&plan)?, saved))
}

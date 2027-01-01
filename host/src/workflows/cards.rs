//! A chat launch mirrors approval steps in that chat. Both buttons decide
//! the same persisted step. An agent permission still goes to its actor.
use crate::hub::Hub;
use crate::store::{Entry, EntryKind, Lane};
use anyhow::{Result, ensure};
use rusqlite::OptionalExtension as _;
use serde_json::Value;

fn key(step: &str) -> String {
    format!("workflow-approval-{step}")
}

pub(crate) fn press(hub: &Hub, card: &Entry, step: &str, option: Option<&str>) -> Result<()> {
    ensure!(card.kind == "permission" && card.id == key(step), "invalid workflow approval");
    if card.data["status"] != "pending" {
        return Ok(());
    }
    ensure!(matches!(option, Some("allow" | "deny") | None), "unknown workflow choice");
    hub.workflows.decide(hub, step, option == Some("allow"))?;
    Ok(())
}

/// Called under the workflow gate. Cover a crash between either write and
/// its matching chat change, and a decision made from the run view.
pub(super) fn sync(hub: &Hub) -> Result<()> {
    let (waiting, closed) = hub.store.with_immediate(|tx| {
        let mut pending = tx.prepare(
            "SELECT s.id,w.home,w.title,r.exec,s.input FROM workflow_returns w
             JOIN workflow_runs r ON r.id=w.run_id JOIN workflow_steps s ON s.run_id=w.run_id
             WHERE s.status='approval' AND s.kind='approval' AND r.status IN ('running','approval')
             AND NOT EXISTS(SELECT 1 FROM entries WHERE id='workflow-approval-' || s.id)")?;
        let waiting=pending.query_map([], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,
            r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut answered=tx.prepare(
            "SELECT e.id,s.status FROM entries e LEFT JOIN workflow_steps s ON s.id=json_extract(e.data,'$.workflowApproval')
             WHERE e.id GLOB 'workflow-approval-*' AND e.kind='permission'
             AND json_extract(e.data,'$.status')='pending' AND s.status IS NOT 'approval'")?;
        let closed=answered.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((waiting,closed))
    })?;
    for (id, status) in closed {
        hub.edit_entry(&id, |entry| {
            if entry.data["status"] != "pending" {
                return Ok(false);
            }
            let allow = status.as_deref() == Some("done");
            entry.data["status"] = if allow { "answered" } else { "cancelled" }.into();
            entry.data["selected"] = if allow { "allow".into() } else { Value::Null };
            Ok(true)
        })?;
    }
    for (step, home, title, exec, input) in waiting {
        if hub.store.bot(&home)?.is_none_or(|row| row.deleted) {
            continue;
        }
        let detail = if exec == "script" {
            input
        } else {
            let info = super::run::step_value(hub, &step)?;
            let question = info["step"]["title"].as_str().unwrap_or_default();
            format!("{question}\n{input}")
        };
        let mut card = crate::agent::bot::action_card(&title, &detail);
        card["workflowApproval"] = step.as_str().into();
        hub.add_entry_once(&key(&step), &Lane::main(&home), EntryKind::Permission, hub.store.max_turn(&home), &card)?;
    }
    Ok(())
}

/// The starting chat can differ from the executing bot. Never read either
/// of these ids from the script or from an agent's request.
pub(crate) fn destination(hub: &Hub, step: &str, kind: EntryKind) -> Result<Option<String>> {
    // Choice cards, shared files and notices stay with their own actor.
    if kind != EntryKind::Permission {
        return Ok(None);
    }
    hub.store.with_immediate(|tx| {
        Ok(tx
            .query_row(
                "SELECT w.home FROM workflow_returns w JOIN workflow_steps s ON s.run_id=w.run_id JOIN bots b ON b.id=w.home AND b.deleted=0 WHERE s.id=?1",
                [step],
                |row| row.get(0),
            )
            .optional()?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};

    #[tokio::test]
    async fn only_permissions_follow_the_origin_and_choices_stay_with_the_executor() {
        let hub = hub();
        hub.store.save_bot(&bot("home", "Origin", "/nowhere")).unwrap();
        hub.store.save_bot(&bot("executor", "Runner", "/nowhere")).unwrap();
        let script = r#"export const meta = {name:"Check"}
await approval(args.input);
return "finished";"#;
        let made = hub.workflows.create(&hub, "Check", None, Some(script), None, None).unwrap();
        let id = made["workflow"]["id"].as_str().unwrap();
        let started = super::super::run::start(
            &hub,
            id,
            "ask",
            None,
            super::super::model::RunSource::Manual,
            super::super::run::Input::Text("Continue?"),
            None,
        )
        .unwrap();
        let run = started["run"]["id"].as_str().unwrap();
        hub.store
            .with_immediate(|tx| {
                tx.execute("INSERT INTO workflow_returns(run_id,home,title) VALUES(?1,'home','Check')", [run])?;
                Ok(())
            })
            .unwrap();
        let detail = super::super::run::run_detail(&hub, run).unwrap();
        let step = detail["run"]["steps"][0]["id"].as_str().unwrap();
        assert_eq!(destination(&hub, step, EntryKind::Permission).unwrap().as_deref(), Some("home"));
        assert_eq!(destination(&hub, step, EntryKind::Notice).unwrap(), None);
    }
}

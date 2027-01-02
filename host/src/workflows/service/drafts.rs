//! Only the creator gets a ticket for a new blank canvas. Losing that
//! ticket (including a Host restart) keeps the file.
use super::{Workflows, detail, emit, store};
use crate::hub::Hub;
use crate::workflows::{Graph, definitions, worker};
use anyhow::{Context, Result};
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::HashSet;

fn next_title(hub: &Hub) -> Result<String> {
    hub.store.with_immediate(|tx| {
        let mut q = tx.prepare("SELECT title FROM workflows WHERE title GLOB 'Workflow*'")?;
        let titles = q.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<HashSet<_>>>()?;
        let mut title = String::from("Workflow");
        for n in 2.. {
            if !titles.contains(&title) {
                break;
            }
            title = format!("Workflow {n}");
        }
        Ok(title)
    })
}

impl Workflows {
    pub(crate) fn blank(&self, hub: &Hub) -> Result<Value> {
        let _gate = self.enter();
        let title = next_title(hub)?;
        let graph = Graph { nodes: vec![], edges: vec![], strokes: vec![] };
        let created = store::create(&hub.store, &title, Some(graph), None, None);
        super::count_created(hub, &created);
        let id = created?;
        let mut answer = detail(hub, &id, false)?;
        let ticket = uuid::Uuid::new_v4().to_string();
        hub.store.with_immediate(|tx| {
            // The workflows table only exists after store migrations have run.
            tx.execute_batch(
                "CREATE TEMP TRIGGER IF NOT EXISTS keep_changed_workflow AFTER UPDATE ON main.workflows
BEGIN DELETE FROM workflow_drafts WHERE id=OLD.id; END;
CREATE TEMP TRIGGER IF NOT EXISTS forget_deleted_workflow AFTER DELETE ON main.workflows
BEGIN DELETE FROM workflow_drafts WHERE id=OLD.id; END;",
            )?;
            let digest = definitions::approved(tx, &id)?.context("missing blank file")?;
            tx.execute("INSERT INTO workflow_drafts VALUES(?1,?2,?3)", params![id, ticket, digest])?;
            Ok(())
        })?;
        answer["draftTicket"] = Value::String(ticket);
        self.changed();
        emit(hub, "graph", &id, &json!({}));
        Ok(answer)
    }

    pub(crate) fn leave_blank(&self, hub: &Hub, id: &str, ticket: &str) -> Result<Value> {
        let _gate = self.enter();
        let discarded = hub
            .store
            .with_immediate(|tx| {
                // Never call the ordinary delete path. It can stop work and remove history.
                let eligible = tx
                    .prepare(
                        "SELECT 1 FROM workflow_drafts d JOIN workflows w ON w.id=d.id
                 JOIN workflow_files f ON f.workflow_id=w.id AND f.digest=d.digest
                 WHERE d.id=?1 AND d.ticket=?2 AND w.revision=1 AND w.source='graph'
                 AND w.enabled=1 AND w.created_at=w.updated_at AND w.next_run_number=1
                 AND w.owner_bot_id IS NULL AND w.strokes_json='[]'
                 AND NOT EXISTS (SELECT 1 FROM workflow_nodes WHERE workflow_id=?1)
                 AND NOT EXISTS (SELECT 1 FROM workflow_edges WHERE workflow_id=?1)
                 AND NOT EXISTS (SELECT 1 FROM workflow_versions WHERE workflow_id=?1)
                 AND NOT EXISTS (SELECT 1 FROM workflow_runs WHERE workflow_id=?1)
                 AND NOT EXISTS (SELECT 1 FROM workflow_steps WHERE workflow_id=?1)
                 AND NOT EXISTS (SELECT 1 FROM workflow_references WHERE workflow_id=?1)
                 AND NOT EXISTS (SELECT 1 FROM workflow_projects WHERE workflow_id=?1)
                 AND NOT EXISTS (SELECT 1 FROM workflow_transfers WHERE workflow_id=?1)
                 AND NOT EXISTS (SELECT 1 FROM workflow_upgrades WHERE workflow_id=?1)
                 AND NOT EXISTS (SELECT 1 FROM kv WHERE k=?3)
                 AND NOT EXISTS (SELECT 1 FROM bots WHERE json_extract(config,'$.workflow')=?1)",
                    )?
                    .exists(params![id, ticket, worker::key(id)])?;
                tx.execute("DELETE FROM workflow_drafts WHERE id=?1 AND ticket=?2", params![id, ticket])?;
                if !eligible {
                    return Ok(Ok(false));
                }
                // Verify the actual file against the creation digest before retiring it.
                // Commit ticket consumption even when the file check fails. Return the error to the caller.
                if let Err(error) = definitions::read(tx, id) {
                    return Ok(Err(error));
                }
                definitions::retire(tx, id)?;
                tx.execute("DELETE FROM workflows WHERE id=?1", [id])?;
                Ok(Ok(true))
            })
            .and_then(std::convert::identity);
        let outcome = match discarded {
            Ok(true) => "discarded",
            Ok(false) => "kept",
            Err(_) => "unavailable",
        };
        let props = serde_json::Map::from_iter([("outcome".to_owned(), outcome.into())]);
        crate::analytics::capture(hub, crate::analytics::Event::WorkflowDraftClosed, props);
        let discarded = discarded?;
        if discarded {
            definitions::cleanup(&hub.store);
            self.changed();
            emit(hub, "deleted", id, &json!({}));
        }
        Ok(json!({"discarded":discarded}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};

    fn make(hub: &Hub, title: &str) -> (String, String) {
        let reply = hub.workflows.blank(hub).unwrap();
        assert_eq!(reply["workflow"]["title"], title);
        (reply["workflow"]["id"].as_str().unwrap().into(), reply["draftTicket"].as_str().unwrap().into())
    }

    #[test]
    fn workflow_draft_only_the_creator_can_discard_an_untouched_new_canvas() {
        let h = hub();
        let w = &h.workflows;
        let existing = w.create(&h, "Workflow", None, None, None, None).unwrap();
        let old = existing["workflow"]["id"].as_str().unwrap();
        let (id, ticket) = make(&h, "Workflow 2");
        let (_, other) = make(&h, "Workflow 3");
        assert_eq!(w.leave_blank(&h, old, &ticket).unwrap()["discarded"], false);
        assert_eq!(w.leave_blank(&h, &id, &other).unwrap()["discarded"], false);
        assert_eq!(w.list(&h).unwrap()["workflows"].as_array().unwrap().len(), 3);
        assert_eq!(w.leave_blank(&h, &id, &ticket).unwrap()["discarded"], true);
        assert_eq!(w.leave_blank(&h, &id, &ticket).unwrap()["discarded"], false);
        assert!(store::exists(&h.store, old).unwrap());
        assert!(!store::exists(&h.store, &id).unwrap());
        make(&h, "Workflow 2");
    }

    #[test]
    fn workflow_draft_keeps_an_opened_renamed_edited_or_bound_canvas() {
        let h = hub();
        let w = &h.workflows;
        let opened = make(&h, "Workflow");
        w.workflow(&h, &opened.0, false).unwrap();
        let renamed = make(&h, "Workflow 2");
        w.rename(&h, &renamed.0, "Keep").unwrap();
        w.rename(&h, &renamed.0, "Workflow 2").unwrap();
        let edited = make(&h, "Workflow 3");
        w.save(&h, &edited.0, 1, &crate::workflows::default_graph()).unwrap();
        let bound = make(&h, "Workflow 4");
        let mut cfg = bot("editor", "Editor", "/workspace");
        cfg.workflow = Some(bound.0.clone());
        h.store.save_bot(&cfg).unwrap();
        for (id, ticket) in [opened, renamed, edited, bound] {
            assert_eq!(w.leave_blank(&h, &id, &ticket).unwrap()["discarded"], false);
            assert!(store::exists(&h.store, &id).unwrap());
        }
    }

    #[test]
    fn workflow_draft_preserves_an_external_file_edit() {
        let h = hub();
        let (id, ticket) = make(&h, "Workflow");
        let path = std::path::PathBuf::from(std::env::var_os("CODYNC_TEST_HOME").unwrap())
            .join(h.store.kv_get("test.workflow.home").unwrap())
            .join("workflows")
            .join(format!("{id}.js"));
        let original = std::fs::read(&path).unwrap();
        std::fs::write(&path, "// edited").unwrap();
        assert!(h.workflows.leave_blank(&h, &id, &ticket).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "// edited");
        std::fs::write(&path, original).unwrap();
        assert_eq!(h.workflows.leave_blank(&h, &id, &ticket).unwrap()["discarded"], false);
        assert_eq!(h.workflows.list(&h).unwrap()["workflows"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn workflow_draft_keeps_versions_project_files_and_execution_history() {
        for statement in [
            "INSERT INTO workflow_projects(workflow_id,root) VALUES(?1,'unavailable')",
            "INSERT INTO workflow_references(workflow_id,root,file,layout) VALUES(?1,'outside','test.js','{}')",
            "INSERT INTO workflow_runs(id,workflow_id,number,source,idempotency_key,revision,graph_json,status,started_at,updated_at)
             VALUES('r',?1,1,'manual','key',1,'{}','done',1,1)",
            "INSERT INTO workflow_versions(id,workflow_id,revision,kind,graph_json,created_at) VALUES('v',?1,1,'auto','{}',1)",
        ] {
            let h = hub();
            let (id, ticket) = make(&h, "Workflow");
            h.store.with_immediate(|tx| Ok(tx.execute(statement, [&id])?)).unwrap();
            assert_eq!(h.workflows.leave_blank(&h, &id, &ticket).unwrap()["discarded"], false);
            assert_eq!(h.workflows.list(&h).unwrap()["workflows"].as_array().unwrap().len(), 1);
        }
    }
}

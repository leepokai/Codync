use crate::store::Store;
use crate::workflows::{default_graph, script::tests::body, store};
use std::{fs, path::PathBuf};

struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("codync-files-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn open(&self) -> Store {
        Store::open(&self.0.join("codync.db")).unwrap()
    }
    fn folder(&self) -> PathBuf {
        self.0.join("workflows")
    }
    fn files(&self) -> Vec<PathBuf> {
        fs::read_dir(self.folder()).unwrap().map(|p| p.unwrap().path()).collect()
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn a_failed_upgrade_retries_without_losing_the_original_or_rotating_the_hook() {
    let home = Home::new();
    let db = home.open();
    db.save_bot(
        &serde_json::from_value(serde_json::json!({"id":"dev","name":"Dev","backend":"claude","cwd":"/tmp"})).unwrap(),
    )
    .unwrap();
    let personal = store::create(&db, "Private", None, None, None).unwrap();
    let mut graph = default_graph();
    graph.nodes[0].fields.insert("trigger".into(), "webhook".into());
    let id = store::create(&db, "Export", Some(graph.clone()), None, None).unwrap();
    store::save(&db, &id, 1, &graph).unwrap();
    let before = store::load(&db, &id).unwrap().unwrap();
    let versions = store::versions(&db, &id).unwrap();
    let hook = store::published_hooks(&db).pop().unwrap();
    fs::remove_file(home.folder().join(format!("{id}.js"))).unwrap();
    db.with_immediate(|tx|{
        tx.execute("DELETE FROM workflow_files WHERE workflow_id=?1",[&id])?;
        tx.execute("UPDATE workflows SET owner_bot_id='dev',script_text=?2 WHERE id=?1", [&id,before.0["script"].as_str().unwrap()])?;
        tx.execute("UPDATE workflow_nodes SET fields_json=?2,x=?3,y=?4 WHERE workflow_id=?1",rusqlite::params![id,serde_json::to_string(&graph.nodes[0].fields)?,graph.nodes[0].at.x,graph.nodes[0].at.y])?;
        tx.execute("CREATE TRIGGER interrupted BEFORE UPDATE OF script_text ON workflows BEGIN SELECT RAISE(ABORT,'stop'); END",[])?;
        Ok(())
    }).unwrap();
    db.kv_set("schema", "26").unwrap();
    assert!(db.take_over().is_err());
    assert_eq!(db.kv_get("schema").as_deref(), Some("26"));
    let files = home.files();
    assert_eq!(files.len(), 2);
    db.with_immediate(|tx| {
        assert_eq!(
            tx.query_row("SELECT script_text FROM workflows WHERE id=?1", [&id], |r| r.get::<_, String>(0))?,
            before.0["script"]
        );
        tx.execute("DROP TRIGGER interrupted", [])?;
        Ok(())
    })
    .unwrap();
    drop(db);
    let db = home.open();
    db.take_over().unwrap();
    db.take_over().unwrap();
    assert_eq!(home.files(), files);
    assert_eq!(store::load(&db, &id).unwrap().unwrap(), before);
    assert_eq!(store::versions(&db, &id).unwrap(), versions);
    assert_eq!(store::published_hooks(&db).pop().unwrap().key, hook.key);
    assert_eq!(store::owner(&db, &personal).unwrap(), None);
    assert_eq!(store::list_owned(&db, "dev").unwrap().len(), 1);
    assert_eq!(store::list_owned(&db, "other").unwrap(), Vec::<serde_json::Value>::new());
    db.with_immediate(|tx| {
        assert!(tx.query_row(
            "SELECT script_text='' AND strokes_json='[]' FROM workflows WHERE id=?1",
            [&id],
            |r| r.get::<_, bool>(0)
        )?);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_saved_script_and_its_canvas_survive_restart_restore_and_delete() {
    let home = Home::new();
    let db = home.open();
    let id = store::create(&db, "Test", None, None, Some("dev")).unwrap();
    let script = body("  // keep this comment\n  await output({ target: \"notify\", text: \"hello\" });");
    store::save_script(&db, &id, 1, Some(&script), None).unwrap();
    let (summary, graph) = store::load(&db, &id).unwrap().unwrap();
    assert_eq!(summary["script"], script);
    let version = store::versions(&db, &id).unwrap()[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(home.files().len(), 1);
    drop(db);
    let db = home.open();
    assert_eq!(store::load(&db, &id).unwrap().unwrap().1, graph);
    let saved = store::version_snapshot(&db, &id, &version).unwrap();
    assert_eq!(saved.script, script);
    let next = script.replace("hello", "changed");
    store::save_script(&db, &id, 2, Some(&next), None).unwrap();
    store::restore_saved(&db, &id, 3, &saved.graph, &saved.script, &saved.source).unwrap();
    assert_eq!(store::load(&db, &id).unwrap().unwrap().0["script"], script);
    store::remove(&db, &id).unwrap();
    assert_eq!(home.files(), Vec::<PathBuf>::new());
}

#[test]
fn changed_or_missing_files_never_run_from_sqlite() {
    let home = Home::new();
    let db = home.open();
    let id = store::create(&db, "Test", None, None, Some("dev")).unwrap();
    let path = home.files().pop().unwrap();
    let original = fs::read(&path).unwrap();
    fs::write(&path, b"{}").unwrap();
    assert_eq!(store::list(&db).unwrap().len(), 1);
    assert!(store::load(&db, &id).is_err());
    fs::remove_file(&path).unwrap();
    assert!(store::load(&db, &id).is_err());
    fs::write(&path, original).unwrap();
    assert!(store::load(&db, &id).unwrap().is_some());
}

#[cfg(unix)]
#[test]
fn an_owner_cannot_redirect_a_save_into_another_folder() {
    let home = Home::new();
    let db = home.open();
    let other = home.0.join("other");
    fs::create_dir(&other).unwrap();
    fs::create_dir_all(home.folder().parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&other, home.folder()).unwrap();
    for owner in ["dev", "other"] {
        assert!(store::create(&db, "Test", None, None, Some(owner)).is_err());
    }
    assert_eq!(store::list(&db).unwrap(), Vec::<serde_json::Value>::new());
    assert!(fs::read_dir(other).unwrap().next().is_none());
}

#[test]
fn an_external_edit_needs_approval_for_the_exact_bytes() {
    let home = Home::new();
    let db = home.open();
    let id = store::create(&db, "Example", None, None, None).unwrap();
    let file = home.folder().join(format!("{id}.js"));
    let changed = body(r#"  await output({target:"notify", text:"External"})"#);
    fs::write(&file, &changed).unwrap();
    assert!(store::save(&db, &id, 1, &default_graph()).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), changed);
    let preview = store::review_file(&db, &id, None).unwrap();
    let digest = preview["digest"].as_str().unwrap();
    fs::write(&file, changed.replace("External", "Other")).unwrap();
    assert!(store::review_file(&db, &id, Some((digest, 1))).is_err());
    assert!(store::load(&db, &id).is_err());
    fs::write(&file, &changed).unwrap();
    store::review_file(&db, &id, Some((digest, 1))).unwrap();
    assert_eq!(store::load(&db, &id).unwrap().unwrap().0["script"], changed);
}

#[test]
fn a_transaction_failure_after_publication_recovers_the_previous_script() {
    let home = Home::new();
    let db = home.open();
    let id = store::create(&db, "Old", None, None, None).unwrap();
    let old = store::load(&db, &id).unwrap().unwrap();
    db.with_immediate(|tx| {
        tx.execute(
            "CREATE TRIGGER fail_version BEFORE INSERT ON workflow_versions BEGIN SELECT RAISE(ABORT,'disk full'); END",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    let script = body(r#"  await output({target:"notify",text:"Lost"})"#);
    assert!(store::save_script(&db, &id, 1, Some(&script), None).is_err());
    drop(db);
    let db = home.open();
    db.take_over().unwrap();
    assert_eq!(store::load(&db, &id).unwrap().unwrap(), old);
    assert_eq!(home.files().len(), 1);
}

#[test]
fn a_conflicting_destination_pauses_only_that_workflow_and_never_changes_its_owner() {
    let home = Home::new();
    let db = home.open();
    let first = store::create(&db, "Same", None, None, Some("missing")).unwrap();
    let second = store::create(&db, "Same", None, None, None).unwrap();
    let file = home.folder().join(format!("{first}.js"));
    let prior = store::load(&db, &first).unwrap().unwrap();
    let node = &prior.1.nodes[0];
    db.with_immediate(|tx| {
        tx.execute("DELETE FROM workflow_files WHERE workflow_id=?1", [&first])?;
        tx.execute("UPDATE workflows SET script_text=?2 WHERE id=?1", [&first, prior.0["script"].as_str().unwrap()])?;
        tx.execute(
            "UPDATE workflow_nodes SET fields_json=?2,x=?3,y=?4 WHERE workflow_id=?1",
            rusqlite::params![first, serde_json::to_string(&node.fields)?, node.at.x, node.at.y],
        )?;
        Ok(())
    })
    .unwrap();
    db.kv_set("schema", "26").unwrap();
    fs::write(&file, "keep me").unwrap();
    db.take_over().unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "keep me");
    assert!(store::load(&db, &first).is_err());
    assert!(store::load(&db, &second).unwrap().unwrap().0["enabled"].as_bool().unwrap());
    assert_eq!(store::list_owned(&db, "missing").unwrap()[0]["enabled"], false);
    fs::rename(&file, home.0.join("held.js")).unwrap();
    db.take_over().unwrap();
    assert_eq!(store::owner(&db, &first).unwrap().as_deref(), Some("missing"));
    assert_eq!(store::owner(&db, &second).unwrap(), None);
    let restored = store::load(&db, &first).unwrap().unwrap();
    assert_eq!(restored.0["enabled"], false);
    assert_eq!(restored.1, prior.1);
    assert_eq!(store::versions(&db, &first).unwrap().len(), 1);
}

#[test]
fn removing_a_bot_pauses_its_workflow_without_touching_external_edits() {
    let home = Home::new();
    let db = home.open();
    let id = store::create(&db, "Test", None, None, Some("dev")).unwrap();
    let file = home.folder().join(format!("{id}.js"));
    fs::write(&file, "// unfinished").unwrap();
    assert_eq!(store::clear_bot(&db, "dev").unwrap(), vec![id.clone()]);
    assert_eq!(store::owner(&db, &id).unwrap().as_deref(), Some("dev"));
    let listed = store::list_owned(&db, "dev").unwrap();
    assert_eq!(listed[0]["enabled"], false);
    assert_eq!(listed[0]["revision"], 2);
    assert_eq!(fs::read_to_string(file).unwrap(), "// unfinished");
}

#[test]
fn metadata_changes_and_removal_keep_an_unreviewed_script_untouched() {
    let home = Home::new();
    let db = home.open();
    let id = store::create(&db, "Test", None, None, None).unwrap();
    let file = home.folder().join(format!("{id}.js"));
    fs::write(&file, "outside edit").unwrap();
    store::set_enabled(&db, &id, false).unwrap();
    store::rename(&db, &id, "Paused").unwrap();
    let summary = db.with_immediate(|tx| store::metadata(tx, &id)).unwrap().unwrap();
    assert_eq!(summary["title"], "Paused");
    assert_eq!(summary["enabled"], false);
    store::remove(&db, &id).unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), "outside edit");
    assert!(store::load(&db, &id).unwrap().is_none());
}

#[test]
fn fractional_canvas_positions_round_trip_exactly() {
    let home = Home::new();
    let db = home.open();
    let mut graph = default_graph();
    graph.nodes[0].at.x = 128.123_456_789_012_35;
    graph.nodes[0].at.y = 0.300_000_000_000_000_04;
    let id = store::create(&db, "Test", Some(graph.clone()), None, None).unwrap();
    assert_eq!(store::load(&db, &id).unwrap().unwrap().1, graph);
}

#[test]
fn takeover_converts_approved_files_once_and_pauses_ambiguous_scripts() {
    let home = Home::new();
    let db = home.open();
    let mut ids = Vec::new();
    for call in ["agent('dev','read')", "agent(args.input,'read')"] {
        let id = store::create(&db, "T", None, None, None).unwrap();
        let script = format!(
            "export const meta = {{name:'T'}}\nexport default async function ({{agent,args}}) {{\nreturn {call};\n}}"
        );
        db.with_immediate(|tx| {
            tx.execute("UPDATE workflows SET source='script' WHERE id=?1", [&id])?;
            super::write(
                tx,
                &id,
                &super::Definition { graph: default_graph(), script: script.clone(), source: "script".into() },
            )
        })
        .unwrap();
        super::cleanup(&db);
        ids.push((id, script));
    }
    db.with_immediate(|tx| {
        tx.execute("INSERT INTO workflow_runs(id,workflow_id,number,source,idempotency_key,revision,graph_json,status,started_at,updated_at,exec,script_text)
            VALUES('old-run',?1,1,'manual','key',1,'{}','running',1,1,'script',?2)", rusqlite::params![ids[0].0,ids[0].1])?;
        Ok(())
    }).unwrap();
    db.kv_set("schema", "27").unwrap();
    db.take_over().unwrap();
    let first = store::load(&db, &ids[0].0).unwrap().unwrap().0;
    assert!(first["script"].as_str().unwrap().contains("bot: 'dev', required: true"));
    assert_eq!(first["enabled"], true);
    let (status, snapshot): (String, String) = db
        .with_immediate(|tx| {
            Ok(tx.query_row("SELECT status,script_text FROM workflow_runs WHERE id='old-run'", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?)
        })
        .unwrap();
    assert_eq!(status, "failed");
    assert_eq!(first["script"], snapshot);
    let second = store::load(&db, &ids[1].0).unwrap().unwrap().0;
    assert_eq!(second["script"], ids[1].1);
    assert_eq!(second["enabled"], false);
    assert_eq!(second["fileProblem"], "line 3: computed bot id");
    assert!(
        store::save_script(&db, &ids[1].0, second["revision"].as_i64().unwrap(), None, Some(&default_graph())).is_err()
    );
    assert_eq!(store::set_enabled(&db, &ids[1].0, true).unwrap_err().to_string(), "line 3: computed bot id");
    db.take_over().unwrap();
    assert_eq!(store::load(&db, &ids[0].0).unwrap().unwrap().0, first);
    assert_eq!(store::load(&db, &ids[1].0).unwrap().unwrap().0, second);
}

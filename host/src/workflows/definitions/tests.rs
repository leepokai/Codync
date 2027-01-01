mod project_scripts;

use crate::store::Store;
use crate::workflows::{default_graph, script::fixtures::body, store};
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
        &serde_json::from_value(serde_json::json!({"id":"dev","name":"Dev","backend":"claude","cwd":"/nowhere"}))
            .unwrap(),
    )
    .unwrap();
    let personal = store::create(&db, "Private", None, None, None).unwrap();
    let mut graph = default_graph();
    graph.nodes[0].fields.insert("trigger".into(), "webhook".into());
    let id = store::create(&db, "Export", Some(graph.clone()), None, None).unwrap();
    store::save(&db, &id, 1, &graph).unwrap();
    let before = store::load(&db, &id).unwrap().unwrap();
    let versions = store::versions(&db, &id).unwrap();
    let hook = |db: &Store| crate::workflows::hooks::reveal(db, &id, true, "", None).unwrap().pop().unwrap();
    let before_hook = hook(&db);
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
    assert_eq!(hook(&db), before_hook);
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

fn register_project(db: &Store, project: &Home) -> String {
    let root = dunce::canonicalize(&project.0).unwrap().to_str().unwrap().to_owned();
    db.save_bot(
        &serde_json::from_value(
            serde_json::json!({"id":"dev","name":"Dev","backend":"claude","cwd":root,"projects":[root]}),
        )
        .unwrap(),
    )
    .unwrap();
    root
}

#[test]
fn linking_moves_one_script_and_keeps_access_and_history_across_restart() {
    let home = Home::new();
    let project = Home::new();
    let db = home.open();
    let root = register_project(&db, &project);
    let id = store::create(&db, "Test", None, None, Some("dev")).unwrap();
    store::save(&db, &id, 1, &default_graph()).unwrap();
    let versions = store::versions(&db, &id).unwrap();
    let local = home.folder().join(format!("{id}.js"));
    let file = project.0.join(".codync/workflows").join(format!("{id}.js"));
    let data = fs::read(&local).unwrap();
    super::location::transfer(&db, &id, 2, Some(&root)).unwrap();
    let found = super::project::list(&db).unwrap();
    assert_eq!(found["files"][0]["workflowId"], id);
    assert!(super::project::review(&db, &root, &format!(".codync/workflows/{id}.js"), None).is_err());
    assert_eq!(store::load(&db, &id).unwrap().unwrap().0["enabled"], false);
    assert_eq!(fs::read(&file).unwrap(), data);
    assert!(!local.exists());
    drop(db);
    let db = home.open();
    assert_eq!(store::versions(&db, &id).unwrap(), versions);
    assert_eq!(store::owner(&db, &id).unwrap().as_deref(), Some("dev"));
    let script = body(r#"  await output({target:"notify", text:"project"})"#);
    store::save_script(&db, &id, 3, Some(&script), None).unwrap();
    assert!(fs::read_to_string(&file).unwrap().ends_with(&script));
    assert!(!local.exists());
    super::location::transfer(&db, &id, 4, None).unwrap();
    assert!(!file.exists());
    assert!(fs::read_to_string(&local).unwrap().ends_with(&script));
    assert_eq!(store::load(&db, &id).unwrap().unwrap().0["revision"], 5);
}

#[test]
fn a_move_never_replaces_an_existing_file_or_ignores_edits() {
    let home = Home::new();
    let project = Home::new();
    let db = home.open();
    let root = register_project(&db, &project);
    let id = store::create(&db, "Test", None, None, None).unwrap();
    let local = home.folder().join(format!("{id}.js"));
    let file = project.0.join(".codync/workflows").join(format!("{id}.js"));
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "existing").unwrap();
    assert!(super::location::transfer(&db, &id, 1, Some(&root)).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "existing");
    assert!(local.exists());
    fs::remove_file(&file).unwrap();
    assert!(super::location::transfer(&db, &id, 2, Some(&root)).is_err());
    assert!(!file.exists());
    super::location::transfer(&db, &id, 1, Some(&root)).unwrap();
    fs::write(&file, "external").unwrap();
    assert!(store::load(&db, &id).is_err());
    assert!(super::location::transfer(&db, &id, 2, None).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "external");
    assert!(!local.exists());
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

#[test]
fn a_move_recovers_after_publication_and_after_removing_the_source() {
    for removed in [false, true] {
        let home = Home::new();
        let project = Home::new();
        let db = home.open();
        let root = register_project(&db, &project);
        let id = store::create(&db, "Test", None, None, None).unwrap();
        let local = home.folder().join(format!("{id}.js"));
        let destination = project.0.join(".codync/workflows").join(format!("{id}.js"));
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        db.with_immediate(|tx| {
            tx.execute("INSERT INTO workflow_transfers SELECT workflow_id,NULL,?2,digest,'.stage' FROM workflow_files WHERE workflow_id=?1", rusqlite::params![id, root])?;
            Ok(())
        }).unwrap();
        fs::copy(&local, &destination).unwrap();
        if removed {
            fs::remove_file(&local).unwrap();
        }
        drop(db);
        let db = home.open();
        for _ in 0..2 {
            super::cleanup(&db);
            assert_eq!(store::load(&db, &id).unwrap().unwrap().0["revision"], 2);
            assert!(!local.exists());
            assert!(destination.exists());
        }
    }
}

#[cfg(unix)]
#[test]
fn a_project_link_cannot_redirect_the_move_through_a_symlink() {
    let home = Home::new();
    let project = Home::new();
    let other = Home::new();
    let db = home.open();
    let root = register_project(&db, &project);
    let id = store::create(&db, "Test", None, None, None).unwrap();
    std::os::unix::fs::symlink(&other.0, project.0.join(".codync")).unwrap();
    assert!(super::location::transfer(&db, &id, 1, Some(&root)).is_err());
    assert!(home.folder().join(format!("{id}.js")).exists());
    assert!(!other.folder().exists());
}

#[test]
fn losing_a_project_does_not_prevent_removal_or_other_file_cleanup() {
    let home = Home::new();
    let project = Home::new();
    let db = home.open();
    let root = register_project(&db, &project);
    let linked = store::create(&db, "Linked", None, None, None).unwrap();
    super::location::transfer(&db, &linked, 1, Some(&root)).unwrap();
    let moved = project.0.join("offline");
    fs::rename(project.0.join(".codync"), &moved).unwrap();
    db.with_immediate(|tx| {
        tx.execute("INSERT INTO workflow_published VALUES(?1)", [&linked])?;
        Ok(())
    })
    .unwrap();
    let other = store::create(&db, "Other", None, None, None).unwrap();
    store::remove(&db, &other).unwrap();
    assert!(!home.folder().join(format!("{other}.js")).exists());
    store::remove(&db, &linked).unwrap();
    assert_eq!(store::list(&db).unwrap(), Vec::<serde_json::Value>::new());
    assert!(moved.join("workflows").join(format!("{linked}.js")).is_file());
    db.with_immediate(|tx| {
        for table in
            ["workflow_projects", "workflow_files", "workflow_published", "workflow_retired", "workflow_transfers"]
        {
            assert!(!tx.prepare(&format!("SELECT 1 FROM {table} WHERE workflow_id=?1"))?.exists([&linked])?);
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn upgrade_changes_only_approved_project_files_in_place() {
    let home = Home::new();
    let project = Home::new();
    let db = home.open();
    let root = register_project(&db, &project);
    let mut paths = Vec::new();
    for _ in 0..2 {
        let id = store::create(&db, "Review", None, None, None).unwrap();
        db.with_immediate(|tx| {
            tx.execute("UPDATE workflows SET source='script' WHERE id=?1", [&id])?;
            super::write(tx, &id, &super::Definition {
                graph: default_graph(),
                script: "export const meta = {name:'Review'}\nexport default async function ({args}) {return args.input;}".into(),
                source: "script".into(),
            })
        }).unwrap();
        super::cleanup(&db);
        super::location::transfer(&db, &id, 1, Some(&root)).unwrap();
        paths.push((project.0.join(".codync/workflows").join(format!("{id}.js")), id));
    }
    fs::write(&paths[1].0, "// external edit").unwrap();
    db.kv_set("schema", "27").unwrap();
    db.take_over().unwrap();
    super::cleanup(&db);
    let converted = fs::read_to_string(&paths[0].0).unwrap();
    assert!(converted.contains("return args.input;"));
    assert!(!converted.contains("export default"));
    assert_eq!(fs::read_to_string(&paths[1].0).unwrap(), "// external edit");
    assert!(store::load(&db, &paths[1].1).is_err());
    for (_, id) in paths {
        assert!(!home.folder().join(format!("{id}.js")).exists());
    }
}

#[test]
fn a_project_source_never_moves_or_changes_and_edits_require_another_review() {
    let home = Home::new();
    let project = Home::new();
    let db = home.open();
    let root = register_project(&db, &project);
    let dir = project.0.join(".claude/workflows");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("verify.js");
    let first = "export const meta = {name:'Verify'}\nreturn 'first'";
    let next = first.replace("first", "second");
    fs::write(&file, first).unwrap();
    let rows = super::project::list(&db).unwrap();
    assert_eq!(rows["files"][0]["file"], "verify.js");
    assert_eq!(store::list(&db).unwrap(), Vec::<serde_json::Value>::new());
    let preview = super::project::review(&db, &root, "verify.js", None).unwrap();
    let digest = preview["digest"].as_str().unwrap();
    fs::write(&file, &next).unwrap();
    assert!(super::project::review(&db, &root, "verify.js", Some(digest)).is_err());
    fs::write(&file, first).unwrap();
    let approved = super::project::review(&db, &root, "verify.js", Some(digest)).unwrap();
    let id = approved["id"].as_str().unwrap();
    assert!(super::project::review(&db, &root, "verify.js", Some(digest)).is_err());
    assert_eq!(store::list_owned(&db, "dev").unwrap(), Vec::<serde_json::Value>::new());
    assert!(super::location::transfer(&db, id, 1, None).is_err());
    assert!(super::location::transfer(&db, id, 1, Some(&root)).is_err());
    assert!(store::save_script(&db, id, 1, Some(&next), None).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), first);
    assert!(!home.folder().join(format!("{id}.js")).exists());
    drop(db);
    let db = home.open();
    let (wf, mut graph) = store::load(&db, id).unwrap().unwrap();
    assert_eq!(wf["script"], first);
    graph.nodes[0].at.x += 1.;
    store::save(&db, id, 1, &graph).unwrap();
    fs::write(&file, &next).unwrap();
    assert!(store::load(&db, id).is_err());
    let fresh = store::review_file(&db, id, None).unwrap();
    store::review_file(&db, id, Some((fresh["digest"].as_str().unwrap(), 2))).unwrap();
    let (wf, kept) = store::load(&db, id).unwrap().unwrap();
    assert_eq!(wf["revision"], 3);
    assert_eq!(wf["script"], next);
    assert_eq!(kept, graph);
    store::remove(&db, id).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), next);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn project_sources_cannot_follow_a_link_or_escape_a_registered_project() {
    let home = Home::new();
    let db = home.open();
    let project = Home::new();
    let root = register_project(&db, &project);
    let dir = project.0.join(".claude/workflows");
    fs::create_dir_all(&dir).unwrap();
    fs::write(project.0.join("outside.js"), "export const meta = {name:'Test'}\nreturn 1").unwrap();
    std::os::unix::fs::symlink(project.0.join("outside.js"), dir.join("unsafe.js")).unwrap();
    for file in ["unsafe.js", "../../outside.js", "..\\..\\outside.js"] {
        assert!(super::project::review(&db, &root, file, None).is_err());
    }
    assert_eq!(super::project::list(&db).unwrap()["files"], serde_json::json!([]));
}

#[test]
fn a_branch_switch_revokes_project_approval_even_with_identical_javascript() {
    if crate::git::blocking_program().is_none() {
        return;
    }
    let home = Home::new();
    let db = home.open();
    let project = Home::new();
    let root = register_project(&db, &project);
    let dir = project.0.join(".claude/workflows");
    fs::create_dir_all(&dir).unwrap();
    assert!(crate::git::blocking_command(&project.0).args(["init", "-q", "-b", "first"]).status().unwrap().success());
    fs::write(dir.join("task.js"), "export const meta = {name:'Test'}\nreturn 1").unwrap();
    let preview = super::project::review(&db, &root, "task.js", None).unwrap();
    let row = super::project::review(&db, &root, "task.js", Some(preview["digest"].as_str().unwrap())).unwrap();
    let id = row["id"].as_str().unwrap();
    let original = fs::read(dir.join("task.js")).unwrap();
    let previous = super::digest_of(&original);
    db.with_immediate(|tx| {
        tx.execute("UPDATE workflow_files SET digest=?2 WHERE workflow_id=?1", rusqlite::params![id, previous])?;
        Ok(())
    })
    .unwrap();
    fs::write(dir.join("task.js"), "export const meta = {name:'Test'}\nreturn 2").unwrap();
    assert!(store::load(&db, id).is_err());
    fs::write(dir.join("task.js"), original).unwrap();
    assert!(store::load(&db, id).unwrap().is_some());
    assert_ne!(db.with_immediate(|tx| super::approved(tx, id)).unwrap(), Some(previous));
    assert!(
        crate::git::blocking_command(&project.0)
            .args(["symbolic-ref", "HEAD", "refs/heads/other"])
            .status()
            .unwrap()
            .success()
    );
    assert!(store::load(&db, id).is_err());
}

#[test]
fn a_checkout_needs_its_own_review_even_when_both_sources_have_the_same_name() {
    let home = Home::new();
    let project = Home::new();
    let db = home.open();
    let root = register_project(&db, &project);
    let script = "export const meta = {name:'Verify'}\nreturn 'first'";
    for dir in [".codync/workflows", ".claude/workflows"] {
        fs::create_dir_all(project.0.join(dir)).unwrap();
        fs::write(project.0.join(dir).join("verify.js"), script).unwrap();
    }
    let file = ".codync/workflows/verify.js";
    let rows = super::project::list(&db).unwrap();
    assert_eq!(rows["files"].as_array().unwrap().len(), 2);
    assert_eq!(rows["files"][0]["file"], file);
    let preview = super::project::review(&db, &root, file, None).unwrap();
    let digest = preview["digest"].as_str().unwrap();
    assert!(super::project::review(&db, &root, ".codync/workflows/../verify.js", None).is_err());
    assert!(super::project::review(&db, &root, "verify.js", Some(digest)).is_err());
    let approved = super::project::review(&db, &root, file, Some(digest)).unwrap();
    let id = approved["id"].as_str().unwrap();
    assert_eq!(store::load(&db, id).unwrap().unwrap().0["script"], script);
    fs::write(project.0.join(file), "return 2").unwrap();
    assert!(store::load(&db, id).is_err());
    assert_eq!(store::list_owned(&db, "dev").unwrap(), Vec::<serde_json::Value>::new());
}

#[test]
fn an_unassigned_agent_can_be_saved_and_reopened_but_cannot_run() {
    use crate::workflows::script;
    let home = Home::new();
    let mut graph = script::fixtures::canvas("t>a a>o");
    graph.nodes[1].fields.insert("botId".into(), serde_json::json!(""));
    let db = home.open();
    let id = store::create(&db, "Draft", Some(graph.clone()), None, None).unwrap();
    store::save(&db, &id, 1, &graph).unwrap();
    drop(db);
    let (saved, restored) = store::load(&home.open(), &id).unwrap().unwrap();
    assert_eq!(restored, graph);
    let source = saved["script"].as_str().unwrap();
    script::prepare(crate::workflows::executor::known_harness, source, &graph, "", &|_| panic!("empty bot lookup"))
        .unwrap();
    assert!(script::agent_ids(crate::workflows::executor::known_harness, source).is_err());
    assert!(
        script::requests(crate::workflows::executor::known_harness, source).unwrap()[0]
            .check(crate::workflows::executor::known_harness)
            .is_err()
    );
}

#[test]
fn a_drawable_project_script_keeps_local_triggers_when_saved_and_restored() {
    let home = Home::new();
    let project = Home::new();
    let db = home.open();
    let root = register_project(&db, &project);
    let dir = project.0.join(".claude/workflows");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("verify.js");
    let script = "export const meta = {name:'Verify'}\nawait approval('Continue?')\nreturn ''";
    assert!(crate::workflows::script::draws(crate::workflows::executor::known_harness, script).unwrap());
    fs::write(&file, script).unwrap();
    let preview = super::project::review(&db, &root, "verify.js", None).unwrap();
    let approved = super::project::review(&db, &root, "verify.js", preview["digest"].as_str()).unwrap();
    let id = approved["id"].as_str().unwrap();
    let (_, original) = store::load(&db, id).unwrap().unwrap();
    let mut changed = original.clone();
    changed.nodes[0].fields.insert("trigger".into(), serde_json::json!("webhook"));
    store::save_script(&db, id, 1, Some(script), Some(&changed)).unwrap();
    assert_eq!(store::load(&db, id).unwrap().unwrap().1, changed);
    let history = store::versions(&db, id).unwrap();
    assert!(store::restore_saved(&db, id, 2, &original, &script.replace("Continue?", "Other?"), "script").is_err());
    assert_eq!(store::versions(&db, id).unwrap(), history);
    store::restore_saved(&db, id, 2, &original, script, "script").unwrap();
    let (saved, graph) = store::load(&db, id).unwrap().unwrap();
    assert_eq!(saved["revision"], 3);
    assert_eq!(saved["source"], "script");
    assert_eq!(graph, original);
    assert_eq!(fs::read_to_string(file).unwrap(), script);
}

#[test]
fn project_children_resolve_from_a_noncanonical_starter_folder() {
    let db_home = Home::new();
    let db = db_home.open();
    let project = Home::new();
    let root = register_project(&db, &project);
    let dir = project.0.join(".claude/workflows");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("check.js"), "export const meta={name:'Check'}\nreturn args.input").unwrap();
    let preview = super::project::review(&db, &root, "check.js", None).unwrap();
    super::project::review(&db, &root, "check.js", preview["digest"].as_str()).unwrap();
    let mut cfg = crate::chat::calls::context::tests::bot("dev", "Starter", &root);
    cfg.projects = vec![std::path::Path::new(&root).join(".claude").join("..").to_string_lossy().into_owned()];
    let src =
        "export const meta={name:'Parent'}\nreturn await workflow({scriptPath:'.claude/workflows/check.js'},args)";
    let id = store::create(&db, "Parent", None, Some(src), None).unwrap();
    let children = crate::workflows::composition::resolve(&db, &id, &cfg, "workflows/parent.js", src).unwrap();
    assert!(children.contains_key(".claude/workflows/check.js"));
}

#[test]
fn a_codync_child_blocks_local_fallback_until_the_checkout_is_reviewed() {
    let home = Home::new();
    let db = home.open();
    let project = Home::new();
    let root = register_project(&db, &project);
    let mut cfg = crate::chat::calls::context::tests::bot("dev", "Starter", &root);
    cfg.projects = vec![root.clone()];
    let file = ".codync/workflows/check.js";
    fs::create_dir_all(project.0.join(".codync/workflows")).unwrap();
    fs::write(project.0.join(file), "export const meta={name:'check'}\nreturn 1").unwrap();
    store::create(&db, "check", None, Some("export const meta={name:'check'}\nreturn 2"), None).unwrap();
    let named = "export const meta={name:'Parent'}\nreturn await workflow('check',args)";
    let parent = store::create(&db, "Parent", None, Some(named), None).unwrap();
    let resolve = |src| crate::workflows::composition::resolve(&db, &parent, &cfg, "workflows/parent.js", src);
    assert!(resolve(named).is_err());
    let preview = super::project::review(&db, &root, file, None).unwrap();
    let approved = super::project::review(&db, &root, file, preview["digest"].as_str()).unwrap();
    assert_eq!(serde_json::to_value(resolve(named).unwrap()).unwrap()["check"]["id"], approved["id"]);
    let explicit =
        "export const meta={name:'Parent'}\nreturn await workflow({scriptPath:'.codync/workflows/check.js'},args)";
    assert_eq!(serde_json::to_value(resolve(explicit).unwrap()).unwrap()[file]["id"], approved["id"]);
}

#[test]
fn a_project_unavailable_to_both_workflow_sources_appears_only_once() {
    let home = Home::new();
    let db = home.open();
    // Neither directory can be scanned inside the host data folder.
    let root = register_project(&db, &home);
    assert_eq!(super::project::list(&db).unwrap()["unavailable"], serde_json::json!([root]));
}

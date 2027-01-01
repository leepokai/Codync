// Run the repository scripts in place. Only the temporary store records approvals.
// Drive the engine directly so no prompt can reach an agent or publish anything.
use super::Home;
use crate::workflows::{
    composition, definitions::project, script, script_child::WorkerCall, script_run::Engine, worker,
};
use serde_json::{Value, json};
use std::path::Path;

fn run(parent: &str, replies: Vec<(&str, Value)>) -> Value {
    let home = Home::new();
    let db = home.open();
    let root = dunce::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()).unwrap();
    let root = root.to_str().unwrap();
    let mut cfg = crate::chat::calls::context::tests::bot("dev", "Starter", root);
    cfg.projects = vec![root.into()];
    db.save_bot(&cfg).unwrap();
    let approve = |file| {
        let preview = project::review(&db, root, file, None).unwrap();
        let approved = project::review(&db, root, file, preview["digest"].as_str()).unwrap();
        (approved["id"].as_str().unwrap().to_owned(), preview["script"].as_str().unwrap().to_owned())
    };
    approve("after-code-change.js");
    let (id, source) = approve(parent);
    let file = worker::file(&db, &id).unwrap();
    let children = composition::resolve(&db, &id, &cfg, &file, &source).unwrap();
    assert!(children.contains_key("after-code-change"));
    let wrapped = composition::wrap(script::format::parts(&source).unwrap().1, &children).unwrap();
    let mut engine = Engine::start(&wrapped, r#"{"items":[{"kind":"issue","number":42}]}"#, None).unwrap();
    let mut state = engine.slice(vec![]).unwrap();
    for (label, answer) in replies {
        assert_eq!(state.fatal, None, "{label}");
        let mut agents = state.fresh.iter().filter(|step| step.kind == "agent");
        let Some(step) = agents.next() else {
            panic!("missing {label}: {:?}", state.output);
        };
        assert!(agents.next().is_none(), "expected only {label}: {:?}", state.output);
        assert_eq!(step.label, label);
        state = engine
            .slice(vec![WorkerCall {
                index: step.index,
                tokens: 12,
                status: "done".into(),
                output: Some(answer.to_string()),
                error: None,
                schema: step.schema.clone(),
            }])
            .unwrap();
    }
    assert_eq!(state.fatal, None);
    assert!(state.fresh.is_empty(), "unexpected steps: {:?}", state.fresh.iter().map(|s| &s.label).collect::<Vec<_>>());
    serde_json::from_str(state.output.as_deref().unwrap()).unwrap()
}

#[test]
fn release_rechecks_the_gate_only_after_the_nested_walk_passes() {
    for result in ["pass", "fail"] {
        let mut replies = vec![
            (
                "inspect",
                json!({"version":"2.52.1","latest_tag":"v2.52.0","needs_bump":false,"ships_code":true,
                "nothing_to_release":false,"min_app_raised":false,"min_app":"2.51.0","cloud_changed":false,
                "crates_to_bump":[],"notes_missing":[],"open_prs":[]}),
            ),
            (
                "prepare",
                json!({"status":"ready","version":"2.52.1","branch":"release/2.52.1","worktree":"/w","pr":600,"detail":""}),
            ),
            ("gate:1", json!({"status":"not_ready","head":"b".repeat(40),"findings":["clippy"],"detail":""})),
            ("fix:1", json!({"applied":["fixed clippy"],"rerun":[],"refuted":[],"needs_maintainer":[],"tests":"ok"})),
            (
                "plan",
                json!({"tier":"light","reasons":[],"code":true,"subagents":0,
                "e2e":{"walk":true,"wholeSuite":false,"specs":["chat.spec.ts"],"maestro":[]}}),
            ),
            (
                "e2e:1",
                json!({"checks":[{"platform":"linux","flow":"chat","result":result,"detail":"fixture",
                "evidence":"fixture.log"}],"fixes":[],"head":"c".repeat(40)}),
            ),
        ];
        if result == "pass" {
            replies.push(("docs", json!({"status":"none","files":[],"why":"no user change"})));
            replies.push(("gate:2", json!({"status":"ready","head":"c".repeat(40),"findings":[],"detail":""})));
        }
        let report = run("release-pr.js", replies);
        let child = &report["fixes"][0]["afterCodeChange"];
        assert_eq!(child["e2e"]["checks"][0]["result"], result);
        assert_eq!(child["blocked"].is_null(), result == "pass");
        assert_eq!(report["outcome"], if result == "pass" { "ready" } else { "stopped" });
    }
}

#[test]
fn issue_review_only_judges_a_feature_after_a_clean_security_check() {
    for verdict in ["clean", "stop"] {
        let mut replies = vec![
            ("plan", json!({"items":[]})),
            (
                "security:issue:issue#42",
                json!({"verdict":verdict,"findings":[],"scan":[],"checked":"fixture",
                "facts":{"title":"feature","author":"reporter","external":true,"checked_at":"2026-12-17T08:00:00Z","code_links":[]}}),
            ),
        ];
        if verdict == "clean" {
            replies.push(("judge:issue#42", json!({"changed":false,"kind":"feature","approach":"sound",
                "deviations":[],"excessive_reasons":["feature"],"status":"open","contribution":"real","reasons":"feature",
                "summary":"feature request","test_key":"not_a_provider","not_planned_why":"out of scope","author_owes":[],
                "drafts":{"merged":"","changes":"","decide":"ask first"}})));
        }
        let report = run("review-issue-pr.js", replies);
        let item = &report["results"][0];
        assert_eq!(item["security"]["verdict"], verdict);
        assert_eq!(item["outcome"], if verdict == "clean" { "ask" } else { "stop" });
    }
}

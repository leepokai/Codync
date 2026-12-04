use super::*;

#[tokio::test]
async fn task_reports_stop_at_a_custom_budget_and_continue_starts_a_fresh_one() {
    let host = start_host().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/work_agent.py");
    let created = host
        .call(
            "createBot",
            json!({
                "name": "Chain", "backend": "custom", "command": common::python_agent(&agent),
                "connectors": [], "skills": [], "notify": false, "maxTaskHops": 2
            }),
        )
        .await;
    let bot = created["bot"]["id"].as_str().expect("bot id");
    host.call("send", json!({"botId": bot, "text": "TASKCHAIN 5"})).await;
    let first = host.wait_for(bot, |e| e["data"]["continueChain"] == true).await;
    assert_eq!(first["data"]["maxTaskHops"], 2);
    let snapshot = host.call("updateBot", json!({"id": bot})).await;
    assert_eq!(snapshot["bot"]["work"].as_array().expect("tasks").len(), 2);
    host.call("continueChain", json!({"entryId": first["id"]})).await;
    let second = host.wait_for(bot, |e| e["data"]["continueChain"] == true && e["id"] != first["id"]).await;
    let snapshot = host.call("updateBot", json!({"id": bot})).await;
    assert_eq!(snapshot["bot"]["work"].as_array().expect("tasks").len(), 4);
    host.call("updateBot", json!({"id": bot, "maxTaskHops": null})).await;
    host.call("continueChain", json!({"entryId": second["id"]})).await;
    host.wait_for(bot, |e| {
        e["kind"] == "agent" && e["data"]["final"] == true && e["data"]["text"] == "Task chain complete"
    })
    .await;
    let snapshot = host.call("updateBot", json!({"id": bot})).await;
    assert_eq!(snapshot["bot"]["work"].as_array().expect("tasks").len(), 5);
}

#[tokio::test]
async fn unlimited_task_reports_continue_past_the_old_eight_handoff_ceiling() {
    let host = start_host().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/work_agent.py");
    let created = host
        .call(
            "createBot",
            json!({
                "name": "Unlimited", "backend": "custom", "command": common::python_agent(&agent),
                "connectors": [], "skills": [], "notify": false, "maxTaskHops": null
            }),
        )
        .await;
    let bot = created["bot"]["id"].as_str().expect("bot id");
    host.call("send", json!({"botId": bot, "text": "TASKCHAIN 10"})).await;
    host.wait_for(bot, |e| {
        e["kind"] == "agent" && e["data"]["final"] == true && e["data"]["text"] == "Task chain complete"
    })
    .await;
    let snapshot = host.call("updateBot", json!({"id": bot})).await;
    assert_eq!(snapshot["bot"]["work"].as_array().expect("tasks").len(), 10);
    let history = host.call("history", json!({"botId": bot})).await;
    assert!(!history["entries"].as_array().expect("entries").iter().any(|e| e["data"]["continueChain"] == true));
}

#[tokio::test]
async fn each_bots_task_budget_defaults_updates_and_survives_other_edits() {
    let host = start_host().await;
    let first = host.call("createBot", json!({"name": "First", "backend": "claude", "maxTaskHops": 2})).await;
    let second = host.call("createBot", json!({"name": "Second", "backend": "claude"})).await;
    assert_eq!(first["bot"]["maxTaskHops"], 2);
    assert_eq!(second["bot"]["maxTaskHops"], 8);
    let id = first["bot"]["id"].as_str().expect("id");
    for limit in [json!(1), json!(256), json!(u32::MAX), Value::Null] {
        let changed = host.call("updateBot", json!({"id": id, "maxTaskHops": limit})).await;
        assert_eq!(changed["bot"]["maxTaskHops"], limit);
        let renamed = host.call("updateBot", json!({"id": id, "name": "Renamed"})).await;
        assert_eq!(renamed["bot"]["maxTaskHops"], limit, "an older client leaves it untouched");
    }
    for limit in [json!(0), json!(-1), json!(1.5), json!("8"), json!(true), json!(4294967296u64)] {
        let reply = reqwest::Client::new()
            .post(format!("{}/api/updateBot", host.base))
            .bearer_auth(&host.token)
            .json(&json!({"id": id, "maxTaskHops": limit}))
            .send()
            .await
            .expect("reply");
        assert!(!reply.status().is_success(), "invalid budget accepted: {limit}");
    }
    let untouched = host.call("updateBot", json!({"id": second["bot"]["id"]})).await;
    assert_eq!(untouched["bot"]["maxTaskHops"], 8);
}

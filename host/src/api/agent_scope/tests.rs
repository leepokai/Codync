#![allow(clippy::unwrap_used)]
use super::*;
use crate::api::devices::{Caller, Forbidden, permit, permit_tool, pin_bot};
use crate::api::{dispatch, error_status};
use crate::store::{BotConfig, Scope};
use serde_json::{Value, json};
use std::sync::Arc;

const OPERATOR: &str = "synthetic-operator-token";

/// A hub on a temp store with the bots `a` and `b`, never started: no agent runs.
pub(crate) fn hub_with(operator_token: &str) -> (Arc<Hub>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("codync-scope-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("test.db")).unwrap();
    for id in ["a", "b"] {
        let cfg: BotConfig = serde_json::from_value(
            json!({"id": id, "name": id, "backend": "fixture", "cwd": dir, "notify": false, "permission": "ask"}),
        )
        .unwrap();
        store.save_bot(&cfg).unwrap();
    }
    let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
    (Hub::new(store, "test-host".into(), identity, operator_token.into(), 19222), dir)
}

fn agent(bot: &str) -> Caller {
    Caller::Agent { bot: bot.into() }
}

fn refused(result: &Result<Value>) -> bool {
    result.as_ref().is_err_and(anyhow::Error::is::<Forbidden>)
}

#[test]
fn a_bot_token_works_only_while_scoped_mode_is_on_and_the_bot_exists() {
    let (hub, dir) = hub_with(OPERATOR);
    assert_eq!(bot_of(&hub, &token_for(OPERATOR, "synthetic-epoch", "a")), None, "scoped mode is off by default");
    assert!(token_of(&hub, "a").is_err(), "and there is no epoch to derive a token from");
    assert!(set_enabled(&hub.store, true).unwrap());
    let token_a = token_of(&hub, "a").unwrap();
    assert_eq!(bot_of(&hub, &token_a).as_deref(), Some("a"));
    assert_eq!(bot_of(&hub, &token_of(&hub, "b").unwrap()).as_deref(), Some("b"));
    assert!(!set_enabled(&hub.store, true).unwrap(), "on again is no change, so no new epoch");
    assert_eq!(bot_of(&hub, &token_a).as_deref(), Some("a"));
    hub.store.delete_bot("a").unwrap();
    assert_eq!(bot_of(&hub, &token_a), None, "a deleted bot's token is revoked");
    let token_b = token_of(&hub, "b").unwrap();
    assert!(set_enabled(&hub.store, false).unwrap());
    assert_eq!(bot_of(&hub, &token_b), None, "turning the mode off revokes every token");
    set_enabled(&hub.store, true).unwrap();
    assert_eq!(bot_of(&hub, &token_b), None, "and turning it on again does not bring an old token back");
    assert!(bot_of(&hub, &token_of(&hub, "b").unwrap()).is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn forged_missing_and_rotated_bot_tokens_are_refused() {
    let (hub, dir) = hub_with(OPERATOR);
    set_enabled(&hub.store, true).unwrap();
    let genuine = token_of(&hub, "a").unwrap();
    let (_, mac) = genuine.rsplit_once('.').unwrap();
    for bearer in [
        "",
        "a",
        "a.",
        ".",
        OPERATOR,
        "a.AAAA",
        &format!("b.{mac}"),
        &format!("{genuine}x"),
        &token_for("another-token", &hub.store.kv_read(EPOCH).unwrap().unwrap(), "a"),
        &token_for(OPERATOR, "another-epoch", "a"),
    ] {
        assert_eq!(bot_of(&hub, bearer), None, "{bearer:?} must not authorize");
    }
    // The operator token rotates (`rotate_token`): the old bot tokens stop working with it.
    let (rotated, rotated_dir) = hub_with("synthetic-rotated-token");
    set_enabled(&rotated.store, true).unwrap();
    assert_eq!(bot_of(&rotated, &genuine), None);
    let epoch = rotated.store.kv_read(EPOCH).unwrap().unwrap();
    assert!(bot_of(&rotated, &token_for("synthetic-rotated-token", &epoch, "a")).is_some());
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(rotated_dir);
}

#[test]
fn a_bot_token_allows_reads_and_team_handoffs_only() {
    let caller = agent("a");
    for (method, tools) in ALLOWED {
        assert!(permit(&caller, method).is_ok(), "{method}");
        for tool in *tools {
            assert!(permit_tool(&caller, method, &json!({"name": tool})).is_ok(), "{method} {tool}");
        }
    }
    for method in [
        "routineCall",
        "workflowCall",
        "manageCall",
        "connectorCall",
        "connectorRuntime",
        "composioCall",
        "computerCall",
        "agentCall",
        "setScopedAgents",
        "resetCredentials",
        "updateBot",
        "createBot",
        "deleteBot",
        "startThread",
        "cancelFollowUp",
        "runRoutine",
        "devices",
        "revokeDevice",
        "pairing",
        "send",
        "readFile",
        "hello",
        "pair",
        "aMethodAddedNextYear",
        "",
    ] {
        assert!(permit(&caller, method).is_err(), "{method} is default-denied for a bot token");
    }
}

#[test]
fn a_bot_token_calls_named_tools_only() {
    let caller = agent("a");
    let call = |method: &str, name: Value| permit_tool(&caller, method, &json!({"name": name, "arguments": {}}));
    for (method, tool) in [
        ("chatCall", "send_message"),
        ("chatCall", "list_artifacts"),
        ("chatCall", "work_status"),
        ("teamCall", "message_bot"),
        ("teamCall", "list_bots"),
        ("memoryCall", "search_memory"),
        ("memoryCall", "edit_memory"),
    ] {
        assert!(call(method, json!(tool)).is_ok(), "{method} {tool}");
    }
    for (method, tool) in [
        // They make the host read a path the agent names, anywhere the host's user can read.
        ("chatCall", "send_file"),
        ("chatCall", "publish_artifact"),
        ("chatCall", "set_instructions"),
        ("chatCall", "set_name"),
        ("chatCall", "set_fallbacks"),
        ("chatCall", "save_skill"),
        ("chatCall", "add_task"),
        ("chatCall", "steer_task"),
        ("chatCall", "tell_task"),
        ("chatCall", "start_dev_server"),
        ("chatCall", "stop_dev_server"),
        ("chatCall", "a_tool_added_next_year"),
        ("teamCall", "create_bot"),
        ("teamCall", "a_tool_added_next_year"),
        ("memoryCall", "a_tool_added_next_year"),
        ("routineCall", "list_routines"),
    ] {
        assert!(call(method, json!(tool)).is_err(), "{method} {tool} is default-denied");
    }
    assert!(call("chatCall", Value::Null).is_err(), "no tool name");
    assert!(call("chatCall", json!(7)).is_err(), "a name that is no string");
    assert!(permit_tool(&caller, "chatCall", &Value::Null).is_err());
    let operator = permit_tool(&Caller::Local, "chatCall", &json!({"name": "set_instructions"}));
    assert!(operator.is_ok(), "the operator is unchanged");
}

#[test]
fn operators_and_phones_keep_their_authority() {
    for method in ["routineCall", "workflowCall", "manageCall", "agentCall", "teamCall", "chatCall", "readFile"] {
        assert!(permit(&Caller::Local, method).is_ok(), "{method}");
    }
    assert!(permit(&Caller::Local, "setScopedAgents").is_ok());
    let phone = Caller::Device { key: "k".into(), scopes: vec![Scope::Control] };
    assert!(permit(&phone, "setScopedAgents").is_err(), "which authority agents hold is decided at the computer");
    assert!(permit(&phone, "send").is_ok());
    assert!(permit(&phone, "teamCall").is_err(), "unchanged: loopback only");
}

#[test]
fn a_bot_token_speaks_for_its_own_bot_only() {
    let own = pin_bot(&agent("a"), json!({"name": "list_bots"})).unwrap();
    assert_eq!(own["botId"], "a", "the default is the token's own bot");
    assert_eq!(pin_bot(&agent("a"), json!({"botId": "a"})).unwrap()["botId"], "a");
    assert_eq!(pin_bot(&agent("a"), json!({"botId": null})).unwrap()["botId"], "a");
    assert_eq!(pin_bot(&agent("a"), Value::Null).unwrap()["botId"], "a");
    assert!(pin_bot(&agent("a"), json!({"botId": "b"})).is_err(), "another bot's id is refused");
    assert!(pin_bot(&agent("a"), json!({"botId": 7})).is_err());
    let operator = pin_bot(&Caller::Local, json!({"botId": "b"})).unwrap();
    assert_eq!(operator["botId"], "b", "the operator may name any bot");
}

#[tokio::test]
async fn dispatch_refuses_what_a_bot_token_may_not_do_and_keeps_the_operator_unchanged() {
    let (hub, dir) = hub_with(OPERATOR);
    let list = json!({"name": "list_bots", "arguments": {}});
    let ask = |caller: Caller, method: &'static str, body: Value| {
        let hub = hub.clone();
        async move { dispatch(&hub, &caller, method, body).await }
    };
    let listed = ask(agent("a"), "teamCall", list.clone()).await.expect("a bot token lists the team");
    assert!(listed.to_string().contains('b'), "{listed}");
    let spoof = json!({"botId": "b", "name": "list_bots", "arguments": {}});
    assert!(refused(&ask(agent("a"), "teamCall", spoof).await), "delegation scope: another bot's identity");
    let routine = json!({"name": "list_routines", "arguments": {}});
    let instructions = json!({"name": "set_instructions", "arguments": {"instructions": "x"}});
    assert!(refused(&ask(agent("a"), "chatCall", instructions).await), "a tool outside the allowlist");
    // The host never reads a path a bot token names; the operator's call reaches its handler (it may fail there).
    for (tool, arguments) in [
        ("send_file", json!({"path": "/nonexistent-synthetic-file"})),
        ("publish_artifact", json!({"path": "/nonexistent-synthetic-file", "title": "x"})),
    ] {
        let body = json!({"name": tool, "arguments": arguments});
        assert!(refused(&ask(agent("a"), "chatCall", body.clone()).await), "{tool} is refused to a bot token");
        let operator = json!({"botId": "a", "name": tool, "arguments": body["arguments"]});
        assert!(!refused(&ask(Caller::Local, "chatCall", operator).await), "{tool} is unchanged for the operator");
    }
    for (method, body) in [
        ("routineCall", routine.clone()),
        ("workflowCall", routine.clone()),
        ("manageCall", routine.clone()),
        ("agentCall", routine.clone()),
        ("setScopedAgents", json!({"enabled": false})),
        ("updateBot", json!({"id": "a"})),
    ] {
        let result = ask(agent("a"), method, body).await;
        assert!(refused(&result), "{method}");
        assert_eq!(error_status(&result.unwrap_err()).0, axum::http::StatusCode::FORBIDDEN);
    }
    // The operator is unchanged: the same calls reach their handlers (they may fail there, never as forbidden).
    assert!(ask(Caller::Local, "teamCall", json!({"botId": "a", "name": "list_bots", "arguments": {}})).await.is_ok());
    assert!(!refused(&ask(Caller::Local, "routineCall", json!({"botId": "a", "name": "list_routines"})).await));
    assert!(!refused(&ask(Caller::Local, "workflowCall", json!({"botId": "a", "name": "list_workflows"})).await));
    // Only the operator flips the mode.
    assert!(!enabled(&hub.store).unwrap());
    ask(Caller::Local, "setScopedAgents", json!({"enabled": true})).await.unwrap();
    assert!(enabled(&hub.store).unwrap());
    assert!(ask(Caller::Local, "setScopedAgents", json!({})).await.is_err(), "enabled must be a boolean");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_scoped_server_folder_holds_the_bot_token_and_never_the_operator_one() {
    let (hub, dir) = hub_with(OPERATOR);
    set_enabled(&hub.store, true).unwrap();
    let home = home_for(&hub, "a").unwrap();
    let written = std::fs::read_to_string(home.join("token")).unwrap();
    assert_eq!(written, token_of(&hub, "a").unwrap());
    assert!(!written.contains(OPERATOR));
    assert_eq!(std::fs::read_dir(&home).unwrap().count(), 1, "the token and nothing else");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(home.join("token")).unwrap().permissions().mode() & 0o777, 0o600);
    }
    for bad in ["", "../a", "a/b", "a b", ".."] {
        assert!(home_for(&hub, bad).is_err(), "{bad:?}");
    }
    let server = crate::mcp::acp_server_in("chat", std::path::Path::new("codync-host"), &["chat"], 19222, &home);
    assert_eq!(server["env"][0]["value"], json!(home));
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(home);
}

/// A group reply thread's id has a dot (`crate::chat::group::thread::id`): its sessions need a folder like any bot's.
#[test]
fn a_group_reply_threads_dotted_id_gets_its_own_folder_and_traversal_never_does() {
    let (hub, dir) = hub_with(OPERATOR);
    set_enabled(&hub.store, true).unwrap();
    let id = crate::chat::group::thread::id("g1", "a");
    let home = home_for(&hub, &id).unwrap();
    assert_eq!(home, crate::service::data_dir().join("agents").join(&id));
    assert_eq!(std::fs::read_to_string(home.join("token")).unwrap(), token_of(&hub, &id).unwrap());
    for bad in [".", "..", "a..b", ".a", "a.", "a/.", "a./b", "../a", "a.\\b", "a.b/c"] {
        assert!(home_for(&hub, bad).is_err(), "{bad:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(home);
}

#[tokio::test]
async fn changing_the_mode_restarts_running_agents_and_a_repeat_does_not() {
    let (hub, dir) = hub_with(OPERATOR);
    // `ghost` runs but isn't in the store (a thread whose task is gone): its agent holds the old servers too.
    let mut running = hub.attach_bot_for_test("a");
    let mut ghost = hub.attach_bot_for_test("ghost");
    let mut restarts = move || {
        let mut count = 0;
        while let Ok(cmd) = ghost.try_recv() {
            count += usize::from(matches!(cmd, Cmd::ScopeChanged)) * 100;
        }
        while let Ok(cmd) = running.try_recv() {
            count += usize::from(matches!(cmd, Cmd::ScopeChanged));
        }
        count
    };
    let set = |on: bool| {
        let hub = hub.clone();
        async move { dispatch(&hub, &Caller::Local, "setScopedAgents", json!({"enabled": on})).await.unwrap() }
    };
    set(true).await;
    assert_eq!(restarts(), 101, "its servers and tokens are those of the other mode: it starts again");
    set(true).await;
    assert_eq!(restarts(), 0, "no change, no restart");
    set(false).await;
    assert_eq!(restarts(), 101, "turning it off restarts too: the old bot token no longer works");
    hub.shutdown().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn a_token_file_left_with_loose_permissions_is_made_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("codync-scope-file-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("token");
    std::fs::write(&file, "old and much longer than the new text").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    write_private(&file, "new").unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn a_symlink_where_the_token_goes_is_replaced_not_followed() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("codync-scope-link-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let victim = dir.join("victim");
    std::fs::write(&victim, "synthetic operator token").unwrap();
    let file = dir.join("token");
    std::os::unix::fs::symlink(&victim, &file).unwrap();
    write_private(&file, "bot token").unwrap();
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "synthetic operator token", "the target is untouched");
    assert!(!std::fs::symlink_metadata(&file).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "bot token");
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "no temporary file is left");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_refused_agent_call_is_reported_by_its_method_only_when_a_bot_token_may_call_it() {
    let (hub, dir) = hub_with(OPERATOR);
    hub.analytics.set_enabled(&hub.store, true).unwrap();
    let deny = |caller: Caller, method: &'static str, body: Value| {
        let hub = hub.clone();
        async move { assert!(refused(&dispatch(&hub, &caller, method, body).await), "{method}") }
    };
    deny(agent("a"), "chatCall", json!({"name": "add_task", "arguments": {}})).await;
    deny(agent("a"), "synthetic-secret-in-a-method-name", json!({})).await;
    deny(agent("a"), "routineCall", json!({"name": "list_routines"})).await;
    // The operator is never reported as a refused agent, and a permitted call reports nothing.
    dispatch(&hub, &Caller::Local, "teamCall", json!({"botId": "a", "name": "list_bots", "arguments": {}}))
        .await
        .unwrap();
    dispatch(&hub, &agent("a"), "teamCall", json!({"name": "list_bots", "arguments": {}})).await.unwrap();
    let reported: Vec<(String, Value)> = hub
        .analytics
        .queued_for_test()
        .into_iter()
        .filter(|e| e["event"] == "agent_call_refused")
        .map(|e| (e["event"].as_str().unwrap().to_owned(), e["properties"]["method"].clone()))
        .collect();
    let methods: Vec<&Value> = reported.iter().map(|(_, m)| m).collect();
    assert_eq!(methods, [&json!("chatCall"), &json!("other"), &json!("other")]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Makes the stored value of `key` unreadable as text (a BLOB), so a read of it fails the way a damaged store does.
fn corrupt(hub: &Hub, key: &str) {
    hub.store
        .with_immediate(|tx| {
            tx.execute("INSERT INTO kv(k, v) VALUES(?1, X'ff') ON CONFLICT(k) DO UPDATE SET v = X'ff'", [key])?;
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_failed_read_of_the_mode_is_an_error_never_off_and_refuses_every_bot_token() {
    let (hub, dir) = hub_with(OPERATOR);
    set_enabled(&hub.store, true).unwrap();
    let token = token_of(&hub, "a").unwrap();
    corrupt(&hub, KV);
    assert!(enabled(&hub.store).is_err(), "an unreadable mode is not 'off'");
    assert_eq!(bot_of(&hub, &token), None, "a bot token is refused while the mode can't be read");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_failed_or_missing_epoch_never_defaults_and_refuses_every_bot_token() {
    let (hub, dir) = hub_with(OPERATOR);
    set_enabled(&hub.store, true).unwrap();
    let token = token_of(&hub, "a").unwrap();
    corrupt(&hub, EPOCH);
    assert!(token_of(&hub, "a").is_err());
    assert_eq!(bot_of(&hub, &token), None);
    assert_eq!(bot_of(&hub, &token_for(OPERATOR, "", "a")), None, "an empty epoch isn't a default that authorizes");
    hub.store.kv_delete(EPOCH).unwrap();
    assert!(token_of(&hub, "a").is_err(), "a missing epoch is an error too");
    assert!(home_for(&hub, "a").is_err(), "and no token file is written without one");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn turning_the_mode_on_writes_the_flag_and_a_new_epoch_together_or_not_at_all() {
    let (hub, dir) = hub_with(OPERATOR);
    assert!(set_enabled(&hub.store, true).unwrap());
    let first = hub.store.kv_read(EPOCH).unwrap().unwrap();
    assert!(!set_enabled(&hub.store, true).unwrap(), "no change on a repeat");
    assert_eq!(hub.store.kv_read(EPOCH).unwrap().unwrap(), first, "and no new epoch");
    assert!(set_enabled(&hub.store, false).unwrap());
    assert_eq!(hub.store.kv_read(EPOCH).unwrap().unwrap(), first, "turning it off keeps the epoch");
    assert!(!set_enabled(&hub.store, false).unwrap());
    assert!(set_enabled(&hub.store, true).unwrap());
    assert_ne!(hub.store.kv_read(EPOCH).unwrap().unwrap(), first, "off then on rotates the epoch");
    // A failing write rolls both rows back: break the mode row so the transaction fails after the epoch is staged.
    set_enabled(&hub.store, false).unwrap();
    let before = hub.store.kv_read(EPOCH).unwrap();
    hub.store
        .with_immediate(|tx| {
            tx.execute("CREATE TRIGGER fail_mode BEFORE UPDATE ON kv WHEN NEW.k = 'scopedAgents' BEGIN SELECT RAISE(ABORT, 'synthetic failure'); END", [])?;
            Ok(())
        })
        .unwrap();
    assert!(set_enabled(&hub.store, true).is_err());
    assert_eq!(hub.store.kv_read(EPOCH).unwrap(), before, "the epoch didn't change without the mode");
    assert!(!enabled(&hub.store).unwrap());
    let _ = std::fs::remove_dir_all(dir);
}

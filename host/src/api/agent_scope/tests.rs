#![allow(clippy::unwrap_used)]
use super::*;
use crate::api::devices::{Caller, Forbidden, permit, pin_bot};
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
    let token = token_for(OPERATOR, "a");
    assert_eq!(bot_of(&hub, &token), None, "scoped mode is off by default");
    set_enabled(&hub.store, true).unwrap();
    assert_eq!(bot_of(&hub, &token).as_deref(), Some("a"));
    assert_eq!(bot_of(&hub, &token_for(OPERATOR, "b")).as_deref(), Some("b"));
    hub.store.delete_bot("a").unwrap();
    assert_eq!(bot_of(&hub, &token), None, "a deleted bot's token is revoked");
    set_enabled(&hub.store, false).unwrap();
    assert_eq!(bot_of(&hub, &token_for(OPERATOR, "b")), None, "turning the mode off revokes every token");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn forged_missing_and_rotated_bot_tokens_are_refused() {
    let (hub, dir) = hub_with(OPERATOR);
    set_enabled(&hub.store, true).unwrap();
    let genuine = token_for(OPERATOR, "a");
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
        &token_for("another-token", "a"),
    ] {
        assert_eq!(bot_of(&hub, bearer), None, "{bearer:?} must not authorize");
    }
    // The operator token rotates (`rotate_token`): the old bot tokens stop working with it.
    let (rotated, rotated_dir) = hub_with("synthetic-rotated-token");
    set_enabled(&rotated.store, true).unwrap();
    assert_eq!(bot_of(&rotated, &genuine), None);
    assert!(bot_of(&rotated, &token_for("synthetic-rotated-token", "a")).is_some());
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(rotated_dir);
}

#[test]
fn a_bot_token_allows_reads_and_team_handoffs_only() {
    let caller = agent("a");
    for method in ALLOWED {
        assert!(permit(&caller, method).is_ok(), "{method}");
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
    assert!(!enabled(&hub.store));
    ask(Caller::Local, "setScopedAgents", json!({"enabled": true})).await.unwrap();
    assert!(enabled(&hub.store));
    assert!(ask(Caller::Local, "setScopedAgents", json!({})).await.is_err(), "enabled must be a boolean");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_scoped_server_folder_holds_the_bot_token_and_never_the_operator_one() {
    let (hub, dir) = hub_with(OPERATOR);
    let home = home_for(&hub, "a").unwrap();
    let written = std::fs::read_to_string(home.join("token")).unwrap();
    assert_eq!(written, token_for(OPERATOR, "a"));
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

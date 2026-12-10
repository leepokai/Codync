use super::*;
use crate::api::dispatch;
use crate::market::{Connector, connectors, save_connectors};
use tokio::sync::mpsc::UnboundedReceiver;

/// A hub with connector `remote` waiting for sign-in, so every check fails, and bot `b` using it.
fn fixture(dir: &std::path::Path) -> (Arc<Hub>, UnboundedReceiver<Cmd>) {
    std::fs::create_dir_all(dir).unwrap();
    let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
    let bot = json!({"id":"b", "name":"B", "backend":"claude", "cwd":"/tmp", "connectors":["remote"]});
    store.save_bot(&serde_json::from_value(bot).unwrap()).unwrap();
    let hub = Hub::new(
        store,
        "test".into(),
        crate::remote::identity::Identity::load_or_create(dir).unwrap(),
        "token".into(),
        0,
    );
    let c: Connector = serde_json::from_value(json!({
        "id":"remote", "name":"Remote", "url":"https://example.com/mcp",
        "headers":{"X-Key":"first"}, "oauth":{}
    }))
    .unwrap();
    save_connectors(&hub.store, &[c]).unwrap();
    let commands = hub.attach_bot_for_test("b");
    (hub, commands)
}

fn refreshed(commands: &mut UnboundedReceiver<Cmd>) -> bool {
    let mut any = false;
    while let Ok(cmd) = commands.try_recv() {
        any |= matches!(cmd, Cmd::RefreshTools);
    }
    any
}

#[tokio::test]
async fn replacing_remote_credentials_invalidates_old_proxies_even_if_verification_fails() {
    let dir = std::env::temp_dir().join(format!("codync-credential-edit-{}", uuid::Uuid::new_v4()));
    let (hub, mut commands) = fixture(&dir);
    let before = connectors(&hub.store).unwrap().remove(0);
    let patch = json!({"id":"remote","fields":{"X-Key":"second"}});
    let error = dispatch(&hub, &Caller::Local, "credentialUpdateConnector", patch.clone()).await.unwrap_err();
    assert!(error.to_string().contains("Sign in"));
    let saved = connectors(&hub.store).unwrap().remove(0);
    assert_ne!(saved.auth_revision, before.auth_revision);
    assert_eq!(saved.headers["X-Key"], "second");
    assert!(refreshed(&mut commands), "the new revision stopped the bot's proxy: it restarts its tools");
    dispatch(&hub, &Caller::Local, "credentialUpdateConnector", patch).await.unwrap_err();
    assert_eq!(
        connectors(&hub.store).unwrap()[0].auth_revision,
        saved.auth_revision,
        "unchanged values keep the revision"
    );
    assert!(!refreshed(&mut commands), "a failed check of the same connection leaves the bot alone");
    let invalid = json!({"id":"remote","fields":{"X-Key":"third","unknown":"bad"}});
    dispatch(&hub, &Caller::Local, "credentialUpdateConnector", invalid).await.unwrap_err();
    assert_eq!(connectors(&hub.store).unwrap(), [saved], "invalid fields save neither values nor revision");
    hub.shutdown().await;
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn remote_edits_refresh_the_bots_whenever_the_revision_moves() {
    let dir = std::env::temp_dir().join(format!("codync-remote-edit-{}", uuid::Uuid::new_v4()));
    let (hub, mut commands) = fixture(&dir);
    let rename = json!({"id":"remote","name":"Renamed"});
    dispatch(&hub, &Caller::Local, "updateConnector", rename).await.unwrap();
    assert!(!refreshed(&mut commands), "a metadata edit runs nothing new");
    let invalid = json!({"id":"remote","url":"https://example.com/other"});
    dispatch(&hub, &Caller::Local, "updateConnector", invalid).await.unwrap_err();
    assert!(!refreshed(&mut commands), "a refused edit saves nothing");
    let headers = json!({"id":"remote","headers":{"X-Key":"second"}});
    let error = dispatch(&hub, &Caller::Local, "updateConnector", headers).await.unwrap_err();
    assert!(error.to_string().contains("Sign in"), "{error}");
    assert!(refreshed(&mut commands), "the saved edit retired the bot's proxy even though its check failed");
    hub.shutdown().await;
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn timeout_changes_refresh_only_bots_using_the_connector_and_their_group_chats() {
    let dir = std::env::temp_dir().join(format!("codync-timeout-{}", uuid::Uuid::new_v4()));
    let (hub, mut bot) = fixture(&dir);
    let before = connectors(&hub.store).unwrap().remove(0);
    let group_id = crate::chat::group::chats::id("room", "b");
    for (id, owner, on) in [(group_id.as_str(), Some("b"), vec!["remote"]), ("other", None, vec![])] {
        let cfg = json!({"id": id, "name": id, "backend": "claude", "cwd": dir, "threadOf": owner, "connectors": on});
        hub.store.save_bot(&serde_json::from_value(cfg).unwrap()).unwrap();
    }
    let mut group = hub.attach_bot_for_test(&group_id);
    let mut other = hub.attach_bot_for_test("other");

    let listed = dispatch(&hub, &Caller::Local, "connectors", json!({})).await.unwrap();
    assert_eq!(listed["items"][0].get("toolTimeoutSec"), Some(&Value::Null), "old records use the default");
    let edit = |timeout| {
        dispatch(&hub, &Caller::Local, "setConnectorTimeout", json!({"id":"remote","toolTimeoutSec":timeout}))
    };
    for (timeout, changed) in [(json!(600), true), (json!(600), false), (Value::Null, true), (Value::Null, false)] {
        let answer = edit(timeout.clone()).await.unwrap();
        assert_eq!(answer["connector"].get("toolTimeoutSec"), Some(&timeout));
        if changed {
            assert!(matches!(bot.try_recv(), Ok(Cmd::RefreshTools)));
            assert!(matches!(group.try_recv(), Ok(Cmd::RefreshTools)));
        }
        assert!(bot.try_recv().is_err() && group.try_recv().is_err() && other.try_recv().is_err());
        let mut expected = before.clone();
        expected.tool_timeout_sec = timeout.as_u64();
        assert_eq!(connectors(&hub.store).unwrap(), [expected]);
    }
    assert_eq!(hub.store.bot("b").unwrap().unwrap().config.connectors, ["remote"]);
    assert_eq!(hub.store.bot("other").unwrap().unwrap().config.connectors, Vec::<String>::new());
    hub.shutdown().await;
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn control_devices_can_only_edit_the_timeout_with_the_narrow_setter() {
    use crate::api::{devices::Forbidden, error_status};
    use crate::store::Scope;

    let dir = std::env::temp_dir().join(format!("codync-timeout-control-{}", uuid::Uuid::new_v4()));
    let (hub, mut bot) = fixture(&dir);
    let mut saved = connectors(&hub.store).unwrap().remove(0);
    saved.registry_name = Some("io.example/remote".into());
    saved.new_auth_revision();
    save_connectors(&hub.store, &[saved.clone()]).unwrap();
    let device = |scopes| Caller::Device { key: "device".into(), scopes };
    let control = device(vec![Scope::Control]);
    let req = json!({"id":"remote","toolTimeoutSec":86400,"url":"https://elsewhere.invalid", "command":"unwanted"});
    for caller in [device(vec![]), device(vec![Scope::Screen]), Caller::Pairing { key: "pairing".into() }] {
        assert!(dispatch(&hub, &caller, "setConnectorTimeout", req.clone()).await.unwrap_err().is::<Forbidden>());
    }
    for method in ["updateConnector", "connectorRuntime", "connectorTarget"] {
        assert!(dispatch(&hub, &control, method, req.clone()).await.unwrap_err().is::<Forbidden>());
    }
    assert!(bot.try_recv().is_err());
    assert_eq!(connectors(&hub.store).unwrap(), [saved.clone()]);

    let answer = dispatch(&hub, &control, "setConnectorTimeout", req).await.unwrap();
    saved.tool_timeout_sec = Some(86400);
    assert_eq!(answer, json!({"connector": saved.public()}));
    assert!(matches!(bot.try_recv(), Ok(Cmd::RefreshTools)));

    let mut invalid = vec![json!({"id":"remote"}), json!({"id":"composio-github","toolTimeoutSec":1})];
    for value in [json!(0), json!(-1), json!(1.5), json!(true), json!("1"), json!(86401), json!(u64::MAX)] {
        invalid.push(json!({"id":"remote","toolTimeoutSec":value}));
    }
    let sealed = hub.store.kv_read("connectors").unwrap();
    for body in invalid {
        let error = dispatch(&hub, &control, "setConnectorTimeout", body).await.unwrap_err();
        assert_eq!(error_status(&error).0, axum::http::StatusCode::BAD_REQUEST);
    }
    assert_eq!(hub.store.kv_read("connectors").unwrap(), sealed);
    assert_eq!(connectors(&hub.store).unwrap(), [saved]);
    assert!(bot.try_recv().is_err());
    hub.shutdown().await;
    std::fs::remove_dir_all(dir).unwrap();
}

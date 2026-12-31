use super::*;
use crate::api::dispatch;
use crate::market::{Connector, connectors, save_connectors};
use tokio::sync::mpsc::UnboundedReceiver;

/// A hub with connector `remote` waiting for sign-in, so every check fails, and bot `b` using it.
fn fixture(dir: &std::path::Path) -> (Arc<Hub>, UnboundedReceiver<Cmd>) {
    std::fs::create_dir_all(dir).unwrap();
    let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
    let bot = json!({"id":"b", "name":"B", "backend":"claude", "cwd":"/nowhere", "connectors":["remote"]});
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
        any |= matches!(cmd, Cmd::RefreshTools(_));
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

/// A key a server refused shows Reconnect in the list until it's replaced; the bridge's report holds no secret.
#[tokio::test]
async fn a_refused_key_needs_reconnect_until_a_new_one_is_saved() {
    let dir = std::env::temp_dir().join(format!("codync-health-{}", uuid::Uuid::new_v4()));
    let (hub, _commands) = fixture(&dir);
    market::update_connectors(&hub.store, |all| {
        all[0].oauth = None;
        all[0].auth_revision = "r1".into();
        Ok(())
    })
    .unwrap();
    let listed = || async {
        let list = dispatch(&hub, &Caller::Local, "connectors", json!({})).await.unwrap();
        list["items"][0].clone()
    };
    assert_eq!(listed().await["needsReconnect"], false);
    let report = json!({"id": "remote", "authRevision": "r1", "state": "rejected", "status": 401});
    let answer = dispatch(&hub, &Caller::Local, "connectorHealth", report).await.unwrap();
    assert_eq!((answer["changed"].clone(), answer["connector"].clone()), (json!(true), json!("custom")));
    let item = listed().await;
    assert_eq!((item["auth"].clone(), item["needsReconnect"].clone()), (json!("none"), json!(true)));
    assert_eq!(item["health"]["status"], 401);
    let phone = Caller::Device { key: "test".into(), scopes: vec![crate::store::Scope::Control] };
    assert!(crate::api::devices::permit(&phone, "connectorHealth").is_err(), "only the bridge on this computer");
    assert!(crate::api::devices::permit(&phone, "connectorRan").is_err(), "only `codync-host mcp local`");
    assert_eq!(dispatch(&hub, &Caller::Local, "connectorRan", json!({"id": "remote"})).await.unwrap(), json!({}));

    let patch = json!({"id": "remote", "fields": {"X-Key": "second"}});
    let _ = dispatch(&hub, &Caller::Local, "credentialUpdateConnector", patch).await;
    let item = listed().await;
    assert_eq!(
        (item["needsReconnect"].clone(), item["health"].clone()),
        (json!(false), Value::Null),
        "a new key clears it"
    );
    hub.shutdown().await;
    std::fs::remove_dir_all(dir).unwrap();
}

/// A chat that started while its connector was paused went without it: the check in Marketplace (or its page) that
/// lists its tools brings it back to that chat too, not only to new ones.
#[tokio::test]
async fn a_check_that_ends_a_pause_refreshes_the_bots_using_it() {
    let dir = std::env::temp_dir().join(format!("codync-pause-check-{}", uuid::Uuid::new_v4()));
    let (hub, mut commands) = fixture(&dir);
    let id = format!("local-{}", uuid::Uuid::new_v4());
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/credential_mcp.py");
    let local = |key: &str| -> Connector {
        serde_json::from_value(json!({
            "id": id, "name": "Local", "command": if cfg!(windows) { "python" } else { "python3" },
            "args": [script], "env": {"API_KEY": key},
        }))
        .unwrap()
    };
    save_connectors(&hub.store, &[local("wrong")]).unwrap();
    let bot = json!({"id":"b", "name":"B", "backend":"claude", "cwd":"/nowhere", "connectors":[id]});
    hub.store.save_bot(&serde_json::from_value(bot).unwrap()).unwrap();
    let pause = || async {
        for _ in 0..3 {
            let failure = json!({"botId":"b", "id": id, "stage":"exited", "error":"it ended"});
            dispatch(&hub, &Caller::Local, "connectorFailed", failure).await.unwrap();
        }
        assert!(market::unavailable::paused_now(&id));
    };
    pause().await;
    let _ = refreshed(&mut commands);

    dispatch(&hub, &Caller::Local, "connectorVerify", json!({"id": id})).await.unwrap_err();
    assert!(market::unavailable::paused_now(&id) && !refreshed(&mut commands), "a failed check leaves the pause");
    save_connectors(&hub.store, &[local("test-private-key")]).unwrap();
    dispatch(&hub, &Caller::Local, "connectorVerify", json!({"id": id})).await.unwrap();
    assert!(!market::unavailable::paused_now(&id), "the check listed its tools");
    assert!(refreshed(&mut commands), "the bot's open session takes it again");
    dispatch(&hub, &Caller::Local, "connectorVerify", json!({"id": id})).await.unwrap();
    assert!(!refreshed(&mut commands), "a check with no pause to end leaves the bot alone");

    pause().await;
    let page = dispatch(&hub, &Caller::Local, "connectorDetails", json!({"id": id})).await.unwrap();
    assert_eq!(page["error"], Value::Null, "{page}");
    assert!(refreshed(&mut commands), "its page's check ends the pause the same way");
    hub.shutdown().await;
    std::fs::remove_dir_all(dir).unwrap();
}

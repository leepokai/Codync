use super::*;
use crate::LockExt;
use crate::remote::cloud::Owner;
use codync_network::{Connector, Node};
use serde_json::Value;
use std::sync::Mutex;

/// A cloud that answers a state pull with `state` and keeps the keys it is sent.
#[derive(Default)]
struct Cloud {
    state: Mutex<Value>,
    sent: Mutex<Vec<Value>>,
    /// It refuses the keys it is sent.
    refuses: std::sync::atomic::AtomicBool,
}

impl Cloud {
    async fn start(self: &Arc<Self>, hub: &Hub) -> String {
        use axum::extract::State;
        use axum::routing::{get, post};
        let app = axum::Router::new()
            .route(
                "/v1/host/state",
                get(|State(c): State<Arc<Self>>| async move { axum::Json(c.state.locked().clone()) }),
            )
            .route(
                "/v1/host/network-keys",
                post(|State(c): State<Arc<Self>>, axum::Json(b): axum::Json<Value>| async move {
                    if c.refuses.load(std::sync::atomic::Ordering::Relaxed) {
                        return Err(axum::http::StatusCode::BAD_REQUEST);
                    }
                    c.sent.locked().push(b["keys"].clone());
                    Ok(axum::Json(json!({})))
                }),
            )
            .with_state(self.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("binds");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serves") });
        hub.store.kv_set("test_cloud_url", &base).expect("saved");
        base
    }

    fn says(&self, user: Option<&str>, mine: &[&str], account: &[&str]) {
        let owner = user.map(|id| json!({"userId": id, "email": null}));
        *self.state.locked() = json!({"owner": owner, "networkKeys": {"mine": mine, "account": account}});
    }
}

const DESK: &str = "aa";

#[tokio::test]
async fn a_computer_is_the_users_own_while_the_account_lists_its_key() {
    let hub = crate::chat::calls::context::tests::hub();
    let cloud = Arc::new(Cloud::default());
    let base = cloud.start(&hub).await;
    let pull = async || cloud::pull(&hub, &base).await.expect("pulled");
    assert!(!is_own(&hub, DESK), "nothing is known yet");

    cloud.says(Some("user_1"), &[], &[DESK]);
    pull().await;
    assert!(is_own(&hub, DESK));
    assert!(!is_own(&hub, "bb"), "another member of the network");
    // The key alone says nothing once this computer is in no account.
    owner::remember(&hub, None).expect("signed out");
    assert!(!is_own(&hub, DESK));

    pull().await;
    assert!(is_own(&hub, DESK));
    let other = Owner { user_id: "user_2".into(), email: None };
    owner::remember(&hub, Some(&other)).expect("moved");
    assert!(!is_own(&hub, DESK), "the old account's computers go with it");

    cloud.says(Some("user_2"), &[], &[DESK]);
    pull().await;
    cloud.says(Some("user_2"), &[], &[]);
    pull().await;
    assert!(!is_own(&hub, DESK), "it left the account");
}

/// Without the event nobody sees that a computer's keys never reach the others.
#[tokio::test]
async fn keys_the_cloud_cannot_hear_count_as_a_network_failure() {
    let hub = crate::chat::calls::context::tests::hub();
    let base = Arc::new(Cloud::default()).start(&hub).await;
    owner::remember(&hub, Some(&Owner { user_id: "user_1".into(), email: None })).expect("signed in");
    // Its host is there, its Worker isn't.
    hub.store.kv_set("test_cloud_url", &format!("{base}/gone")).expect("saved");
    changed(&hub);
    tokio::task::yield_now().await;
    drop(hub.cloud.sending_keys.lock().await);
    let events = analytics::tests::drained(&hub);
    let failed: Vec<_> = events.iter().filter(|e| e["event"] == "network_failed").collect();
    assert_eq!(failed.len(), 1, "{events:?}");
    assert_eq!(failed[0]["properties"]["stage"], "own_keys");
}

/// A cloud from before keys lists none, which takes nothing away.
#[tokio::test]
async fn a_cloud_that_lists_no_keys_changes_nothing() {
    let hub = crate::chat::calls::context::tests::hub();
    let cloud = Arc::new(Cloud::default());
    let base = cloud.start(&hub).await;
    cloud.says(Some("user_1"), &[], &[DESK]);
    cloud::pull(&hub, &base).await.expect("pulled");
    *cloud.state.locked() = json!({"owner": {"userId": "user_1"}});
    cloud::pull(&hub, &base).await.expect("pulled");
    assert!(is_own(&hub, DESK));
}

#[tokio::test]
async fn the_cloud_hears_this_computers_keys_once_all_its_networks_are_up() {
    let hub = crate::chat::calls::context::tests::hub();
    let cloud = Arc::new(Cloud::default());
    let base = cloud.start(&hub).await;
    let folder = std::env::temp_dir().join(format!("codync-own-{}", uuid::Uuid::new_v4()));
    let (node, _inbox) = Node::start(&folder, &Connector::Private).await.expect("starts");
    node.create("desk").expect("a network");
    let key = node.id().to_string();
    let saved = |id: &str| saved::Saved::new(id.into(), id.into(), Connector::Private);
    saved::save(&hub.store, &[saved("home"), saved("work")]).expect("saved");
    hub.network.join_for_test("home", node);

    cloud.says(Some("user_1"), &["old"], &[]);
    cloud::pull(&hub, &base).await.expect("pulled");
    assert!(cloud.sent.locked().is_empty(), "work isn't up: what the cloud has stands");

    saved::save(&hub.store, &[saved("home")]).expect("saved");
    cloud::pull(&hub, &base).await.expect("pulled");
    assert_eq!(*cloud.sent.locked(), [json!([key])]);
    cloud.says(Some("user_1"), &[&key], &[]);
    cloud::pull(&hub, &base).await.expect("pulled");
    assert_eq!(cloud.sent.locked().len(), 1, "it has them");
    for slot in hub.network.slots() {
        slot.node.shutdown().await;
    }
    let _ = std::fs::remove_dir_all(folder);
}

/// The rest of the state (access requests, the assistants) is still taken in.
#[tokio::test]
async fn a_pull_goes_on_when_the_cloud_refuses_this_computers_keys() {
    let hub = crate::chat::calls::context::tests::hub();
    let cloud = Arc::new(Cloud::default());
    let base = cloud.start(&hub).await;
    let folder = std::env::temp_dir().join(format!("codync-own-{}", uuid::Uuid::new_v4()));
    let (node, _inbox) = Node::start(&folder, &Connector::Private).await.expect("starts");
    node.create("desk").expect("a network");
    saved::save(&hub.store, &[saved::Saved::new("home".into(), "home".into(), Connector::Private)]).expect("saved");
    hub.network.join_for_test("home", node);
    cloud.refuses.store(true, std::sync::atomic::Ordering::Relaxed);

    cloud.says(Some("user_1"), &[], &[DESK]);
    cloud::pull(&hub, &base).await.expect("pulled");
    assert!(is_own(&hub, DESK));
    let events = analytics::tests::drained(&hub);
    let failed: Vec<_> = events.iter().filter(|e| e["event"] == "network_failed").collect();
    assert_eq!(failed.len(), 1, "{events:?}");
    assert_eq!(failed[0]["properties"]["stage"], "own_keys");
    for slot in hub.network.slots() {
        slot.node.shutdown().await;
    }
    let _ = std::fs::remove_dir_all(folder);
}

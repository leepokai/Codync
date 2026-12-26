//! What someone is told before a cloud computer's bot gets access to their own computer: a real host, the desk, in one
//! network with a node the test speaks for.

use codync_network::{Agent, AgentKind, Call, Caller, CloudMember, Connector, Node, Reach};
use common::host::Host;
use serde_json::{Value, json};
use std::time::Duration;

const WARNING: &str = "box is a cloud computer. Its provider could use this access too, not only your bot: allow it only if you trust them.";

/// A computer called `box` in the desk's network; `cloud`: it is a cloud computer, and says so.
async fn joined(desk: &Host, cloud: bool) -> (Node, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("codync-cloud-e2e-{}", uuid::Uuid::new_v4()));
    let (node, _inbox) = Node::start(&dir, &Connector::Private).await.expect("start a node");
    let lead = Agent { id: "lead".into(), name: "Lead".into(), about: String::new(), kind: AgentKind::Codync };
    node.set_agents([(lead, Reach::App)]);
    if cloud {
        node.set_clouds(vec![CloudMember { id: node.id(), provider: None }]);
    }
    let invite = desk.call("networkInvite", json!({})).await["invite"].as_str().expect("an invite").to_owned();
    node.join(&invite, "box").await.expect("joined");
    common::eventually("the desk heard what the box offers", Duration::from_secs(20), async || {
        desk.call("networkPeers", json!({})).await["networks"][0]["computers"]
            .as_array()
            .is_some_and(|all| all.iter().any(|c| c["name"] == "box" && c["agents"][0]["id"] == "lead"))
    })
    .await;
    (node, dir)
}

async fn desk() -> Host {
    let desk = Host::start().await;
    desk.call("networkCreate", json!({"name": "desk", "connector": "private"})).await;
    desk
}

/// The box's bot `lead` asks the desk for `wanted`, and the card the desk's lead bot shows for it.
async fn card(desk: &Host, node: &Node, wanted: Value) -> String {
    let call = Call::new(Caller { agent: "lead".into(), session: String::new() }, "request", wanted);
    node.call("desk", call).await.expect("asked").finish(1 << 20).await.expect("answered");
    let mut shown = String::new();
    common::eventually("the card", Duration::from_secs(20), async || {
        let all = desk.snapshot().await;
        let cards = all["entries"].as_array().into_iter().flatten();
        shown = cards.filter(|e| e["kind"] == "permission").map(|e| e["data"].to_string()).collect();
        !shown.is_empty()
    })
    .await;
    shown
}

#[tokio::test]
async fn access_for_a_cloud_computers_bot_is_given_only_after_its_warning() {
    let mut desk = desk().await;
    let (node, dir) = joined(&desk, true).await;
    let folder = desk.home.join("shared");
    std::fs::create_dir_all(&folder).expect("a folder");
    let grant = |bot: &str, shell: bool| json!({"computer": "box", "bot": bot, "files": true, "shell": shell, "folders": [folder]});
    let given = async |desk: &Host| desk.call("remoteGrants", json!({})).await["grants"].as_array().map_or(0, Vec::len);
    for bot in ["lead", "*"] {
        assert_eq!(desk.call("setRemoteGrants", grant(bot, false)).await["confirm"], WARNING, "{bot}");
    }
    assert_eq!(given(&desk).await, 0, "nothing yet");
    let confirmed = |mut body: Value| {
        body["confirmCloud"] = true.into();
        body
    };
    desk.call("setRemoteGrants", confirmed(grant("lead", true))).await;
    assert_eq!(given(&desk).await, 1);
    // Less, or the same again, needs no word; more does.
    assert_eq!(desk.call("setRemoteGrants", grant("lead", false)).await["confirm"], Value::Null);
    assert_eq!(desk.call("setRemoteGrants", grant("lead", true)).await["confirm"], WARNING);

    // Known also while that computer is away, after a restart; what was given stays.
    node.shutdown().await;
    desk.restart(|_| {}).await;
    assert_eq!(given(&desk).await, 1);
    assert_eq!(desk.call("setRemoteGrants", grant("*", false)).await["confirm"], WARNING);
    common::remove_dir(&dir);
}

#[tokio::test]
async fn the_allow_card_says_whose_machine_a_cloud_computer_is() {
    for cloud in [true, false] {
        let desk = desk().await;
        desk.scripted_lead("team_agent.py", "").await;
        let (node, dir) = joined(&desk, cloud).await;
        let card = card(&desk, &node, json!({"files": false, "shell": false, "screen": true, "folders": []})).await;
        assert_eq!(card.contains(WARNING), cloud, "{card}");
        assert!(card.contains("whoever runs its computer"), "said of every other computer: {card}");
        node.shutdown().await;
        common::remove_dir(&dir);
    }
}

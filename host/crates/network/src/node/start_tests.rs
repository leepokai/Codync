use super::{Node, endpoint, locked};
use crate::roster::{Change, Roster, Signed};
use crate::types::Connector;
use iroh::{EndpointAddr, SecretKey};

/// `roster` with one more entry, as a copy from disk or another computer holds it.
fn with(roster: &Roster, entry: &Signed) -> Roster {
    let mut copy = serde_json::to_value(roster).expect("a roster");
    copy["log"].as_array_mut().expect("a log").push(serde_json::to_value(entry).expect("an entry"));
    serde_json::from_value(copy).expect("a roster")
}

#[tokio::test]
async fn an_owner_settles_at_its_start_the_admin_it_removed_before() {
    let dir = std::env::temp_dir().join(format!("codync-network-unit-settle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let desk = endpoint::load_key(&dir).expect("desk's key");
    let (server, laptop, late) = (SecretKey::generate(), SecretKey::generate(), SecretKey::generate());
    let (mut roster, _root) = Roster::create(&desk, "desk".into(), EndpointAddr::new(desk.public()), 1);
    roster.sign(&desk, 2, Change::Admit { id: server.public(), name: "server".into() }).expect("admitted");
    roster.sign(&desk, 3, Change::Promote { id: server.public() }).expect("promoted");
    roster.sign(&server, 4, Change::Admit { id: laptop.public(), name: "laptop".into() }).expect("admitted");
    // Removed before owners settled removals: the log holds the plain removal only.
    let removal = Signed::new(&roster.network, &desk, 5, Change::Remove { id: server.public(), cascade: false });
    with(&roster, &removal).save(&dir).expect("saved");

    let (node, _inbox) = Node::start(&dir, &Connector::Private).await.expect("desk starts");
    let kept = node.inner.roster().expect("a network");
    assert!(kept.is_member(&laptop.public()) && kept.is_removed(&server.public()), "whom it admitted stays");
    assert_eq!(Roster::load(&dir).expect("readable"), Some(kept.clone()), "saved before anyone asks");
    // What the removed admin signs now, with an earlier time, counts on no copy.
    let said = Signed::new(&kept.network, &server, 4, Change::Admit { id: late.public(), name: "late".into() });
    node.inner.merge(&with(&kept, &said)).expect("merged");
    assert!(!locked(&node.inner.roster).as_ref().expect("a network").is_member(&late.public()));
    node.shutdown().await;
    let _ = std::fs::remove_dir_all(dir);
}

//! What a Stop holds back until the turn it stopped is over, and what is counted of it. `stop_late_e2e` has an agent
//! that goes on for a while.

use super::super::queue::turbo_tests::{brings, finish, fixture_dir};
use super::super::test_support::{TurboFixture, turbo_cfg, turbo_test_actor};
use super::super::{Cmd, Done, Queued};
use super::*;
use crate::chat::calls::context::tests::hub;
use codync_network::Access;
use tokio::sync::mpsc;

/// Bot `id` in a turn on the user's message, which its agent has answered and the host hasn't read yet.
async fn in_a_turn(id: &str, done_tx: &mpsc::UnboundedSender<Done>) -> TurboFixture {
    crate::agent::init_runtime();
    let dir = fixture_dir(id);
    let cfg = turbo_cfg(id, &dir, None, false);
    let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
    let lane = fixture.actor.lane.clone();
    fixture.actor.start_turn(lane, &["m1".into()], "work", false, done_tx).await.expect("the turn starts");
    fixture
}

/// What `stop_outlived` says was held back, in order; once per hub.
fn held_back(hub: &Hub) -> Vec<Value> {
    let events = analytics::tests::drained(hub).into_iter().filter(|event| event["event"] == "stop_outlived");
    events.map(|event| event["properties"]["what"].clone()).collect()
}

#[tokio::test]
async fn what_comes_until_a_stopped_turn_is_over_is_held_back_and_counted() {
    let (done_tx, mut done_rx) = mpsc::unbounded_channel();
    let mut fixture = in_a_turn("counted", &done_tx).await;
    let actor = &mut fixture.actor;
    let (hub, id) = (actor.hub.clone(), actor.cfg.id.clone());
    assert!(!actor.comes_late(Outlived::Words) && refuse_late_call(&hub, &id).is_ok(), "nobody stopped it");
    actor.stop().await;
    for what in [Outlived::Words, Outlived::Words, Outlived::Approval] {
        assert!(actor.comes_late(what), "{what:?}");
    }
    assert_eq!(refuse_late_call(&hub, &id).expect_err("it was stopped").to_string(), TOO_LATE);
    brings(actor, Access::Allow);
    actor.on_cmd(Cmd::Records, &done_tx).await;
    finish(&mut fixture, &done_tx, &mut done_rx).await;
    assert!(!fixture.actor.comes_late(Outlived::Words) && refuse_late_call(&hub, &id).is_ok(), "it is over");
    assert_eq!(held_back(&hub), ["words", "approval", "tool", "report"], "words come in pieces, and count once");
}

/// The host stops, or dies, while the turn the user stopped is still ending: the next one finds what that turn had
/// unread, and leaves the chat at rest.
#[tokio::test]
async fn what_a_stopped_turn_had_wakes_nobody_after_a_restart() {
    let (done_tx, mut done_rx) = mpsc::unbounded_channel();
    let mut fixture = in_a_turn("restarted", &done_tx).await;
    finish(&mut fixture, &done_tx, &mut done_rx).await;
    let actor = &mut fixture.actor;
    brings(actor, Access::Allow);
    actor.queue.push_back(Queued::Records);
    Box::pin(actor.next_in_queue(&done_tx)).await;
    assert!(actor.turn.is_some(), "a turn on what came of its talk");
    actor.stop().await;
    conclusion::recover(&actor.hub);
    let left = conclusion::take(&actor.hub, &actor.cfg.id).expect("the next turn reads it");
    assert!(!left.wakes);
}

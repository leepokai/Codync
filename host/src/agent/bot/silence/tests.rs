//! When a silent turn says so, and what rests once it moved on. `tests/silent_turn_e2e.rs` walks the ways out.

use super::super::queue::turbo_tests::fixture_dir;
use super::super::test_support::{TurboFixture, turbo_cfg, turbo_test_actor};
use super::*;
use crate::agent::fallback::failed::Failing;
use crate::agent::fallback::{end_rest, key_of, login, reason};
use crate::chat::calls::context::tests::hub;
use crate::chat::work::Source;
use crate::store::{Fallback, now_ms};
use codync_agent::acp::RpcError;
use codync_network::Access;
use std::path::Path;

/// Bot `id`, or a thread of `thread_of`'s, with a turn its agent has the prompt of.
async fn at_work(id: &str, thread_of: Option<&str>) -> TurboFixture {
    crate::agent::init_runtime();
    let dir = fixture_dir(id);
    let mut fixture = turbo_test_actor(hub(), turbo_cfg(id, &dir, thread_of, false), &dir, Access::Allow, None).await;
    fixture.actor.turn = Some(1);
    fixture.actor.prompt_id = Some(1);
    fixture
}

/// The card's question once nothing has come from the agent for `minutes`.
fn asks_after(actor: &mut Actor, minutes: u64) -> Option<String> {
    actor.silence.since = Instant::now().checked_sub(Duration::from_mins(minutes)).expect("a time before");
    actor.tend_silence();
    let card = actor.hub.store.entry(&actor.silence.card.as_ref()?.id).expect("the card is in the chat");
    Some(card.data["question"].as_str().expect("it asks").to_owned())
}

#[tokio::test]
async fn a_chat_or_thread_the_user_waits_in_says_so_after_a_quarter_of_an_hour() {
    let mut chat = at_work("silent-chat", None).await;
    assert_eq!(asks_after(&mut chat.actor, 14), None);
    let question = asks_after(&mut chat.actor, 16).expect("a card");
    assert!(question.contains("has sent nothing for 16 minutes"), "{question}");
    chat.release_search_path();

    let routine = Source::Routine { id: "routine".into(), run: "run".into() };
    for (source, says) in [(Source::User, true), (Source::Bot, false), (routine, false)] {
        let mut thread = at_work("silent-thread", Some("owner")).await;
        thread.actor.task_source = source;
        assert_eq!(asks_after(&mut thread.actor, 16).is_some(), says, "{:?}", thread.actor.task_source);
        thread.release_search_path();
    }
    let mut step = at_work("silent-step", None).await;
    step.actor.active_workflow = Some("step".into());
    assert_eq!(asks_after(&mut step.actor, 16), None, "its step has a time limit");
}

#[tokio::test]
async fn a_call_under_way_has_an_hour() {
    let mut fixture = at_work("silent-call", None).await;
    let actor = &mut fixture.actor;
    let call = actor.add(EntryKind::Tool, 1, json!({"title": "npm run build", "status": "in_progress"}));
    actor.tools.insert("call".into(), call.expect("the call is in the chat").id);
    assert_eq!(asks_after(actor, 59), None);
    assert!(asks_after(actor, 61).is_some());
}

#[tokio::test]
async fn what_a_turn_waits_for_besides_its_agent_is_no_silence() {
    type Waits = fn(&mut Actor, bool);
    let others: [(&str, Waits); 3] = [
        ("a card of Codync's", |actor, waits| {
            actor.action_cards = waits.then(|| "card".to_owned()).into_iter().collect();
        }),
        ("the answer to a message that joined", |actor, waits| {
            actor.held_done = waits.then(|| Ok(json!({"stopReason": "end_turn"})));
        }),
        ("the stop", |actor, waits| actor.stop_requested = waits),
    ];
    for (what, wait) in others {
        let mut fixture = at_work("silent-waits", None).await;
        let actor = &mut fixture.actor;
        wait(actor, true);
        assert_eq!(asks_after(actor, 16), None, "{what}");
        wait(actor, false);
        actor.tend_silence();
        assert!(actor.silence.card.is_none(), "{what}: the agent's time starts once that is over");
        assert!(asks_after(actor, 16).is_some(), "{what}");
        fixture.release_search_path();
    }
}

#[tokio::test]
async fn an_agent_that_goes_on_by_itself_may_take_twice_as_long_the_next_time() {
    let mut fixture = at_work("silent-slow", None).await;
    let actor = &mut fixture.actor;
    assert!(asks_after(actor, 20).is_some());
    actor.agent_moved();
    let left = actor.hub.store.history(&actor.cfg.id, i64::MAX, 10).expect("the chat reads");
    assert!(left.is_empty(), "the card went: {left:?}");
    assert_eq!(asks_after(actor, 39), None);
    assert!(asks_after(actor, 41).is_some());
    let events = actor.hub.analytics.take_events();
    let told: Vec<_> = events.iter().filter(|event| event["event"] == "turn_went_silent").collect();
    assert_eq!(told.len(), 1, "one for the card that ended: {told:?}");
    assert_eq!((&told[0]["properties"]["outcome"], &told[0]["properties"]["minutes"]), (&json!("spoke"), &json!(20)));
}

#[tokio::test]
async fn the_time_the_computer_slept_is_no_silence() {
    let mut fixture = at_work("silent-asleep", None).await;
    let (actor, (done_tx, _done_rx)) = (&mut fixture.actor, mpsc::unbounded_channel());
    actor.silence.since = Instant::now().checked_sub(Duration::from_mins(16)).expect("a time before");
    actor.ticked_at = now_ms() - 16 * 60_000;
    Box::pin(actor.tend_wake(&done_tx)).await;
    actor.tend_silence();
    assert!(actor.silence.card.is_none(), "its agent had no time to say anything");
    assert!(asks_after(actor, 16).is_some(), "awake, it has the time any agent has");
}

#[test]
fn a_silent_login_rests_for_five_minutes_or_the_one_model_whose_provider_is_silent() {
    let (hub, now, error) = (hub(), now_ms(), anyhow::Error::new(WentSilent));
    assert_eq!(reason::of(&error), Some(Reason::Silent));
    let rested = |cfg: &crate::store::BotConfig| {
        let (passed, rest) = Failing { hub: &hub, chain: cfg, on: cfg }.rest(Reason::Silent, &error, now, |_| false);
        (passed, rest.expect("it rests").until - now)
    };
    let mut cfg = turbo_cfg("silent-rests", Path::new("/nowhere"), None, false);
    assert_eq!(rested(&cfg), (login::of(&cfg), 5 * 60_000));
    cfg.backend = "opencode".into();
    cfg.model = Some("gateway/glm".into());
    assert_eq!(rested(&cfg), (key_of(&cfg), 5 * 60_000), "OpenCode's other providers may answer");
}

/// Bot `id`, which has a second agent, in a turn that its first one has.
async fn with_a_next_agent(id: &str) -> (TurboFixture, mpsc::UnboundedSender<Done>, mpsc::UnboundedReceiver<Done>) {
    crate::agent::init_runtime();
    let dir = fixture_dir(id);
    let mut cfg = turbo_cfg(id, &dir, None, false);
    cfg.fallbacks = vec![Fallback {
        backend: cfg.backend.clone(),
        command: Some(format!("python3 -X utf8 -u '{}'", dir.join("turbo_acp.py").display())),
        ..Fallback::default()
    }];
    let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
    let (actor, (done_tx, done_rx)) = (&mut fixture.actor, mpsc::unbounded_channel());
    let lane = actor.lane.clone();
    actor.start_turn(lane, &["m1".into()], "count the walnuts", false, &done_tx).await.expect("the turn starts");
    (fixture, done_tx, done_rx)
}

/// How each card ended that `turn_went_silent` told of since the last look.
fn ends(actor: &Actor) -> Vec<Value> {
    let events = actor.hub.analytics.take_events();
    events.iter().filter(|e| e["event"] == "turn_went_silent").map(|e| e["properties"]["outcome"].clone()).collect()
}

#[tokio::test]
async fn every_way_a_card_ends_is_told_apart() {
    let (mut fixture, done_tx, _done_rx) = Box::pin(with_a_next_agent("silent-ends")).await;
    let actor = &mut fixture.actor;
    for way in [Way::Wait, Way::StartAgain, Way::MoveOn] {
        actor.silence = Silence::new();
        assert!(asks_after(actor, 16).is_some());
        let card = actor.silence.card.as_ref().expect("it waits");
        let choice = card.ways.iter().find(|(_, is)| *is == way).expect("the card has each way out").0.clone();
        actor.pick_way(&choice).expect("the press counts");
    }
    actor.silence = Silence::new();
    assert!(asks_after(actor, 16).is_some());
    Box::pin(actor.stop_turn()).await;
    assert_eq!(ends(actor), ["kept_waiting", "started_again", "moved_on", "stopped"]);
    fixture.release_search_path();

    let mut fixture = at_work("silent-over", None).await;
    assert!(asks_after(&mut fixture.actor, 16).is_some());
    Box::pin(fixture.actor.turn_ended(Ok(json!({"stopReason": "end_turn"})), &done_tx)).await;
    assert_eq!(ends(&fixture.actor), ["ended"]);
}

fn out_of_usage() -> anyhow::Error {
    RpcError { code: -32603, message: "out of usage".into(), kind: Some("rate_limit".into()) }.into()
}

/// An agent that failed a turn may take it once more when its rest ends before the turn does. The one the user gave up
/// on may not: they had the turn go on without it.
#[tokio::test]
async fn a_turn_doesnt_go_back_to_the_agent_the_user_gave_up_on() {
    let (mut fixture, done_tx, _done_rx) = Box::pin(with_a_next_agent("silent-given-up")).await;
    let actor = &mut fixture.actor;
    assert!(actor.next_agent_after(Reason::Silent).is_some(), "the card offers the next agent");
    assert!(Box::pin(actor.fall_back(&WentSilent.into(), &done_tx)).await, "which takes the turn");
    end_rest(&actor.hub, &actor.base);
    assert_eq!(actor.next_agent_after(Reason::Silent), None, "a card of this one offers no way back");
    assert!(!Box::pin(actor.fall_back(&out_of_usage(), &done_tx)).await, "and no failure leads there");
    let events = actor.hub.analytics.take_events();
    assert!(events.iter().all(|event| event["event"] != "fallback_missed"), "as it should be: {events:?}");
}

/// The agent the turn left first may have come back by the time the next one has been silent for so long. The card then
/// has both ways, and the user picked the one that keeps the turn where it is.
#[tokio::test]
async fn an_agent_started_again_keeps_the_turn_though_the_one_before_it_can_answer_again() {
    let (mut fixture, done_tx, _done_rx) = Box::pin(with_a_next_agent("silent-stays")).await;
    let actor = &mut fixture.actor;
    assert!(Box::pin(actor.fall_back(&out_of_usage(), &done_tx)).await, "the next agent takes the turn");
    assert_eq!(actor.step(), Some(1));
    end_rest(&actor.hub, &actor.base);
    assert!(actor.next_agent_after(Reason::Silent).is_some(), "the card offers to go back to the first one");
    Box::pin(actor.start_again("", &done_tx)).await;
    assert_eq!(actor.step(), Some(1), "the agent that was started again has the message");
}

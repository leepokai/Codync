//! When a silent turn says so, how its card ends, and what is kept of the turn and of its agent after a press.
//! `tests/silent_turn_e2e.rs` walks the ways out.

use super::super::background_tasks::{AgentTurn, OwnTurn};
use super::super::inflight::Inflight;
use super::super::queue::turbo_tests::fixture_dir;
use super::super::rebase::Rebase;
use super::super::test_support::{SID, TurboFixture, turbo_cfg, turbo_test_actor};
use super::*;
use crate::agent::fallback::failed::Failing;
use crate::agent::fallback::{end_rest, key_of, login, reason};
use crate::analytics::RebaseCause;
use crate::chat::calls::context::tests::hub;
use crate::chat::work::Source;
use crate::store::{Fallback, now_ms};
use codync_agent::acp::{Incoming, RpcError};
use codync_agent::events::{Event, ModelCall, Update};
use codync_mem::compaction::Cache;
use codync_network::Access;
use std::path::Path;
use tokio::sync::oneshot;

/// Bot `id`, or a thread of `thread_of`'s, with a turn its agent has the prompt of.
async fn at_work(id: &str, thread_of: Option<&str>) -> TurboFixture {
    crate::agent::init_runtime();
    let dir = fixture_dir(id);
    let mut fixture = turbo_test_actor(hub(), turbo_cfg(id, &dir, thread_of, false), &dir, Access::Allow, None).await;
    fixture.actor.turn = Some(1);
    fixture.actor.prompt_id = Some(1);
    fixture
}

/// Nothing has come from the agent for `minutes`.
fn silent_for(actor: &mut Actor, minutes: u64) {
    actor.silence.since = Instant::now().checked_sub(Duration::from_mins(minutes)).expect("a time before");
}

/// The card's question once nothing has come from the agent for `minutes`.
fn asks_after(actor: &mut Actor, minutes: u64) -> Option<String> {
    silent_for(actor, minutes);
    actor.tend_silence();
    let card = actor.hub.store.entry(&actor.silence.card.as_ref()?.id).expect("the card is in the chat");
    Some(card.data["question"].as_str().expect("it asks").to_owned())
}

/// What the events named `name` that `actor` sent say in `property`.
fn told(actor: &Actor, name: &str, property: &str) -> Vec<Value> {
    let events = actor.hub.analytics.take_events();
    events.iter().filter(|event| event["event"] == name).map(|event| event["properties"][property].clone()).collect()
}

#[tokio::test]
async fn a_chat_or_thread_the_user_waits_in_says_so_after_a_quarter_of_an_hour() {
    let mut chat = at_work("silent-chat", None).await;
    assert_eq!(asks_after(&mut chat.actor, 14), None);
    let question = asks_after(&mut chat.actor, 16).expect("a card");
    assert!(question.contains("has sent nothing for 16 minutes"), "{question}");
    let card =
        chat.actor.hub.store.entry(&chat.actor.silence.card.as_ref().expect("it waits").id).expect("it is there");
    assert_eq!(card.data["ours"], true, "each app says it in its own language");
    let text = card.data["text"].as_str().expect("its words, where there are no buttons");
    assert!(text.ends_with("2. Restart Google Antigravity"), "it asks for a press, not for a reply: {text}");
    chat.release_search_path();

    let routine = Source::Routine { id: "routine".into(), run: "run".into() };
    for (source, says) in [(Source::User, true), (Source::Bot, false), (routine.clone(), false)] {
        let mut thread = at_work("silent-thread", Some("owner")).await;
        thread.actor.task_source = source;
        assert_eq!(asks_after(&mut thread.actor, 16).is_some(), says, "{:?}", thread.actor.task_source);
        thread.release_search_path();
    }
    let mut timed = at_work("silent-timed", None).await;
    timed.actor.active_workflow = Some("step".into());
    assert_eq!(asks_after(&mut timed.actor, 16), None, "a workflow's step has a time limit");
    timed.actor.active_workflow = None;
    timed.actor.task_source = routine;
    assert_eq!(asks_after(&mut timed.actor, 16), None, "and so has a routine's run");
}

/// One that hangs may go on sending what it uses, its options and its commands.
#[tokio::test]
async fn only_what_an_agent_does_breaks_its_silence() {
    let mut fixture = at_work("silent-signs", None).await;
    let actor = &mut fixture.actor;
    actor.turn_session = Some(SID.into());
    let heard = |update: Value| Update::parse(&json!({"sessionId": SID, "update": update}));
    let words = json!({"type": "text", "text": "Looking into it"});
    // GitHub Copilot's alone, and no `session/update`.
    let mut called = heard(Value::Null);
    called.event = Event::ModelCall(ModelCall { input: 1000, cached_read: 0, cached_write: 0, cached_for: None });
    let does = [
        heard(json!({"sessionUpdate": "agent_message_chunk", "content": words})),
        heard(json!({"sessionUpdate": "agent_thought_chunk", "content": words})),
        heard(json!({"sessionUpdate": "tool_call", "toolCallId": "build", "title": "npm run build"})),
        heard(json!({"sessionUpdate": "tool_call_update", "toolCallId": "build", "status": "completed"})),
        heard(json!({"sessionUpdate": "plan", "entries": []})),
        heard(json!({"sessionUpdate": "compaction_update", "compactionId": "c1", "status": "in_progress"})),
        called,
    ];
    let reports = [
        heard(json!({"sessionUpdate": "usage_update", "used": 1000, "size": 100_000})),
        heard(json!({"sessionUpdate": "config_option_update", "configOptions": []})),
        heard(json!({"sessionUpdate": "current_mode_update", "currentModeId": "default"})),
        heard(json!({"sessionUpdate": "available_commands_update", "availableCommands": []})),
    ];
    let does = does.into_iter().map(|update| (update, true));
    for (update, breaks) in does.chain(reports.into_iter().map(|update| (update, false))) {
        // Just before the card would come, and with the card up.
        for up in [false, true] {
            actor.silence = Silence::new();
            if up {
                asks_after(actor, 61).expect("a card");
            }
            silent_for(actor, 61);
            actor.on_incoming(Some(Incoming::Update(update.clone()))).await;
            actor.tend_silence();
            assert_eq!(actor.silence.card.is_none(), breaks, "{:?}, the card up: {up}", update.event);
        }
    }
    let said = actor.hub.store.history(&actor.cfg.id, i64::MAX, 50).expect("the chat reads");
    let replies: Vec<_> = said.iter().filter(|e| e.kind == "agent").map(|e| &e.data["text"]).collect();
    assert_eq!(replies, ["Looking into it", "Looking into it"], "one from before the card, one from after it");
}

#[tokio::test]
async fn a_card_that_couldnt_be_saved_is_tried_again_after_as_long() {
    let mut fixture = at_work("silent-unsaved", None).await;
    let actor = &mut fixture.actor;
    let hub = actor.hub.clone();
    let sql = |sql: &str| hub.store.memory_read(|c| Ok(c.execute_batch(sql)?)).expect("changed");
    sql("CREATE TRIGGER full BEFORE INSERT ON entries BEGIN SELECT RAISE(ABORT, 'full'); END");
    assert_eq!(asks_after(actor, 16), None);
    sql("DROP TRIGGER full");
    actor.tend_silence();
    assert!(actor.silence.card.is_none(), "not at every tick");
    assert!(asks_after(actor, 16).is_some());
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
    let others: [(&str, Waits); 8] = [
        ("a card of Codync's", |actor, waits| {
            actor.action_cards = waits.then(|| "card".to_owned()).into_iter().collect();
        }),
        ("a card about a site", |actor, waits| {
            actor.network_cards = waits.then(|| ("card".to_owned(), "example.com".to_owned())).into_iter().collect();
        }),
        ("a question of the agent's", |actor, waits| {
            actor.asked.clear();
            if waits {
                let card = decision::card("Which one?", &["This".into()], None, Answers::OptionsOnly);
                actor.ask_agents_question(card, oneshot::channel().0);
            }
        }),
        ("the answer to a message that joined", |actor, waits| {
            actor.held_done = waits.then(|| Ok(json!({"stopReason": "end_turn"})));
        }),
        ("a turn the agent began by itself", |actor, waits| {
            actor.agent_turn = waits.then(|| AgentTurn::Joined(OwnTurn::of("own", Some(SID))));
        }),
        ("a compaction of Codync's", |actor, waits| {
            actor.compacting = waits.then(|| Rebase::new(RebaseCause::Manual, Cache::Warm));
        }),
        ("its prompt to go out", |actor, waits| actor.prompt_id = (!waits).then_some(1)),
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

    actor.agent_moved();
    actor.reset_turn_state();
    actor.prompt_id = Some(1);
    assert!(asks_after(actor, 16).is_some(), "the next turn says so as soon as any");
}

#[tokio::test]
async fn a_user_who_keeps_waiting_is_asked_again_after_twice_as_long() {
    let mut fixture = at_work("silent-kept", None).await;
    let actor = &mut fixture.actor;
    assert!(asks_after(actor, 20).is_some());
    actor.pick_way("Keep waiting").expect("the press counts");
    assert_eq!(asks_after(actor, 39), None);
    assert!(asks_after(actor, 41).is_some());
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

#[tokio::test]
async fn the_time_an_agent_took_to_start_is_no_silence() {
    let (fixture, _done_tx, _done_rx) = Box::pin(with_a_next_agent("silent-start")).await;
    // `heard` is when the turn began: a new session then settles for a moment before the prompt goes out.
    let started = fixture.actor.silence.since.duration_since(fixture.actor.heard);
    assert!(started >= Duration::from_millis(400), "{started:?}");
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
    let ends = told(actor, "turn_went_silent", "outcome");
    assert_eq!(ends, ["kept_waiting", "started_again", "moved_on", "stopped"]);
    fixture.release_search_path();

    let mut fixture = at_work("silent-over", None).await;
    assert!(asks_after(&mut fixture.actor, 16).is_some());
    Box::pin(fixture.actor.turn_ended(Ok(json!({"stopReason": "end_turn"})), &done_tx)).await;
    assert_eq!(told(&fixture.actor, "turn_went_silent", "outcome"), ["ended"]);
}

/// The agent may have answered just before the stop reached it, and the user may press Stop after all.
#[tokio::test]
async fn a_press_changes_nothing_about_a_turn_that_had_ended_or_is_stopped_for_good() {
    let (mut fixture, done_tx, _done_rx) = Box::pin(with_a_next_agent("silent-over-already")).await;
    let actor = &mut fixture.actor;
    for to in [StoppedTo::StartAgain, StoppedTo::MoveOn] {
        (actor.stopped_to, actor.stop_requested) = (Some(to), true);
        let done = Box::pin(actor.ends_as(Ok(json!({"stopReason": "end_turn"})), "Seven.", &done_tx)).await;
        assert!(matches!(done, Some(Ok(_))) && !actor.stop_requested, "{to:?}: it ends as done");

        actor.stopped_to = Some(to);
        Box::pin(actor.stop_turn()).await;
        let done = Box::pin(actor.ends_as(Ok(json!({"stopReason": "cancelled"})), "", &done_tx)).await;
        assert!(matches!(done, Some(Ok(_))) && actor.stop_requested, "{to:?}: it ends as stopped");
    }
}

#[tokio::test]
async fn a_host_that_ends_as_the_agent_is_started_again_leaves_the_turn_to_the_next_one() {
    let mut fixture = at_work("silent-host-ends", None).await;
    let actor = &mut fixture.actor;
    let resumes = |actor: &Actor| actor.hub.store.get::<Inflight>(&actor.cfg.id).expect("its mark reads").is_some();
    actor.set_inflight(true);
    (actor.stopped_to, actor.stop_requested) = (Some(StoppedTo::StartAgain), true);
    actor.leave_running().await;
    assert!(resumes(actor));
    actor.stopped_to = None;
    actor.leave_running().await;
    assert!(!resumes(actor), "what the user stopped stays stopped");
}

/// It has none to give the new session where the record of them is gone.
#[tokio::test]
async fn a_turn_without_its_messages_says_that_its_agent_lost_it() {
    crate::agent::init_runtime();
    for (cut, why) in [(Cut::Failed(Reason::Silent), "it was started again"), (Cut::NewMode, "the new permissions")] {
        let dir = fixture_dir("silent-lost");
        let cfg = turbo_cfg("silent-lost", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        let (actor, (done_tx, _done_rx)) = (&mut fixture.actor, mpsc::unbounded_channel());
        actor.goes_on = Some((1, cut));
        let lane = actor.lane.clone();
        actor.start_turn(lane, &[], "go on", true, &done_tx).await.expect("it ends there");
        assert_eq!(actor.turn, None);
        let said = actor.hub.store.history(&actor.cfg.id, i64::MAX, 10).expect("the chat reads");
        let told = |e: &Entry| e.data["text"].as_str().is_some_and(|text| text.contains(why));
        assert!(said.iter().any(told), "{why}: {said:?}");
        fixture.release_search_path();
    }
}

/// What is kept of the turn is what a new session, the next agent or the next host is asked.
#[tokio::test]
async fn a_message_that_joined_a_turn_and_waits_again_isnt_kept_with_it() {
    let (mut fixture, _done_tx, _done_rx) = Box::pin(with_a_next_agent("silent-unheard")).await;
    let actor = &mut fixture.actor;
    let kept = |actor: &Actor| actor.kept_turn().map(|turn| (turn.entries, turn.text));
    let alone = kept(actor);
    actor.relay_joined("m2", "and the figs");
    assert_ne!(kept(actor), alone);
    actor.relay_left("m2", "and the figs");
    assert_eq!(kept(actor), alone);
    actor.relay_left("m2", "and the figs");
    assert_eq!(kept(actor), alone, "it had left");

    actor.relay_joined("m2", "and the figs");
    actor.forget_tried();
    actor.relay_left("m2", "and the figs");
    assert_eq!(kept(actor), None, "a turn that is over isn't kept again");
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
    let lane = actor.lane.clone();
    actor.start_turn(lane, &["m2".into()], "and the figs", false, &done_tx).await.expect("the next turn starts");
    assert_eq!(actor.step(), Some(0), "the next message may go to it again");
    let events = actor.hub.analytics.take_events();
    assert!(events.iter().all(|event| event["event"] != "fallback_missed"), "as it should be: {events:?}");
    let failed = events.iter().find(|event| event["event"] == "turn_finished").expect("the first agent's turn is told");
    assert_eq!(failed["properties"]["error"], "went_silent");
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
    assert_eq!(told(actor, "agent_retired", "reason"), ["went_silent"]);
}

//! What a broken actor leaves to the next one, step by step. `chat::team::tests::broken_actor` breaks actors that run.

use super::super::HostTurn;
use super::super::queue::turbo_tests::{brings, fixture_dir};
use super::super::steer::Otherwise;
use super::super::test_support::{TurboFixture, turbo_cfg, turbo_test_actor};
use super::*;
use crate::agent::shim::left_running;
use crate::chat::calls::context::tests::{bot, hub};
use crate::chat::team::conclusion;
use crate::chat::work::put_working_for_test;
use crate::hub::{BackgroundKind, BackgroundTask};
use crate::store::EntryKind;
use codync_network::Access;
use serde_json::{Value, json};

/// Bot `id`, or a thread of `thread_of`'s, at rest, with no agent.
async fn at_rest(id: &str, thread_of: Option<&str>) -> TurboFixture {
    crate::agent::init_runtime();
    let dir = fixture_dir(id);
    turbo_test_actor(hub(), turbo_cfg(id, &dir, thread_of, false), &dir, Access::Allow, None).await
}

/// Bot `id`, whose agent runs (`turbo`: with Turbo) and is held to `access`.
async fn with_agent(id: &str, access: Access, turbo: bool) -> TurboFixture {
    crate::agent::init_runtime();
    let dir = fixture_dir(id);
    turbo_test_actor(hub(), turbo_cfg(id, &dir, None, false), &dir, access, Some(turbo)).await
}

/// The user's message `text` in the actor's chat, which waits.
fn message(actor: &Actor, text: &str) -> String {
    actor.add(EntryKind::User, 1, json!({"text": text, "status": "queued"})).expect("in the chat").id
}

/// [`message`], in the actor's queue.
fn waiting(actor: &mut Actor, text: &str) -> String {
    let entry_id = message(actor, text);
    let lane = Lane::main(&actor.cfg.id);
    actor.queue.push_back(Queued::User { lane, entry_id: entry_id.clone(), text: text.into() });
    entry_id
}

/// The messages in the actor's queue, in order.
fn queued(actor: &Actor) -> Vec<String> {
    let id = |item: &Queued| match item {
        Queued::User { entry_id, .. } => Some(entry_id.clone()),
        _ => None,
    };
    actor.queue.iter().filter_map(id).collect()
}

/// What Codync says in the actor's own chat.
fn said(actor: &Actor) -> Vec<String> {
    let history = actor.hub.store.history(&actor.cfg.id, i64::MAX, 50).expect("the chat reads");
    let notices = history.iter().filter(|entry| entry.kind == EntryKind::Notice.as_str() && entry.data["text"] != "");
    notices.map(|entry| entry.data["text"].as_str().expect("words").to_owned()).collect()
}

/// `field` of the actor's entry `id`.
fn field(actor: &Actor, id: &str, field: &str) -> Value {
    actor.hub.store.entry(id).expect("kept").data[field].clone()
}

#[test]
fn the_next_actor_waits_longer_each_time_until_a_turn_ends() {
    let mut breaks = Breaks::default();
    for times in [1, 2, 4, 8, 12, 12] {
        breaks.add(Some(1), false);
        assert_eq!(breaks.pause(), PAUSE * times);
    }
    breaks.add(Some(2), false);
    assert_eq!(breaks.pause(), PAUSE);
}

#[test]
fn a_turn_breaks_again_only_after_it_broke() {
    let mut breaks = Breaks::default();
    assert!(!breaks.add(None, false), "at rest");
    assert!(!breaks.add(None, true));
    assert!(breaks.add(None, true));
    assert!(!breaks.add(Some(1), true), "that turn ended since");
}

#[tokio::test]
async fn messages_taken_for_a_turn_that_never_began_go_first_again_once() {
    let mut fixture = at_rest("broke-taking", None).await;
    let actor = &mut fixture.actor;
    let messages = ["one", "two"].map(|text| message(actor, text));
    let later = waiting(actor, "later");
    // As the turn before them left it, on a page.
    actor.lane = Lane::main("page");
    actor.stop_requested = true;
    actor.turn_all_entries = messages.to_vec();
    let mut breaks = Breaks::default();

    let in_line = [messages[0].clone(), messages[1].clone(), later.clone()];
    assert_eq!(actor.wind_up(&mut breaks).await, BrokenTurn::BeginsAgain);
    assert_eq!(queued(actor), in_line);
    assert_eq!(actor.wind_up(&mut breaks).await, BrokenTurn::None, "they wait, as any message does");
    assert_eq!(queued(actor), in_line);
    assert!(said(actor).is_empty(), "nothing of it is lost");

    actor.queue.drain(..2);
    assert_eq!(actor.wind_up(&mut breaks).await, BrokenTurn::Failed);
    assert_eq!(queued(actor), [later.as_str()], "the bot goes on with what came after them");
    assert_eq!(messages.each_ref().map(|id| field(actor, id, "status")), ["sent", "sent"]);
    assert_eq!(said(actor), [Broke.to_string()]);
    assert_eq!(actor.wind_up(&mut breaks).await, BrokenTurn::None, "that turn is over");
}

/// A message on its way into a turn that hasn't begun: its bot's agent has to stop first, as it runs without Turbo.
#[tokio::test]
async fn a_message_just_taken_from_the_queue_is_not_lost() {
    let mut fixture = with_agent("broke-on-the-way", Access::Allow, false).await;
    let actor = &mut fixture.actor;
    let words = waiting(actor, "one");
    let (done_tx, _done) = tokio::sync::mpsc::unbounded_channel();
    assert!(Box::pin(actor.next_in_queue(&done_tx)).now_or_never().is_none(), "it waits for the agent's end");
    assert!(queued(actor).is_empty() && actor.turn.is_none());
    assert_eq!(actor.wind_up(&mut Breaks::default()).await, BrokenTurn::BeginsAgain);
    assert_eq!(queued(actor), [words]);
}

/// What it took besides messages has no place in the queue to go back to.
#[tokio::test]
async fn what_else_was_taken_for_a_turn_that_never_began_is_let_go_of_in_words() {
    let mut fixture = at_rest("broke-beginning", None).await;
    let actor = &mut fixture.actor;
    let id = actor.cfg.id.clone();
    brings(actor, Access::Allow);
    let records = conclusion::take(&actor.hub, &id).expect("something to read");
    conclusion::reading(&actor.hub, &id, &records.ids, &[]);
    actor.host_turn = Some(HostTurn::Records { work: false });
    assert_eq!(actor.wind_up(&mut Breaks::default()).await, BrokenTurn::Failed);
    assert!(conclusion::take(&actor.hub, &id).is_some(), "the next turn reads them");

    actor.active_workflow = Some("step".into());
    assert_eq!(actor.wind_up(&mut Breaks::default()).await, BrokenTurn::Failed);
    actor.active_group = Some(crate::chat::rounds::on_users_words("page"));
    assert_eq!(actor.wind_up(&mut Breaks::default()).await, BrokenTurn::Failed);
    assert!(actor.active_workflow.is_none() && actor.active_group.is_none());
    assert_eq!(said(actor), vec![Broke.to_string(); 3]);
}

#[tokio::test]
async fn a_turn_the_user_stopped_does_not_go_on() {
    let mut fixture = at_rest("broke-stopped", None).await;
    let actor = &mut fixture.actor;
    actor.turn = Some(1);
    actor.turn_all_entries = vec![message(actor, "build it")];
    actor.set_inflight(true);
    actor.stop_requested = true;
    assert_eq!(actor.wind_up(&mut Breaks::default()).await, BrokenTurn::Failed);
    assert_eq!(said(actor), ["Stopped."]);
    assert!(queued(actor).is_empty() && !actor.is_marked(), "no next host takes it up either");
}

/// The last host left it marked as running, and nothing of it has begun here yet.
#[tokio::test]
async fn a_turn_that_was_only_being_taken_over_goes_on_too() {
    let mut fixture = at_rest("broke-taking-up", None).await;
    let actor = &mut fixture.actor;
    message(actor, "build it");
    actor.set_inflight(true);
    assert_eq!(actor.wind_up(&mut Breaks::default()).await, BrokenTurn::GoesOn);
    assert_eq!(actor.turn, Some(1));
}

/// Its mark is gone as it is resumed: one that broke every host would otherwise be taken up for ever.
#[tokio::test]
async fn a_turn_that_breaks_as_it_is_resumed_ends_in_words() {
    let mut fixture = with_agent("broke-resuming", Access::Ask, true).await;
    let actor = &mut fixture.actor;
    message(actor, "build it");
    actor.set_inflight(true);
    let (lane, (done_tx, _done)) = (Lane::main(&actor.cfg.id), tokio::sync::mpsc::unbounded_channel());
    let resumed = Box::pin(actor.resume_interrupted(lane, &done_tx)).now_or_never();
    assert!(resumed.is_none() && !actor.is_marked(), "its agent has to stop first, as it runs with Turbo");
    assert_eq!(actor.wind_up(&mut Breaks::default()).await, BrokenTurn::Failed);
    assert_eq!(said(actor), [Broke.to_string()]);
}

#[tokio::test]
async fn a_turn_that_had_ended_is_left_at_that() {
    let mut fixture = at_rest("broke-after", None).await;
    let actor = &mut fixture.actor;
    let id = actor.cfg.id.clone();
    (actor.turn, actor.host_turn) = (Some(1), Some(HostTurn::Own));
    actor.set_inflight(true);
    actor.hub.set_runtime(&id, |r| (r.status, r.started_at) = (BotStatus::Working, Some(1)));
    actor.hub.mark_turn_ended(&id);
    assert_eq!(actor.wind_up(&mut Breaks::default()).await, BrokenTurn::None);
    assert!(said(actor).is_empty() && !actor.is_marked());
    assert!(!actor.hub.runtime(&id).turn_runs());
}

#[tokio::test]
async fn an_agent_at_rest_stops_with_what_it_ran_and_the_cards_it_waited_on() {
    let mut fixture = with_agent("broke-at-rest", Access::Allow, false).await;
    let actor = &mut fixture.actor;
    let id = actor.cfg.id.clone();
    let (kind, name) = (BackgroundKind::Shell, "npm run dev".to_owned());
    let server = BackgroundTask { id: "bg".into(), kind, name, activity: None, started_at: 1 };
    actor.hub.set_runtime(&id, |r| r.background = vec![server]);
    let card = actor.add(EntryKind::Permission, 1, json!({"status": "pending"})).expect("in the chat").id;
    actor.keep_cards(std::slice::from_ref(&card));
    assert_eq!(actor.wind_up(&mut Breaks::default()).await, BrokenTurn::None);
    assert!(actor.conn.is_none() && actor.hub.runtime(&id).background.is_empty());
    assert_eq!(field(actor, &card, "status"), "expired");
}

#[tokio::test]
async fn an_agent_it_was_only_taking_over_stops_too() {
    let mut fixture = at_rest("broke-taking-over", None).await;
    let gone = fixture.log.with_file_name("gone.sock");
    let actor = &mut fixture.actor;
    let id = actor.cfg.id.clone();
    actor.hub.store.put(&id, Some(&Kept { socket: gone, ..Kept::sample() })).expect("kept");
    assert_eq!(actor.wind_up(&mut Breaks::default()).await, BrokenTurn::None);
    assert!(!left_running(&actor.hub.store, &id), "no next host finds it");
}

#[tokio::test]
async fn a_turn_that_goes_on_leaves_no_step_or_message_hanging() {
    let mut fixture = with_agent("broke-working", Access::Allow, false).await;
    let actor = &mut fixture.actor;
    actor.turn = Some(1);
    actor.set_inflight(true);
    let step = actor.add(EntryKind::Tool, 1, json!({"title": "Run", "status": "in_progress"})).expect("shown").id;
    actor.tools.insert("call".into(), step.clone());
    actor.conn.as_mut().expect("an agent").sessions.steering = true;
    let words = waiting(actor, "and the docs");
    actor.steer(words.clone(), Otherwise::Wait).await;
    assert_eq!(field(actor, &words, "steering"), true);
    assert_eq!(actor.wind_up(&mut Breaks::default()).await, BrokenTurn::GoesOn);
    assert_eq!(field(actor, &step, "status"), "failed");
    assert_eq!(field(actor, &words, "steering"), Value::Null);
    assert_eq!(queued(actor), [words], "it is the next turn's");
}

/// A turn without a session to go on in ends: after a host restart the chat says so some other way, or not at all.
#[tokio::test]
async fn a_turn_with_no_session_to_go_on_in_says_so_after_a_break() {
    for (cut, words) in [(Some(Cut::Broke), vec![Broke.to_string()]), (None, vec![])] {
        let mut fixture = at_rest("broke-sessionless", None).await;
        let actor = &mut fixture.actor;
        actor.set_inflight(true);
        actor.goes_on = cut.map(|cut| (1, cut));
        let (done_tx, _done) = tokio::sync::mpsc::unbounded_channel();
        actor.resume_interrupted(Lane::main(&actor.cfg.id), &done_tx).await;
        assert_eq!(said(actor), words);
        assert!(actor.turn.is_none());
    }
}

#[tokio::test]
async fn what_waits_for_no_turn_is_the_next_actors_too() {
    let mut fixture = at_rest("broke-loose", None).await;
    fixture.commands.send(Cmd::Shutdown).expect("the next actor ends at once");
    let actor = &mut fixture.actor;
    actor.loose_cards.insert("card".into());
    actor.handoff = Some("from the other chat".into());
    actor.set_inflight(true);
    let tried = format!("fallback.tried.{}", actor.cfg.id);
    actor.hub.store.kv_set_json(&tried, &json!({"entries": [], "tried": [], "text": "build it"})).expect("saved");
    Box::pin(actor.start_over(BrokenTurn::Failed)).await;
    assert!(actor.loose_cards.contains("card"));
    assert_eq!(actor.handoff.as_deref(), Some("from the other chat"));
    assert!(!actor.is_marked() && actor.kept_turn().is_none(), "the next host finds no turn to go on with");
}

/// A thread of `owner`'s at rest that still works on its task, and what is asked of it from now on.
async fn with_a_task(id: &str) -> (TurboFixture, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
    let fixture = at_rest(id, Some("owner")).await;
    let hub = &fixture.actor.hub;
    for cfg in [&bot("owner", "Mika", "/nowhere"), &fixture.actor.cfg] {
        hub.store.save_bot(cfg).expect("saved");
    }
    put_working_for_test(&hub.store, "owner", id);
    hub.set_runtime(id, |r| r.status = BotStatus::Working);
    let commands = hub.attach_bot_for_test(id);
    (fixture, commands)
}

#[tokio::test]
async fn a_thread_with_nothing_left_to_move_its_task_is_asked_for_its_report() {
    let (fixture, mut commands) = with_a_task("thread-broke").await;
    let actor = &fixture.actor;
    actor.come_to_rest();
    assert!(!actor.hub.runtime(&actor.cfg.id).turn_runs());
    let asked = commands.try_recv().expect("it is asked");
    let Cmd::Send { entry_id, .. } = asked else { panic!("a message starts its turn") };
    assert_eq!(field(actor, &entry_id, "from"), "host");
}

#[tokio::test]
async fn a_thread_that_still_waits_for_something_is_not_asked_for_its_report() {
    let (mut fixture, mut commands) = with_a_task("thread-waits").await;
    let actor = &mut fixture.actor;
    let id = actor.cfg.id.clone();
    let status = |actor: &Actor| actor.hub.runtime(&id).status;
    let resend = format!("fallback.resend.{id}");
    actor.hub.store.kv_set(&resend, r#"{"since": 1, "entries": [], "notices": []}"#).expect("saved");
    actor.come_to_rest();
    assert_eq!(status(actor), BotStatus::Working, "its turn goes out again");
    actor.hub.store.kv_delete(&resend).expect("gone");

    actor.hub.set_runtime(&id, |r| r.status = BotStatus::NeedsYou);
    actor.come_to_rest();
    assert_eq!(status(actor), BotStatus::NeedsYou, "a card waits for the user");

    actor.hub.set_runtime(&id, |r| r.status = BotStatus::Working);
    waiting(actor, "skip the docs");
    actor.come_to_rest();
    assert_eq!(status(actor), BotStatus::Idle, "a message starts its next turn");
    assert!(commands.try_recv().is_err());
}

//! What a broken actor leaves to the next one, step by step. `chat::team::tests::broken_actor` breaks actors that run.

use super::super::queue::turbo_tests::fixture_dir;
use super::super::test_support::{TurboFixture, turbo_cfg, turbo_test_actor};
use super::*;
use crate::chat::calls::context::tests::{bot, hub};
use crate::chat::work::put_working_for_test;
use crate::store::EntryKind;
use codync_network::Access;
use serde_json::json;

/// Bot `id`, or a thread of `thread_of`'s, at rest.
async fn at_rest(id: &str, thread_of: Option<&str>) -> TurboFixture {
    crate::agent::init_runtime();
    let dir = fixture_dir(id);
    turbo_test_actor(hub(), turbo_cfg(id, &dir, thread_of, false), &dir, Access::Allow, None).await
}

/// The user's message `text` in the actor's chat, which waits.
fn message(actor: &Actor, text: &str) -> String {
    actor.add(EntryKind::User, 1, json!({"text": text, "status": "queued"})).expect("in the chat").id
}

/// The messages in the actor's queue, in order.
fn queued(actor: &Actor) -> Vec<String> {
    let id = |item: &Queued| match item {
        Queued::User { entry_id, .. } => Some(entry_id.clone()),
        _ => None,
    };
    actor.queue.iter().filter_map(id).collect()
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
    let messages = ["one", "two", "later"].map(|text| message(actor, text));
    let later = Queued::User { lane: Lane::main(&actor.cfg.id), entry_id: messages[2].clone(), text: "later".into() };
    actor.queue.push_back(later);
    // As the turn before them left it.
    actor.stop_requested = true;

    actor.turn_all_entries = messages[..2].to_vec();
    assert!(actor.broke_in_turn());
    assert!(!actor.wind_up(false).await);
    assert_eq!(queued(actor), messages);

    actor.queue.drain(..2);
    assert!(actor.broke_in_turn());
    assert!(!actor.wind_up(true).await);
    assert_eq!(queued(actor), messages[2..], "the bot goes on with what came after them");
    let status = |id: &String| actor.hub.store.entry(id).expect("kept").data["status"].clone();
    assert_eq!(messages.each_ref().map(status), [json!("sent"), json!("sent"), json!("queued")]);
    let history = actor.hub.store.history(&actor.cfg.id, i64::MAX, 10).expect("the chat reads");
    let said = history.iter().find(|entry| entry.kind == EntryKind::Notice.as_str()).expect("the chat says so");
    assert_eq!(said.data["text"], Broke.to_string());
}

#[tokio::test]
async fn a_turn_the_user_stopped_does_not_go_on() {
    let mut fixture = at_rest("broke-stopped", None).await;
    let actor = &mut fixture.actor;
    actor.turn = Some(1);
    actor.set_inflight(true);
    actor.stop_requested = true;
    assert!(actor.broke_in_turn());
    assert!(!actor.wind_up(false).await);
    assert!(!actor.is_marked(), "no next host takes it up either");
}

#[tokio::test]
async fn a_thread_with_nothing_left_to_move_its_task_is_asked_for_its_report() {
    let fixture = at_rest("thread-broke", Some("owner")).await;
    let actor = &fixture.actor;
    for cfg in [&bot("owner", "Mika", "/nowhere"), &actor.cfg] {
        actor.hub.store.save_bot(cfg).expect("saved");
    }
    put_working_for_test(&actor.hub.store, "owner", &actor.cfg.id);
    let mut commands = actor.hub.attach_bot_for_test(&actor.cfg.id);
    actor.hub.set_runtime(&actor.cfg.id, |r| r.status = BotStatus::Working);
    actor.come_to_rest();
    assert!(!actor.hub.runtime(&actor.cfg.id).turn_runs());
    let asked = commands.try_recv().expect("it is asked");
    let Cmd::Send { entry_id, .. } = asked else { panic!("a message starts its turn") };
    assert_eq!(actor.hub.store.entry(&entry_id).expect("in its thread").data["from"], "host");
}
